//! Private IP history. A match is an identity hint, NEVER authentication.
use pumpkin_plugin_api::{
    Context, Server,
    events::{EventData, EventHandler, EventPriority, PlayerJoinEvent},
    player::Player,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    fs, io::{Read, Write}, net::{IpAddr, SocketAddr}, path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
const MAX_PLAYERS: usize = 10000;
const MAX_FILE: u64 = 8 * 1024 * 1024;
const HISTORY: usize = 5;
const MAX_INBOX: usize = 4096;

fn canonical(ip: IpAddr) -> IpAddr {
    match ip { IpAddr::V6(v) => v.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip), _ => ip }
}
fn usable(ip: IpAddr) -> bool { !ip.is_unspecified() && !ip.is_multicast() && !ip.is_loopback() }
fn player_ip(s: &str) -> Option<IpAddr> {
    let ip = s.parse::<IpAddr>().ok().or_else(|| s.parse::<SocketAddr>().ok().map(|a| a.ip()))?;
    let ip = canonical(ip);
    usable(ip).then_some(ip)
}
fn uuid_valid(s: &str) -> bool { s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) }
fn name_valid(s: &str) -> bool { !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control) }
#[derive(Clone, Debug, PartialEq, Eq)]
struct Observation { id: String, name: String, ip: IpAddr }
fn observation(p: &Player) -> Option<Observation> {
    let u = p.get_id();
    let id = format!("{:016x}{:016x}", u.high, u.low);
    let name = p.get_name();
    let ip = player_ip(&p.get_ip())?;
    name_valid(&name).then_some(Observation { id, name, ip })
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry { name: String, ips: VecDeque<IpAddr> }
#[derive(Default)]
struct Registry { players: BTreeMap<String, Entry> }
impl Registry {
    fn observe(&mut self, o: Observation) -> bool {
        if !uuid_valid(&o.id) || !name_valid(&o.name) || !usable(o.ip) { return false; }
        if self.players.len() >= MAX_PLAYERS && !self.players.contains_key(&o.id) { return false; }
        let e = self.players.entry(o.id).or_insert_with(|| Entry { name: String::new(), ips: VecDeque::new() });
        if e.name == o.name && e.ips.back() == Some(&o.ip) { return false; }
        e.name = o.name;
        e.ips.retain(|ip| *ip != o.ip);
        e.ips.push_back(o.ip);
        while e.ips.len() > HISTORY { e.ips.pop_front(); }
        true
    }
    fn candidate(&self, ip: IpAddr) -> Option<&Entry> {
        let mut matches = self.players.values().filter(|e| e.ips.contains(&ip));
        let first = matches.next()?;
        if matches.next().is_some() { None } else { Some(first) }
    }
    fn encode(&self) -> Result<Vec<u8>, String> {
        let players: BTreeMap<_, _> = self.players.iter().map(|(id, e)| (id, json!({"name":e.name,"ips":e.ips.iter().map(ToString::to_string).collect::<Vec<_>>()}))).collect();
        let bytes = serde_json::to_vec_pretty(&json!({"version":1,"players":players})).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_FILE { return Err("IP registry size limit".into()); }
        Ok(bytes)
    }
    fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() as u64 > MAX_FILE { return Err("IP registry size limit".into()); }
        let v: Value = serde_json::from_slice(bytes).map_err(|_| "Invalid IP registry JSON")?;
        let bad = || "Invalid IP registry schema".to_owned();
        if v["version"].as_u64() != Some(1) { return Err(bad()); }
        let players = v["players"].as_object().ok_or_else(bad)?;
        if players.len() > MAX_PLAYERS { return Err(bad()); }
        let mut r = Self::default();
        for (id, value) in players {
            if !uuid_valid(id) { return Err(bad()); }
            let name = value["name"].as_str().filter(|n| name_valid(n)).ok_or_else(bad)?;
            let ips = value["ips"].as_array().ok_or_else(bad)?;
            if ips.is_empty() || ips.len() > HISTORY { return Err(bad()); }
            let mut list = VecDeque::new();
            for raw in ips {
                let ip = raw.as_str().and_then(|s| s.parse::<IpAddr>().ok()).map(canonical).filter(|ip| usable(*ip)).ok_or_else(bad)?;
                if list.contains(&ip) { return Err(bad()); }
                list.push_back(ip);
            }
            r.players.insert(id.clone(), Entry { name: name.to_owned(), ips: list });
        }
        Ok(r)
    }
    fn load(path: &Path) -> Result<Self, String> {
        let f = match fs::File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.to_string()),
        };
        let mut bytes = Vec::new();
        f.take(MAX_FILE + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        Self::decode(&bytes)
    }
    fn save(&self, path: &Path) -> Result<(), String> {
        let bytes = self.encode()?;
        let tmp = path.with_extension("json.tmp");
        let result = (|| {
            let mut f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
            f.write_all(&bytes).map_err(|e| e.to_string())?;
            f.flush().map_err(|e| e.to_string())?;
            drop(f);
            fs::rename(&tmp, path).map_err(|e| e.to_string())
        })();
        if result.is_err() { let _ = fs::remove_file(&tmp); }
        result
    }
}

