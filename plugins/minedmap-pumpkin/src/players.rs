//! Public map player positions; expose only validated official skin texture URLs.
use pumpkin_plugin_api::Server;
fn skin_url(value: &str) -> Option<String> {
	if value.len() > 16384 {
		return None;
	}
	let mut out = Vec::new();
	let mut acc = 0u32;
	let mut bits = 0;
	for b in value.bytes() {
		let n = match b {
			b'A'..=b'Z' => b - b'A',
			b'a'..=b'z' => b - b'a' + 26,
			b'0'..=b'9' => b - b'0' + 52,
			b'+' => 62,
			b'/' => 63,
			b'=' => break,
			_ => return None,
		};
		acc = (acc << 6) | u32::from(n);
		bits += 6;
		if bits >= 8 {
			bits -= 8;
			out.push((acc >> bits) as u8);
		}
	}
	let v: serde_json::Value = serde_json::from_slice(&out).ok()?;
	let u = v.get("textures")?.get("SKIN")?.get("url")?.as_str()?;
	let hash = u
		.strip_prefix("https://textures.minecraft.net/texture/")
		.or_else(|| u.strip_prefix("http://textures.minecraft.net/texture/"))?;
	if !(32..=64).contains(&hash.len()) || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
		return None;
	}
	Some(format!("https://textures.minecraft.net/texture/{hash}"))
}
pub fn snapshot(server: &Server, world: Option<&str>) -> serde_json::Value {
	let mut list = Vec::new();
	for p in server.get_all_players().into_iter().take(128) {
		let w = p.get_world();
		if Some(w.get_id().as_str()) != world {
			continue;
		}
		let d = w.get_dimension();
		let Some(dim) = d.strip_prefix("minecraft:") else {
			continue;
		};
		if !crate::cache::DIMENSIONS.contains(&dim) {
			continue;
		}
		let (x, y, z) = p.get_position();
		if ![x, y, z].iter().all(|v| v.is_finite()) {
			continue;
		}
		let skin = p.get_skin().and_then(|s| skin_url(&s.value));
		list.push(
			serde_json::json!({"name":p.get_name(),"dimension":dim,"x":x,"y":y,"z":z,"skin":skin}),
		);
	}
	serde_json::Value::Array(list)
}
#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn invalid_skin() {
		assert!(skin_url("!!!").is_none());
		assert!(skin_url("e30=").is_none());
	}
}
