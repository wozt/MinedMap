//! Bounded nonblocking HTTP/1.1 listener. No filesystem routes.
use std::{io::{self, Read, Write}, net::{SocketAddr, TcpListener, TcpStream}};

const MAX_CLIENTS: usize = 128;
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
        Self { status, mime, body: body.into() }
    }
    pub fn text(status: &'static str, body: &str) -> Self {
        Self::new(status, "text/plain; charset=utf-8", body.as_bytes())
    }
    fn encode(self, head: bool) -> Vec<u8> {
        let cache = if self.status == "200 OK" && self.mime.starts_with("image/") { "public, max-age=15" } else { "no-store" };
        let mut bytes = format!("HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: {}\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\r\n", self.status, self.mime, self.body.len(), cache).into_bytes();
        if !head { bytes.extend_from_slice(&self.body); }
        bytes
    }
}

fn request(header: &[u8]) -> Result<(bool, &str), Response> {
    let line = header.split(|b| *b == b'\n').next().unwrap_or_default();
    let line = std::str::from_utf8(line).map_err(|_| Response::text("400 Bad Request", "Invalid request"))?;
    let mut parts = line.trim_end_matches('\r').split_ascii_whitespace();
    let (Some(method), Some(target), Some(version), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err(Response::text("400 Bad Request", "Invalid request line"));
    };
    if !matches!(version, "HTTP/1.0" | "HTTP/1.1") || !target.starts_with('/') {
        return Err(Response::text("400 Bad Request", "Invalid request target"));
    }
    if !matches!(method, "GET" | "HEAD") { return Err(Response::text("405 Method Not Allowed", "GET or HEAD only")); }
    Ok((method == "HEAD", target.split('?').next().unwrap_or(target)))
}

struct Client {
    stream: TcpStream,
    born: u64,
    header: Vec<u8>,
    reply: Option<Vec<u8>>,
    sent: usize,
}
impl Client {
    fn step(&mut self, now: u64, route: &mut impl FnMut(&str) -> Response) -> bool {
        if now.saturating_sub(self.born) >= MAX_AGE { return false; }
        if self.reply.is_none() {
            let mut buf = [0u8; 2048];
            match self.stream.read(&mut buf) {
                Ok(0) => return false,
                Ok(n) => self.header.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::Interrupted => return true,
                Err(_) => return false,
            }
            if self.header.len() > MAX_HEADER {
                self.reply = Some(Response::text("431 Request Header Fields Too Large", "Header too large").encode(false));
            } else if self.header.windows(4).any(|w| w == b"\r\n\r\n") {
                self.reply = Some(match request(&self.header) {
                    Ok((head, path)) => route(path).encode(head),
                    Err(response) => response.encode(false),
                });
            }
        }
        if let Some(reply) = &self.reply {
            let end = (self.sent + WRITE_BUDGET).min(reply.len());
            match self.stream.write(&reply[self.sent..end]) {
                Ok(0) => return false,
                Ok(n) => self.sent += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::Interrupted => return true,
                Err(_) => return false,
            }
            return self.sent < reply.len();
        }
        true
    }
}

pub struct HttpServer { listener: TcpListener, clients: Vec<Client>, tick: u64 }
impl HttpServer {
    pub fn bind(addr: SocketAddr) -> io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        Ok(Self { listener, clients: Vec::new(), tick: 0 })
    }
    pub fn poll(&mut self, route: impl FnMut(&str) -> Response) {
        self.poll_limits(MAX_CLIENTS,32,route);
    }
    pub fn poll_limits(&mut self,max_clients:usize,accept_per_cycle:usize,mut route:impl FnMut(&str)->Response){
        self.tick = self.tick.saturating_add(1);
        let now = self.tick;
        // Bound accepts, allocations and bytes per tick; never wait for clients.
        for _ in 0..accept_per_cycle.clamp(1,128) {
            if self.clients.len() >= max_clients.clamp(1,512) { break; }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if stream.set_nonblocking(true).is_ok() {
                        self.clients.push(Client { stream, born: now, header: Vec::new(), reply: None, sent: 0 });
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::Interrupted => break,
                Err(e) => { tracing::warn!("MinedMap HTTP accept: {e}"); break; }
            }
        }
        self.clients.retain_mut(|client| client.step(now, &mut route));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn parses_get_and_head() {
        assert_eq!(request(b"GET /map.png?t=1 HTTP/1.1\r\n\r\n").ok(), Some((false,"/map.png")));
        assert_eq!(request(b"HEAD / HTTP/1.0\r\n\r\n").ok(), Some((true,"/")));
        assert!(request(b"POST / HTTP/1.1\r\n\r\n").is_err());
        assert!(request(b"GET http://example.test/ HTTP/1.1\r\n\r\n").is_err());
    }
    #[test] fn head_has_no_body() {
        let bytes = Response::text("200 OK", "abc").encode(true);
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("Content-Length: 3\r\n"));
        assert!(text.ends_with("\r\n\r\n"));
    }
}
