//! Bounded asynchronous HTTP/1.1 listener using WASI 0.3 streams. No filesystem routes.
use crate::State;
use futures_util::{
	future::FutureExt,
	future::{self, Either},
	pin_mut,
	stream::StreamExt,
};
use std::{
	io,
	net::{IpAddr, SocketAddr},
	sync::{Arc, Mutex},
};
use wasip3::{
	clocks::monotonic_clock,
	sockets::types::{
		IpAddressFamily, IpSocketAddress, Ipv4SocketAddress, Ipv6SocketAddress, TcpSocket,
	},
	wit_stream,
};

const MAX_HEADER: usize = 8192;
const MAX_BODY: usize = 1024;
const WRITE_BUDGET: usize = 262144;
const IO_TIMEOUT_NS: u64 = 15 * 1_000_000_000;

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

#[derive(Debug, PartialEq, Eq)]
enum Frame<'a> {
	Wait,
	Ready {
		head: bool,
		post: bool,
		path: &'a str,
		header: &'a [u8],
		body: &'a [u8],
	},
}
fn frame(bytes: &[u8]) -> Result<Frame<'_>, Response> {
	let Some(end) = bytes
		.windows(4)
		.position(|w| w == b"\r\n\r\n")
		.map(|i| i + 4)
	else {
		return if bytes.len() > MAX_HEADER {
			Err(Response::text(
				"431 Request Header Fields Too Large",
				"Header too large",
			))
		} else {
			Ok(Frame::Wait)
		};
	};
	if end > MAX_HEADER {
		return Err(Response::text(
			"431 Request Header Fields Too Large",
			"Header too large",
		));
	}
	let bad = || Response::text("400 Bad Request", "Invalid HTTP framing");
	let header = &bytes[..end];
	let text = std::str::from_utf8(header).map_err(|_| bad())?;
	let mut lines = text[..text.len() - 4].split("\r\n");
	let line = lines.next().ok_or_else(bad)?;
	let mut parts = line.split_ascii_whitespace();
	let (Some(method), Some(target), Some(version), None) =
		(parts.next(), parts.next(), parts.next(), parts.next())
	else {
		return Err(bad());
	};
	if !matches!(version, "HTTP/1.0" | "HTTP/1.1") || !target.starts_with('/') {
		return Err(bad());
	}
	let post = method == "POST";
	let path = if post {
		if target != "/chat/send" {
			return Err(Response::text(
				"405 Method Not Allowed",
				"POST is only available for chat",
			));
		}
		target
	} else {
		request(header)?.1
	};
	let mut length = None;
	let mut mime = None;
	for l in lines {
		if l.starts_with(' ') || l.starts_with('\t') {
			return Err(bad());
		}
		let (k, v) = l.split_once(':').ok_or_else(bad)?;
		if k.is_empty() || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
			return Err(bad());
		}
		if k.eq_ignore_ascii_case("transfer-encoding") {
			return Err(bad());
		}
		if k.eq_ignore_ascii_case("content-length") {
			if length.is_some() {
				return Err(bad());
			}
			let v = v.trim();
			if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
				return Err(bad());
			}
			length = Some(v.parse::<usize>().map_err(|_| bad())?);
		}
		if k.eq_ignore_ascii_case("content-type") {
			if mime.is_some() {
				return Err(bad());
			}
			mime = Some(v.trim());
		}
	}
	let n = length.unwrap_or(0);
	if post {
		if length.is_none() || n == 0 || n > MAX_BODY {
			return Err(Response::text(
				"413 Content Too Large",
				"Invalid chat message size",
			));
		}
		if !matches!(
			mime,
			Some("text/plain")
				| Some("text/plain;charset=UTF-8")
				| Some("text/plain; charset=UTF-8")
		) {
			return Err(Response::text(
				"415 Unsupported Media Type",
				"Expected text/plain",
			));
		}
	} else if n != 0 {
		return Err(bad());
	}
	if bytes.len() < end + n {
		return Ok(Frame::Wait);
	}
	if bytes.len() != end + n {
		return Err(bad());
	}
	Ok(Frame::Ready {
		head: method == "HEAD",
		post,
		path,
		header,
		body: &bytes[end..],
	})
}

