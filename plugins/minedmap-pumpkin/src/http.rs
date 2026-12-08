//! Bounded nonblocking HTTP/1.1 listener. No filesystem routes.
use std::{
	io::{self, Read, Write},
	net::{IpAddr, SocketAddr, TcpListener, TcpStream},
};

const MAX_HEADER: usize = 8192;
const MAX_AGE: u64 = 1200;
const WRITE_BUDGET: usize = 262144;

pub struct Response {
	status: &'static str,
	mime: &'static str,
	body: Vec<u8>,
}
impl Response {
	pub fn new(status: &'static str, mime: &'static str, body: impl Into<Vec<u8>>) -> Self {
		Self {
			status,
			mime,
			body: body.into(),
		}
	}
	pub fn text(status: &'static str, body: &str) -> Self {
		Self::new(status, "text/plain; charset=utf-8", body.as_bytes())
	}
	fn encode(self, head: bool) -> Vec<u8> {
		let cache = if self.status == "200 OK" && self.mime.starts_with("image/") {
			"public, max-age=15"
		} else {
			"no-store"
		};
		let mut bytes = format!("HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: {}\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\r\n", self.status, self.mime, self.body.len(), cache).into_bytes();
		if !head {
			bytes.extend_from_slice(&self.body);
		}
		bytes
	}
}

fn request(header: &[u8]) -> Result<(bool, &str), Response> {
	let line = header.split(|b| *b == b'\n').next().unwrap_or_default();
	let line = std::str::from_utf8(line)
		.map_err(|_| Response::text("400 Bad Request", "Invalid request"))?;
	let mut parts = line.trim_end_matches('\r').split_ascii_whitespace();
	let (Some(method), Some(target), Some(version), None) =
		(parts.next(), parts.next(), parts.next(), parts.next())
	else {
		return Err(Response::text("400 Bad Request", "Invalid request line"));
	};
	if !matches!(version, "HTTP/1.0" | "HTTP/1.1") || !target.starts_with('/') {
		return Err(Response::text("400 Bad Request", "Invalid request target"));
	}
	if !matches!(method, "GET" | "HEAD") {
		return Err(Response::text("405 Method Not Allowed", "GET or HEAD only"));
	}
	Ok((method == "HEAD", target.split('?').next().unwrap_or(target)))
}


const MAX_BODY: usize = 1024;
#[derive(Debug,PartialEq,Eq)]
enum Frame<'a>{Wait,Ready{head:bool,post:bool,path:&'a str,header:&'a [u8],body:&'a [u8]}}
fn frame(bytes:&[u8])->Result<Frame<'_>,Response>{
    let Some(end)=bytes.windows(4).position(|w|w==b"\r\n\r\n").map(|i|i+4) else {
        return if bytes.len()>MAX_HEADER{Err(Response::text("431 Request Header Fields Too Large","Header too large"))}else{Ok(Frame::Wait)};
    };
    if end>MAX_HEADER{return Err(Response::text("431 Request Header Fields Too Large","Header too large"));}
    let bad=||Response::text("400 Bad Request","Invalid HTTP framing");
    let header=&bytes[..end];let text=std::str::from_utf8(header).map_err(|_|bad())?;
    let mut lines=text[..text.len()-4].split("\r\n");
    let line=lines.next().ok_or_else(bad)?;
    let mut parts=line.split_ascii_whitespace();
    let (Some(method),Some(target),Some(version),None)=(parts.next(),parts.next(),parts.next(),parts.next()) else{return Err(bad());};
    if !matches!(version,"HTTP/1.0"|"HTTP/1.1")||!target.starts_with('/'){return Err(bad());}
    let post=method=="POST";
    let path=if post {
        if target!="/chat/send"{return Err(Response::text("405 Method Not Allowed","POST is only available for chat"));}target
    }else{request(header)?.1};
    let mut length=None;let mut mime=None;
    for l in lines{
        if l.starts_with(' ')||l.starts_with('\t'){return Err(bad());}
        let (k,v)=l.split_once(':').ok_or_else(bad)?;
        if k.is_empty()||!k.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'){return Err(bad());}
        if k.eq_ignore_ascii_case("transfer-encoding"){return Err(bad());}
        if k.eq_ignore_ascii_case("content-length"){
            if length.is_some(){return Err(bad());}
            let v=v.trim();if v.is_empty()||!v.bytes().all(|b|b.is_ascii_digit()){return Err(bad());}
            length=Some(v.parse::<usize>().map_err(|_|bad())?);
        }
        if k.eq_ignore_ascii_case("content-type"){
            if mime.is_some(){return Err(bad());}mime=Some(v.trim());
        }
    }
    let n=length.unwrap_or(0);
    if post{
        if length.is_none()||n==0||n>MAX_BODY{return Err(Response::text("413 Content Too Large","Invalid chat message size"));}
        if !matches!(mime,Some("text/plain")|Some("text/plain;charset=UTF-8")|Some("text/plain; charset=UTF-8")){return Err(Response::text("415 Unsupported Media Type","Expected text/plain"));}
    }else if n!=0{return Err(bad());}
    if bytes.len()<end+n{return Ok(Frame::Wait);}
    if bytes.len()!=end+n{return Err(bad());}
    Ok(Frame::Ready{head:method=="HEAD",post,path,header,body:&bytes[end..]})
}

