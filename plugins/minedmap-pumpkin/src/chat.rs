//! Text-only chat bridge. IP matching is necessary, but never sufficient.
use crate::{State, http::Response, identity::Identity};
use pumpkin_plugin_api::{
	Context, Server,
	command::{Command, CommandError, CommandSender, ConsumedArgs},
	commands::CommandHandler,
	events::{EventHandler, EventPriority, EventRef, PlayerChatEvent},
	permission::{Permission, PermissionDefault},
	text::TextComponent,
	uuid,
};
use serde_json::{Value, json};
use std::{
	collections::{BTreeMap, BTreeSet, VecDeque},
	net::IpAddr,
	sync::{Arc, Mutex},
	time::{Duration, Instant},
};
const MAX_HISTORY: usize = 100;
const MAX_SESSIONS: usize = 1024;
const SESSION_TTL: Duration = Duration::from_secs(12 * 60 * 60);
const MIN_INTERVAL: Duration = Duration::from_secs(2);
const MAX_TEXT: usize = 256;

fn player_id(p: &pumpkin_plugin_api::Player) -> String {
	let u = p.get_id();
	format!("{:016x}{:016x}", u.high, u.low)
}
fn text_valid(s: &str) -> Option<&str> {
	let t = s.trim();
	if t.is_empty() || t.chars().count() > MAX_TEXT || s.chars().any(|c| c.is_control() || c == '§')
	{
		return None;
	}
	Some(t)
}
fn web_text(s: &str) -> Option<&str> {
	let t = text_valid(s)?;
	if t.starts_with('/') {
		return None;
	}
	let first = t.split_whitespace().next()?.to_ascii_lowercase();
	if matches!(first.as_str(), "servermsg" | "srvmsg" | "sms") {
		return None;
	}
	Some(t)
}
fn token_valid(s: &str) -> bool {
	s.len() == 64
		&& s.bytes()
			.all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn bearer(header: &[u8]) -> Option<&str> {
	let s = std::str::from_utf8(header).ok()?.split_once("\r\n\r\n")?.0;
	let mut found = None;
	for line in s.split("\r\n").skip(1) {
		if line.starts_with(' ') || line.starts_with('\t') {
			return None;
		}
		let (k, v) = line.split_once(':')?;
		if k.eq_ignore_ascii_case("authorization") {
			if found.is_some() {
				return None;
			}
			let t = v.trim().strip_prefix("Bearer ")?;
			if !token_valid(t) {
				return None;
			}
			found = Some(t);
		}
	}
	found
}
fn fresh_token() -> String {
	let a = uuid::generate();
	let b = uuid::generate();
	format!("{:016x}{:016x}{:016x}{:016x}", a.high, a.low, b.high, b.low)
}
#[derive(Clone)]
struct Message {
	source: &'static str,
	name: String,
	text: String,
}
type Inbox = Arc<Mutex<VecDeque<Message>>>;
struct ChatEvent {
	inbox: Inbox,
}
impl EventHandler<PlayerChatEvent> for ChatEvent {
	async fn handle(&self, server: Server, event: EventRef<'_, PlayerChatEvent>) {
		let Ok(data) = event.get() else {
			return;
		};
		// Pumpkin's PlayerChatEvent contract explicitly defines an empty list
		// as a public broadcast (the normal Java and Bedrock paths use vec![]).
		// Never export cancelled events or explicitly restricted recipients.
		if !data.cancelled {
			let public = data.recipients.is_empty() || {
				let all: BTreeSet<_> = server.get_all_players().iter().map(player_id).collect();
				let recipients: BTreeSet<_> = data.recipients.iter().map(player_id).collect();
				!all.is_empty() && all == recipients
			};
			if public {
				if let Some(text) = text_valid(&data.message) {
					if let Ok(mut q) = self.inbox.lock() {
						if q.len() >= MAX_HISTORY {
							q.pop_front();
						}
						q.push_back(Message {
							source: "minecraft",
							name: data.player.get_name(),
							text: text.to_owned(),
						});
					}
				}
			}
		}
	}
}
struct Session {
	id: String,
	expires: Instant,
	last_send: Option<Instant>,
}
pub struct Chat {
	inbox: Inbox,
	history: VecDeque<Message>,
	sessions: BTreeMap<String, Session>,
	last_global: Option<Instant>,
	outbound: Vec<String>,
}
impl Chat {
	pub fn new() -> Self {
		Self {
			inbox: Inbox::default(),
			history: VecDeque::new(),
			sessions: BTreeMap::new(),
			last_global: None,
			outbound: Vec::new(),
		}
	}
	pub async fn register(
		&self,
		context: &Context,
		state: Arc<Mutex<Option<State>>>,
	) -> pumpkin_plugin_api::Result<()> {
		context.register_event_handler::<PlayerChatEvent, _>(
			ChatEvent {
				inbox: self.inbox.clone(),
			},
			EventPriority::Lowest,
			false,
		);
		let perm = "minedmap-pumpkin:chatlink";
		context
			.register_permission(&Permission {
				node: perm.into(),
				description: "Pair your own MinedMap chat session".into(),
				default: PermissionDefault::Allow,
				children: vec![],
			})
			.map_err(|e| format!("Register chat permission: {e}"))?;
		let cmd = Command::new(
			&["mmchatlink".to_owned()],
			"Create a private web chat session",
		)
		.execute(LinkCommand { state });
		context.register_command(cmd, perm.to_string()).await;
		Ok(())
	}
	fn push(&mut self, m: Message) {
		if self.history.len() >= MAX_HISTORY {
			self.history.pop_front();
		}
		self.history.push_back(m);
	}
	pub fn take_outbound(&mut self) -> Vec<String> {
		std::mem::take(&mut self.outbound)
	}
	pub fn step(&mut self) {
		let now = Instant::now();
		self.sessions.retain(|_, s| s.expires > now);
		let pending = self
			.inbox
			.lock()
			.map(|mut q| std::mem::take(&mut *q))
			.unwrap_or_default();
		for m in pending {
			self.push(m);
		}
	}
	fn issue(&mut self, id: String) -> Option<String> {
		self.step();
		self.sessions.retain(|_, s| s.id != id);
		if self.sessions.len() >= MAX_SESSIONS {
			return None;
		}
		let token = fresh_token();
		self.sessions.insert(
			token.clone(),
			Session {
				id,
				expires: Instant::now() + SESSION_TTL,
				last_send: None,
			},
		);
		Some(token)
	}
	pub fn read(&self, identity: &Identity, peer: IpAddr, header: &[u8]) -> Value {
		let candidate = identity.candidate(peer, header);
		let auth = candidate.as_ref().and_then(|(id, name)| {
			let session = self.sessions.get(bearer(header)?)?;
			(session.id == *id && session.expires > Instant::now()).then_some(name)
		});
		let messages: Vec<_> = if auth.is_some() {
			self.history
				.iter()
				.map(|m| json!({"source":m.source,"name":m.name,"text":m.text}))
				.collect()
		} else {
			Vec::new()
		};
		json!({"recognized":candidate.is_some(),"authenticated":auth.is_some(),"name":auth,"messages":messages})
	}
	pub fn send(
		&mut self,
		identity: &Identity,
		peer: IpAddr,
		header: &[u8],
		body: &[u8],
	) -> Response {
		let deny = || Response::text("403 Forbidden", "Chat unavailable");
		if !identity.online_mode() {
			return deny();
		}
		let Some((id, name)) = identity.candidate(peer, header) else {
			return deny();
		};
		let Some(token) = bearer(header) else {
			return deny();
		};
		let Some(session) = self.sessions.get_mut(token) else {
			return deny();
		};
		let now = Instant::now();
		if session.id != id || session.expires <= now {
			return deny();
		}
		let Some(text) = std::str::from_utf8(body).ok().and_then(web_text) else {
			return Response::text(
				"400 Bad Request",
				"Only ordinary text messages are accepted",
			);
		};
		if session
			.last_send
			.is_some_and(|t| now.duration_since(t) < MIN_INTERVAL)
			|| self
				.last_global
				.is_some_and(|t| now.duration_since(t) < Duration::from_millis(250))
		{
			return Response::text(
				"429 Too Many Requests",
				"Please wait before sending another message",
			);
		}
		session.last_send = Some(now);
		self.last_global = Some(now);
		// This is the ONLY game-side action reachable from HTTP. No command execution.
		self.outbound.push(format!("[Web] {name}: {text}"));
		self.push(Message {
			source: "web",
			name,
			text: text.to_owned(),
		});
		crate::json(json!({"ok":true}))
	}
}
struct LinkCommand {
	state: Arc<Mutex<Option<State>>>,
}
impl CommandHandler for LinkCommand {
	async fn handle(
		&self,
		sender: CommandSender,
		server: Server,
		_args: ConsumedArgs,
	) -> Result<i32, CommandError> {
		let fail = || {
			CommandError::CommandFailed(TextComponent::text(
				"Chat pairing requires a connected authenticated player and a unique registered IP. Try again after a few seconds.",
			))
		};
		let player = sender.as_player().ok_or_else(fail)?;
		if !server.is_online_mode() {
			return Err(fail());
		}
		let id = player_id(&player);
		let token = {
			let mut guard = self.state.lock().map_err(|_| fail())?;
			let state = guard.as_mut().ok_or_else(fail)?;
			if !state.identity.can_pair(&player) {
				return Err(fail());
			}
			state.chat.issue(id).ok_or_else(fail)?
		};
		// Private in-game message, not a broadcast or server log.
		sender.send_system_message(TextComponent::text(&format!(
			"MinedMap private chat key (12 hours; do not share): {token}"
		)));
		Ok(1)
	}
}
#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn plain_text_only() {
		assert_eq!(web_text(" Bonjour "), Some("Bonjour"));
		for s in [
			"",
			" /stop",
			"/op me",
			"a\nb",
			"§4a",
			"sms hi",
			"SERVERMSG hi",
			"srvmsg hi",
		] {
			assert!(web_text(s).is_none(), "{s:?}");
		}
		assert_eq!(
			web_text("<script>hello</script>"),
			Some("<script>hello</script>")
		);
		assert!(web_text(&"a".repeat(257)).is_none());
	}
	#[test]
	fn bearer_strict() {
		let k = "a".repeat(64);
		let h = format!("GET /chat.json HTTP/1.1\r\nAuthorization: Bearer {k}\r\n\r\n");
		assert_eq!(bearer(h.as_bytes()), Some(k.as_str()));
		let h = format!(
			"GET /chat.json HTTP/1.1\r\nAuthorization: Bearer {k}\r\nauthorization: Bearer {k}\r\n\r\n"
		);
		assert!(bearer(h.as_bytes()).is_none());
		assert!(bearer(b"GET /chat.json HTTP/1.1\r\n\r\n").is_none());
	}
}