fn socket_address(addr: SocketAddr) -> (IpAddressFamily, IpSocketAddress) {
	match addr {
		SocketAddr::V4(addr) => (
			IpAddressFamily::Ipv4,
			IpSocketAddress::Ipv4(Ipv4SocketAddress {
				port: addr.port(),
				address: addr.ip().octets().into(),
			}),
		),
		SocketAddr::V6(addr) => (
			IpAddressFamily::Ipv6,
			IpSocketAddress::Ipv6(Ipv6SocketAddress {
				port: addr.port(),
				flow_info: addr.flowinfo(),
				address: addr.ip().segments().into(),
				scope_id: addr.scope_id(),
			}),
		),
	}
}

fn peer_address(socket: &TcpSocket) -> Option<IpAddr> {
	match socket.get_remote_address().ok()? {
		IpSocketAddress::Ipv4(addr) => Some(IpAddr::from(std::net::Ipv4Addr::new(
			addr.address.0,
			addr.address.1,
			addr.address.2,
			addr.address.3,
		))),
		IpSocketAddress::Ipv6(addr) => Some(IpAddr::from(std::net::Ipv6Addr::new(
			addr.address.0,
			addr.address.1,
			addr.address.2,
			addr.address.3,
			addr.address.4,
			addr.address.5,
			addr.address.6,
			addr.address.7,
		))),
	}
}

fn socket_error(error: wasip3::sockets::types::ErrorCode) -> io::Error {
	io::Error::other(format!("WASI TCP socket: {error:?}"))
}

pub type Listener = (TcpSocket, wasip3::wit_bindgen::StreamReader<TcpSocket>);

pub fn bind(addr: SocketAddr) -> io::Result<Listener> {
	let (family, local) = socket_address(addr);
	let socket = TcpSocket::create(family).map_err(socket_error)?;
	socket.bind(local).map_err(socket_error)?;
	let incoming = socket.listen().map_err(socket_error)?;
	Ok((socket, incoming))
}

pub async fn serve(
	socket: TcpSocket,
	mut incoming: wasip3::wit_bindgen::StreamReader<TcpSocket>,
	state: Arc<Mutex<Option<State>>>,
	max_clients: usize,
) {
	let _listener_socket = socket;
	tracing::debug!("MinedMap HTTP accept loop started");
	let mut clients = futures_util::stream::FuturesUnordered::new();
	loop {
		let accept = incoming.next();
		let timeout = monotonic_clock::wait_for(20_000_000);
		pin_mut!(accept, timeout);
		match future::select(accept, timeout).await {
			Either::Left((Some(client), _)) => {
				tracing::debug!("MinedMap HTTP accepted a connection");
				if clients.len() >= max_clients.clamp(1, 512) {
					drop(client);
				} else {
					clients.push(handle_client(client, Arc::clone(&state)));
				}
			}
			Either::Left((None, _)) => {
				tracing::warn!("MinedMap HTTP listener stopped");
				return;
			}
			Either::Right((_, _)) => {}
		}
		while let Some(Some(())) = clients.next().now_or_never() {}
	}
}

async fn read_request(input: &mut wasip3::wit_bindgen::StreamReader<u8>) -> Option<Vec<u8>> {
	let read = async {
		let mut bytes = Vec::new();
		loop {
			if !matches!(frame(&bytes), Ok(Frame::Wait)) {
				return Some(bytes);
			}
			if bytes.len() > MAX_HEADER + MAX_BODY + 4 {
				return Some(bytes);
			}
			if bytes.len() == bytes.capacity() {
				bytes.reserve(2048);
			}
			let (result, next) = input.read(bytes).await;
			bytes = next;
			match result {
				wasip3::wit_bindgen::StreamResult::Complete(_) => {}
				wasip3::wit_bindgen::StreamResult::Dropped
				| wasip3::wit_bindgen::StreamResult::Cancelled => return None,
			}
		}
	};
	let timeout = monotonic_clock::wait_for(IO_TIMEOUT_NS);
	pin_mut!(read, timeout);
	match future::select(read, timeout).await {
		Either::Left((bytes, _)) => bytes,
		Either::Right((_, _)) => None,
	}
}