// Off by default. Never trust arbitrary X-Forwarded-For or CF-Connecting-IP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WebMode { Off, Direct, Proxy(IpAddr) }
impl WebMode {
    fn parse(mode: &str, proxy: &str) -> Result<Self, String> {
        match mode {
            "off" => Ok(Self::Off),
            "direct" if proxy.is_empty() => Ok(Self::Direct),
            "proxy" => proxy.parse::<IpAddr>().map(canonical).ok().filter(|p| !p.is_unspecified() && !p.is_multicast()).map(Self::Proxy).ok_or_else(|| "MINEDMAP_TRUSTED_PROXY_IP must be one exact IP".into()),
            _ => Err("Invalid MINEDMAP_WEB_IP_MODE (off/direct/proxy)".into()),
        }
    }
    fn resolve(self, peer: IpAddr, header: &[u8]) -> Option<IpAddr> {
        let peer = canonical(peer);
        match self {
            Self::Off => None,
            Self::Direct => usable(peer).then_some(peer),
            Self::Proxy(p) if p == peer => forwarded_ip(header),
            Self::Proxy(_) => None,
        }
    }
}
fn forwarded_ip(header: &[u8]) -> Option<IpAddr> {
    let text = std::str::from_utf8(header).ok()?;
    let (head, _) = text.split_once("\r\n\r\n")?;
    let mut found = None;
    for line in head.split("\r\n").skip(1) {
        // Reject obs-fold and malformed header lines rather than guessing.
        if line.starts_with(' ') || line.starts_with('\t') { return None; }
        let (key, value) = line.split_once(':')?;
        if key.eq_ignore_ascii_case("X-MinedMap-Client-IP") {
            if found.is_some() { return None; }
            let ip = canonical(value.trim().parse::<IpAddr>().ok()?);
            if !usable(ip) { return None; }
            found = Some(ip);
        }
    }
    found
}
type Inbox = Arc<Mutex<Vec<Observation>>>;
struct Joined { inbox: Inbox }
impl EventHandler<PlayerJoinEvent> for Joined {
    fn handle(&self, server: Server, event: EventData<PlayerJoinEvent>) -> EventData<PlayerJoinEvent> {
        if !event.cancelled && server.is_online_mode() {
            if let Some(o) = observation(&event.player) {
                if let Ok(mut inbox) = self.inbox.lock() {
                    if inbox.len() < MAX_INBOX { inbox.push(o); }
                }
            }
        }
        event
    }
}
pub struct Identity {
    registry: Option<Registry>, path: PathBuf, mode: WebMode, inbox: Inbox,
    online_mode: bool, dirty: bool, tick: u64,
}
impl Identity {
    pub fn new(root: &Path) -> Self {
        let path = root.join("player-ips.json");
        let registry = match Registry::load(&path) {
            Ok(r) => Some(r),
            Err(_) => { tracing::warn!("MinedMap IP registry unreadable; identity disabled; original file retained"); None }
        };
        let mode = match WebMode::parse(&std::env::var("MINEDMAP_WEB_IP_MODE").unwrap_or_else(|_| "off".into()), &std::env::var("MINEDMAP_TRUSTED_PROXY_IP").unwrap_or_default()) {
            Ok(m) => m,
            Err(e) => { tracing::warn!("MinedMap: {e}; web identification disabled"); WebMode::Off }
        };
        Self { registry, path, mode, inbox: Inbox::default(), online_mode: false, dirty: false, tick: 0 }
    }
    pub fn register(&self, context: &Context) -> pumpkin_plugin_api::Result<()> {
        context.register_event_handler::<PlayerJoinEvent, _>(Joined { inbox: self.inbox.clone() }, EventPriority::Lowest, false)?;
        Ok(())
    }
    pub fn step(&mut self, server: &Server) {
        self.tick = self.tick.wrapping_add(1);
        if self.tick % 20 != 1 { return; }
        self.online_mode = server.is_online_mode();
        let pending = self.inbox.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
        if !self.online_mode { return; }
        if let Some(r) = self.registry.as_mut() {
            for o in pending { self.dirty |= r.observe(o); }
            // Also covers players already connected when the plugin was loaded.
            for p in server.get_all_players() {
                if let Some(o) = observation(&p) { self.dirty |= r.observe(o); }
            }
        }
        self.flush();
    }
    pub fn flush(&mut self) {
        if !self.dirty { return; }
        if let Some(r) = &self.registry {
            match r.save(&self.path) {
                Ok(()) => self.dirty = false,
                Err(_) => tracing::warn!("MinedMap IP registry write failed; identification disabled until saved"),
            }
        }
    }
    pub(crate) fn candidate(&self, peer:IpAddr, header:&[u8])->Option<(String,String)> {
        if !self.online_mode || self.dirty{return None;}
        let ip=self.mode.resolve(peer,header)?;
        let mut matches=self.registry.as_ref()?.players.iter().filter(|(_,e)|e.ips.contains(&ip));
        let (id,entry)=matches.next()?;
        if matches.next().is_some(){return None;}Some((id.clone(),entry.name.clone()))
    }
    pub(crate) fn can_pair(&self,p:&Player)->bool{
        if !self.online_mode||self.dirty||self.mode==WebMode::Off{return false;}
        let Some(o)=observation(p)else{return false;};
        let Some(r)=&self.registry else{return false;};
        let mut matches=r.players.iter().filter(|(_,e)|e.ips.contains(&o.ip));
        matches.next().is_some_and(|(id,_)|*id==o.id)&&matches.next().is_none()
    }
    pub fn response(&self, peer: IpAddr, header: &[u8]) -> Value {
        let candidate = if self.online_mode && !self.dirty {
            self.mode.resolve(peer, header).and_then(|ip| self.registry.as_ref()?.candidate(ip))
        } else { None };
        // No UUID, IP, registry, permission, token or authenticated session is exposed.
        // Only a non-authorizing boolean. A later pairing flow may use the private candidate.
        json!({"recognized":candidate.is_some(),"authenticated":false})
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn ip(s: &str) -> IpAddr { s.parse().unwrap() }
    fn o(id: u8, n: u8) -> Observation { Observation { id: format!("{id:032x}"), name: format!("P{id}"), ip: ip(&format!("192.0.2.{n}")) } }
    #[test]
    fn history_recency_persistence_and_ambiguity() {
        let mut r = Registry::default();
        for n in 1..=5 { assert!(r.observe(o(1,n))); }
        assert!(!r.observe(o(1,5)));
        assert!(r.observe(o(1,1))); // refresh oldest
        assert!(r.observe(o(1,6))); // evict 2, not 1
        assert!(r.candidate(ip("192.0.2.2")).is_none());
        assert!(r.candidate(ip("192.0.2.1")).is_some());
        assert!(r.observe(o(2,1))); // NAT collision: never choose one
        assert!(r.candidate(ip("192.0.2.1")).is_none());
        let restored = Registry::decode(&r.encode().unwrap()).unwrap();
        assert_eq!(restored.players,r.players);
        assert!(restored.candidate(ip("192.0.2.1")).is_none());
        assert!(Registry::decode(b"{}").is_err());
    }
    #[test]
    fn trust_boundary() {
        let peer = ip("172.20.0.1");
        let h = b"GET /identity.json HTTP/1.1\r\nX-MinedMap-Client-IP: 192.0.2.9\r\n\r\n";
        assert_eq!(WebMode::Off.resolve(peer,h),None);
        assert_eq!(WebMode::Direct.resolve(peer,h),Some(peer));
        assert_eq!(WebMode::Proxy(peer).resolve(peer,h),Some(ip("192.0.2.9")));
        assert_eq!(WebMode::Proxy(peer).resolve(ip("172.20.0.2"),h),None);
        for bad in ["X-MinedMap-Client-IP: 192.0.2.9, 192.0.2.8", "X-MinedMap-Client-IP: 192.0.2.9\r\nx-minedmap-client-ip: 192.0.2.9", "X-Forwarded-For: 192.0.2.9", "X-MinedMap-Client-IP: 192.0.2.9:123", "X-MinedMap-Client-IP: 127.0.0.1"] {
            let request = format!("GET /identity.json HTTP/1.1\r\n{bad}\r\n\r\n");
            assert_eq!(WebMode::Proxy(peer).resolve(peer,request.as_bytes()),None);
        }
        assert_eq!(player_ip("[::ffff:192.0.2.9]:25565"),Some(ip("192.0.2.9")));
        assert_eq!(player_ip("192.0.2.9:25565"),Some(ip("192.0.2.9")));
        assert!(WebMode::parse("proxy", "172.20.0.0/16").is_err());
    }
}