struct Client {
	stream: TcpStream,
	peer: IpAddr,
	born: u64,
	header: Vec<u8>,
	reply: Option<Vec<u8>>,
	sent: usize,
}
impl Client {
	fn step(&mut self, now: u64, route: &mut impl FnMut(&str, IpAddr, &[u8], bool, &[u8]) -> Response) -> bool {
		if now.saturating_sub(self.born) >= MAX_AGE {
			return false;
		}
		if self.reply.is_none() {
			let mut buf = [0u8; 2048];
			match self.stream.read(&mut buf) {
				Ok(0) => return false,
				Ok(n) => self.header.extend_from_slice(&buf[..n]),
				Err(e)
					if e.kind() == io::ErrorKind::WouldBlock
						|| e.kind() == io::ErrorKind::Interrupted =>
				{
					return true;
				}
				Err(_) => return false,
			}
            match frame(&self.header) {
                Ok(Frame::Wait)=>{},
                Ok(Frame::Ready{head,post,path,header,body})=>{
                    self.reply=Some(route(path,self.peer,header,post,body).encode(head));
                },
                Err(response)=>self.reply=Some(response.encode(false)),
            }
		}
		if let Some(reply) = &self.reply {
			let end = (self.sent + WRITE_BUDGET).min(reply.len());
			match self.stream.write(&reply[self.sent..end]) {
				Ok(0) => return false,
				Ok(n) => self.sent += n,
				Err(e)
					if e.kind() == io::ErrorKind::WouldBlock
						|| e.kind() == io::ErrorKind::Interrupted =>
				{
					return true;
				}
				Err(_) => return false,
			}
			return self.sent < reply.len();
		}
		true
	}
}

pub struct HttpServer {
	listener: TcpListener,
	clients: Vec<Client>,
	tick: u64,
}
impl HttpServer {
	pub fn bind(addr: SocketAddr) -> io::Result<Self> {
		let listener = TcpListener::bind(addr)?;
		listener.set_nonblocking(true)?;
		Ok(Self {
			listener,
			clients: Vec::new(),
			tick: 0,
		})
	}
	pub fn poll_limits(
		&mut self,
		max_clients: usize,
		accept_per_cycle: usize,
		mut route: impl FnMut(&str, IpAddr, &[u8], bool, &[u8]) -> Response,
	) {
		self.tick = self.tick.saturating_add(1);
		let now = self.tick;
		// Bound accepts, allocations and bytes per tick; never wait for clients.
		for _ in 0..accept_per_cycle.clamp(1, 128) {
			if self.clients.len() >= max_clients.clamp(1, 512) {
				break;
			}
			match self.listener.accept() {
				Ok((stream, peer)) => {
					if stream.set_nonblocking(true).is_ok() {
						self.clients.push(Client {
							stream,
							peer: peer.ip(),
							born: now,
							header: Vec::new(),
							reply: None,
							sent: 0,
						});
					}
				}
				Err(e)
					if e.kind() == io::ErrorKind::WouldBlock
						|| e.kind() == io::ErrorKind::Interrupted =>
				{
					break;
				}
				Err(e) => {
					tracing::warn!("MinedMap HTTP accept: {e}");
					break;
				}
			}
		}
		self.clients
			.retain_mut(|client| client.step(now, &mut route));
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn parses_get_and_head() {
		assert_eq!(
			request(b"GET /map.png?t=1 HTTP/1.1\r\n\r\n").ok(),
			Some((false, "/map.png"))
		);
		assert_eq!(request(b"HEAD / HTTP/1.0\r\n\r\n").ok(), Some((true, "/")));
		assert!(request(b"POST / HTTP/1.1\r\n\r\n").is_err());
		assert!(request(b"GET http://example.test/ HTTP/1.1\r\n\r\n").is_err());
	}

    #[test]fn bounded_chat_post(){
        let h=b"POST /chat/send HTTP/1.1\r\nContent-Type: text/plain\r\nContent-Length: 3\r\n\r\n";
        let mut b=h.to_vec();b.extend_from_slice(b"ab");assert!(matches!(frame(&b),Ok(Frame::Wait)));
        b.push(b'c');assert!(matches!(frame(&b),Ok(Frame::Ready{post:true,body,..}) if body==b"abc"));b.push(b'd');assert!(frame(&b).is_err());
        for bad in ["POST /other HTTP/1.1\r\nContent-Length: 1\r\n\r\na", "POST /chat/send HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\na", "POST /chat/send HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n", "POST /chat/send HTTP/1.1\r\nContent-Length: 99999\r\n\r\n"] {assert!(frame(bad.as_bytes()).is_err());}
        assert!(matches!(frame(b"GET /status.json HTTP/1.1\r\n\r\n"),Ok(Frame::Ready{post:false,..})));
    }

	#[test]
	fn head_has_no_body() {
		let bytes = Response::text("200 OK", "abc").encode(true);
		let text = String::from_utf8(bytes).unwrap();
		assert!(text.contains("Content-Length: 3\r\n"));
		assert!(text.ends_with("\r\n\r\n"));
	}
}