fn route_state<R>(
	state: &Arc<Mutex<Option<State>>>,
	call: impl FnOnce(&mut State) -> R,
) -> Option<R> {
	let mut guard = state.lock().ok()?;
	Some(call(guard.as_mut()?))
}

fn response_for(bytes: &[u8], state: &Arc<Mutex<Option<State>>>, peer: IpAddr) -> (Response, bool) {
	match frame(bytes) {
		Err(response) => (response, false),
		Ok(Frame::Wait) => (
			Response::text("408 Request Timeout", "Incomplete HTTP request"),
			false,
		),
		Ok(Frame::Ready {
			head,
			post,
			path,
			header,
			body,
		}) => {
			let response = route_state(state, |state| {
				if post {
					state.chat.send(&state.identity, peer, header, body)
				} else if path == "/chat.json" {
					crate::json(state.chat.read(&state.identity, peer, header))
				} else if path == "/identity.json" {
					crate::json(state.identity.response(peer, header))
				} else {
					crate::route(&state.capture, path)
				}
			})
			.unwrap_or_else(|| Response::text("503 Service Unavailable", "MinedMap is unloading"));
			(response, head)
		}
	}
}

async fn write_response(socket: &TcpSocket, bytes: Vec<u8>) {
	let write = async {
		let (mut writer, reader) = wit_stream::new::<u8>();
		let completion = socket.send(reader);
		let mut remaining = writer.write_all(bytes).await;
		if remaining.len() > WRITE_BUDGET {
			remaining.clear();
		}
		drop(writer);
		let _ = completion.await;
	};
	let timeout = monotonic_clock::wait_for(IO_TIMEOUT_NS);
	pin_mut!(write, timeout);
	let _ = future::select(write, timeout).await;
}

async fn handle_client(socket: TcpSocket, state: Arc<Mutex<Option<State>>>) {
	let Some(peer) = peer_address(&socket) else {
		return;
	};
	let (mut input, _receive_done) = socket.receive();
	let Some(bytes) = read_request(&mut input).await else {
		return;
	};
	drop(input);
	let (response, head) = response_for(&bytes, &state, peer);
	write_response(&socket, response.encode(head)).await;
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
		assert!(matches!(
			request(b"HEAD / HTTP/1.0\r\n\r\n").ok(),
			Some((true, "/"))
		));
		assert!(request(b"POST / HTTP/1.1\r\n\r\n").is_err());
		assert!(request(b"GET http://example.test/ HTTP/1.1\r\n\r\n").is_err());
	}

	#[test]
	fn bounded_chat_post() {
		let h =
			b"POST /chat/send HTTP/1.1\r\nContent-Type: text/plain\r\nContent-Length: 3\r\n\r\n";
		let mut b = h.to_vec();
		b.extend_from_slice(b"ab");
		assert!(matches!(frame(&b), Ok(Frame::Wait)));
		b.push(b'c');
		assert!(matches!(frame(&b), Ok(Frame::Ready { post: true, body, .. }) if body == b"abc"));
		b.push(b'd');
		assert!(frame(&b).is_err());
		for bad in [
			"POST /other HTTP/1.1\r\nContent-Length: 1\r\n\r\na",
			"POST /chat/send HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\na",
			"POST /chat/send HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
			"POST /chat/send HTTP/1.1\r\nContent-Length: 99999\r\n\r\n",
		] {
			assert!(frame(bad.as_bytes()).is_err());
		}
		assert!(matches!(
			frame(b"GET /status.json HTTP/1.1\r\n\r\n"),
			Ok(Frame::Ready { post: false, .. })
		));
	}

	#[test]
	fn head_has_no_body() {
		let bytes = Response::text("200 OK", "abc").encode(true);
		let text = String::from_utf8(bytes).unwrap();
		assert!(text.contains("Content-Length: 3\r\n"));
		assert!(text.ends_with("\r\n\r\n"));
	}
}
