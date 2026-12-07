//! 0035: one persistent WebP-only pyramid; HTTP sees only the published reader.
use crate::texture::Atlas;
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use image::{
	ExtendedColorType, ImageEncoder, RgbaImage,
	imageops::{self, FilterType},
};
use serde_json::{Value, json};
use std::{
	collections::{BTreeMap, BTreeSet, VecDeque},
	fs,
	io::{Read, Write},
	path::{Path, PathBuf},
};
use xxhash_rust::xxh64::xxh64;
const RECIPE_BYTES: usize = 64 * 64 * 11;
fn pack_recipes(raw: &[u8]) -> Result<Vec<u8>, String> {
	let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
	z.write_all(raw).map_err(err)?;
	z.finish().map_err(err)
}
fn unpack_recipes(bytes: &[u8]) -> Result<Vec<u8>, String> {
	let mut raw = Vec::new();
	ZlibDecoder::new(bytes)
		.take((RECIPE_BYTES + 1) as u64)
		.read_to_end(&mut raw)
		.map_err(err)?;
	if raw.len() != RECIPE_BYTES {
		return Err("Invalid recipe size".into());
	}
	Ok(raw)
}
pub const DIMENSIONS: [&str; 3] = ["overworld", "the_nether", "the_end"];
const SIZE: u32 = 512;
const MAX_LEVEL: u8 = 9;
const MAX_IMAGE: usize = 2 * 1024 * 1024;
const MAX_META: usize = 2 * 1024 * 1024;
fn err(e: impl std::fmt::Display) -> String {
	e.to_string()
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
	pub dim: usize,
	pub x: i32,
	pub z: i32,
}
impl Key {
	pub fn new(dim: &str, x: &str, z: &str) -> Option<Self> {
		let dim = DIMENSIONS.iter().position(|v| *v == dim)?;
		let x = x.parse::<i32>().ok()?;
		let z = z.parse::<i32>().ok()?;
		if x.unsigned_abs() > 1_875_000 || z.unsigned_abs() > 1_875_000 {
			return None;
		}
		Some(Self { dim, x, z })
	}
	fn tile(self) -> TileKey {
		TileKey {
			dim: self.dim,
			level: 1,
			x: self.x.div_euclid(4),
			z: self.z.div_euclid(4),
		}
	}
	fn slot(self) -> usize {
		(self.z.rem_euclid(4) * 4 + self.x.rem_euclid(4)) as usize
	}
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct TileKey {
	dim: usize,
	level: u8,
	x: i32,
	z: i32,
}
impl TileKey {
	fn valid(self) -> bool {
		self.dim < 3
			&& (1..=MAX_LEVEL).contains(&self.level)
			&& self.x.unsigned_abs() <= 468751 / (1u32 << (self.level - 1)) + 1
			&& self.z.unsigned_abs() <= 468751 / (1u32 << (self.level - 1)) + 1
	}
	fn parent(self) -> Option<Self> {
		(self.level < MAX_LEVEL).then(|| Self {
			dim: self.dim,
			level: self.level + 1,
			x: self.x.div_euclid(2),
			z: self.z.div_euclid(2),
		})
	}
	fn children(self) -> [Self; 4] {
		std::array::from_fn(|i| Self {
			dim: self.dim,
			level: self.level - 1,
			x: self.x * 2 + (i % 2) as i32,
			z: self.z * 2 + (i / 2) as i32,
		})
	}
	fn stem(self) -> String {
		format!("{}_{}", self.x, self.z)
	}
}
fn read_limited(path: &Path, max: usize) -> Result<Vec<u8>, String> {
	let mut b = Vec::new();
	fs::File::open(path)
		.map_err(err)?
		.take(max as u64 + 1)
		.read_to_end(&mut b)
		.map_err(err)?;
	if b.len() > max {
		return Err("Oversize map data".into());
	}
	Ok(b)
}
fn atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
	fs::create_dir_all(path.parent().ok_or("Missing map parent")?).map_err(err)?;
	let mut tmp = path.as_os_str().to_os_string();
	tmp.push(".tmp");
	let tmp = PathBuf::from(tmp);
	let result = (|| {
		let mut f = fs::File::create(&tmp).map_err(err)?;
		f.write_all(bytes).map_err(err)?;
		f.flush().map_err(err)?;
		drop(f);
		fs::rename(&tmp, path).map_err(err)
	})();
	if result.is_err() {
		let _ = fs::remove_file(tmp);
	}
	result
}
fn is_webp(b: &[u8]) -> bool {
	b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP".as_slice())
}
fn lossless(img: &RgbaImage) -> Result<Vec<u8>, String> {
	let mut b = Vec::new();
	image::codecs::webp::WebPEncoder::new_lossless(&mut b)
		.write_image(
			img.as_raw(),
			img.width(),
			img.height(),
			ExtendedColorType::Rgba8,
		)
		.map_err(err)?;
	Ok(b)
}

// 0 = lossless; 70..=100 = lossy. 255 is an interrupted publication marker.
fn valid_quality(q: u8) -> bool {
	q == 0 || (70..=100).contains(&q)
}
fn quality_label(q: u8) -> String {
	if q == 0 {
		"lossless".into()
	} else {
		format!("q{q}")
	}
}
fn parse_quality(v: &Value) -> Result<u8, String> {
	let s = v
		.get("webp_quality")
		.and_then(Value::as_str)
		.ok_or("webp_quality must be lossless or q70..q100")?;
	if s == "lossless" {
		return Ok(0);
	}
	let q = s
		.strip_prefix('q')
		.and_then(|n| n.parse::<u8>().ok())
		.filter(|q| (70..=100).contains(q));
	q.filter(|q| s == format!("q{q}"))
		.ok_or_else(|| "webp_quality must be lossless or q70..q100".into())
}
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
	pub map_centers: [[i32; 2]; 3],
	pub map_zooms: [u8; 3],
	pub map_spawn: [bool; 3],
	pub quality: u8,
	pub nether_height: i32,
	pub show_dimensions: [bool; 3],
	pub show_stats: bool,
	pub max_clients: usize,
	pub accept_per_cycle: usize,
	pub parallel_loads: usize,
	pub show_coordinates: bool,
	pub show_biome: bool,
	pub show_prediction_debug: bool,
	pub panel_opacity: u8,
	pub text_color: String,
	pub text_size: u8,
}
impl Default for Settings {
	fn default() -> Self {
		Self {
			map_centers: [[0, 0]; 3],
			map_zooms: [4; 3],
			map_spawn: [false; 3],
			quality: 0,
			nether_height: 75,
			max_clients: 128,
			accept_per_cycle: 32,
			parallel_loads: 32,
			show_dimensions: [true; 3],
			show_stats: true,
			show_coordinates: true,
			show_biome: true,
			show_prediction_debug: false,
			panel_opacity: 75,
			text_color: "#FF00AA".into(),
			text_size: 18,
		}
	}
}
#[cfg(test)]
#[test]
fn prediction_debug_setting_0056() {
	assert!(
		!Settings::parse("[interface]\nshow_stats=true\n")
			.unwrap()
			.show_prediction_debug
	);
	let v =
		Settings::parse("[render]\nwebp_quality=q99\n[interface]\nshow_prediction_debug=true\n")
			.unwrap();
	assert!(v.show_prediction_debug);
	assert_eq!(v.quality, 99);
	assert_eq!(v.interface_json()["show_prediction_debug"], true);
	assert!(Settings::parse("[interface]\nshow_prediction_debug=maybe\n").is_err());
}
#[cfg(test)]
#[test]
fn map_center_settings_0066() {
	let d = Settings::parse("").unwrap();
	assert_eq!(d.map_centers, [[0, 0]; 3]);
	assert_eq!(d.map_zooms, [4; 3]);
	let s=Settings::parse("[render]\nwebp_quality=q99\nnether_height=75\n[map_center]\noverworld_x=-123\nnether_z=456\nend_x=900\nnether_zoom=9\nend_zoom=0\n").unwrap();
	assert_eq!(s.map_centers, [[-123, 0], [0, 456], [900, 0]]);
	assert_eq!(s.map_zooms, [4, 9, 0]);
	assert_eq!(s.quality, 99);
	assert_eq!(s.nether_height, 75);
	assert_eq!(
		s.interface_json()["map_centers"],
		json!([[-123, 0], [0, 456], [900, 0]])
	);
	assert!(Settings::parse("[map_center]\nnether_zoom=10\n").is_err());
	assert!(Settings::parse("[map_center]\nend_x=30000001\n").is_err());
}
impl Settings {
	pub fn parse(input: &str) -> Result<Self, String> {
		let mut v = Self::default();
		let mut section = "";
		let mut seen = BTreeSet::new();
		for (i, line) in input.lines().enumerate() {
			let line = line.trim();
			if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
				continue;
			}
			if let Some(s) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
				section = s.trim();
				continue;
			}
			let (key, value) = line
				.split_once('=')
				.ok_or_else(|| format!("config.ini line {}: expected key=value", i + 1))?;
			let key = key.trim();
			let value = value.trim();
			if !seen.insert((section, key)) {
				return Err(format!("Duplicate INI key {section}.{key}"));
			}
			let boolean = || match value {
				"true" | "yes" | "1" => Ok(true),
				"false" | "no" | "0" => Ok(false),
				_ => Err(format!("Invalid boolean {section}.{key}")),
			};
			let number = |lo: i32, hi: i32| {
				value
					.parse::<i32>()
					.ok()
					.filter(|n| (lo..=hi).contains(n))
					.ok_or_else(|| format!("{section}.{key} must be {lo}..{hi}"))
			};
			match (section, key) {
				("map_center", "overworld_x") => v.map_centers[0][0] = number(-30000000, 30000000)?,
				("map_center", "overworld_z") => v.map_centers[0][1] = number(-30000000, 30000000)?,
				("map_center", "overworld_zoom") => v.map_zooms[0] = number(0, 9)? as u8,
				("map_center", "overworld_spawn") => v.map_spawn[0] = boolean()?,
				("map_center", "nether_x") => v.map_centers[1][0] = number(-30000000, 30000000)?,
				("map_center", "nether_z") => v.map_centers[1][1] = number(-30000000, 30000000)?,
				("map_center", "nether_zoom") => v.map_zooms[1] = number(0, 9)? as u8,
				("map_center", "nether_spawn") => v.map_spawn[1] = boolean()?,
				("map_center", "end_x") => v.map_centers[2][0] = number(-30000000, 30000000)?,
				("map_center", "end_z") => v.map_centers[2][1] = number(-30000000, 30000000)?,
				("map_center", "end_zoom") => v.map_zooms[2] = number(0, 9)? as u8,
				("map_center", "end_spawn") => v.map_spawn[2] = boolean()?,
				("http", "max_clients") => v.max_clients = number(1, 512)? as usize,
				("http", "accept_per_cycle") => v.accept_per_cycle = number(1, 128)? as usize,
				("interface", "parallel_loads") => v.parallel_loads = number(1, 128)? as usize,
				("render", "webp_quality") => {
					v.quality = parse_quality(&json!({"webp_quality":value}))?
				}
				("render", "nether_height") => v.nether_height = number(16, 127)?,
				("dimensions", "show_overworld") => v.show_dimensions[0] = boolean()?,
				("dimensions", "show_nether") => v.show_dimensions[1] = boolean()?,
				("dimensions", "show_end") => v.show_dimensions[2] = boolean()?,
				("interface", "show_stats") => v.show_stats = boolean()?,
				("interface", "show_coordinates") => v.show_coordinates = boolean()?,
				("interface", "show_biome") => v.show_biome = boolean()?,
				("interface", "show_prediction_debug") => v.show_prediction_debug = boolean()?,
				("interface", "panel_opacity") => v.panel_opacity = number(50, 100)? as u8,
				("overlay", "text_size") => v.text_size = number(10, 36)? as u8,
				("overlay", "text_color") => {
					if value.len() != 7
						|| !value.starts_with('#')
						|| !value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
					{
						return Err("text_color must be #RRGGBB".into());
					}
					v.text_color = value.into();
				}
				_ => return Err(format!("Unknown INI setting {section}.{key}")),
			}
		}
		Ok(v)
	}
	pub fn interface_json(&self) -> Value {
		json!({"map_centers":self.map_centers,"map_zooms":self.map_zooms,"map_spawn":self.map_spawn,"parallel_loads":self.parallel_loads,"show_dimensions":self.show_dimensions,"show_stats":self.show_stats,"show_coordinates":self.show_coordinates,"show_biome":self.show_biome,"show_prediction_debug":self.show_prediction_debug,"panel_opacity":self.panel_opacity,"text_color":self.text_color,"text_size":self.text_size})
	}
	pub fn load(root: &Path) -> Result<Self, String> {
		ensure_quality_config(root)?;
		read_settings(&root.join("config.ini"))
	}
}
fn read_settings(path: &Path) -> Result<Settings, String> {
	let b = read_limited(path, 16384)?;
	Settings::parse(std::str::from_utf8(&b).map_err(err)?)
}
fn default_config(q: u8) -> String {
	format!(
		"; MinedMap settings. Edit and save.\n[render]\nwebp_quality = {}\nnether_height = 75\n\n[map_center]\n; Coordinates in blocks; zoom Z0..Z9 (Z0 is closest).\noverworld_x = 0\noverworld_z = 0\noverworld_zoom = 4\noverworld_spawn = 0\nnether_x = 0\nnether_z = 0\nnether_zoom = 4\nnether_spawn = 0\nend_x = 0\nend_z = 0\nend_zoom = 4\nend_spawn = 0\n\n[dimensions]\nshow_overworld = true\nshow_nether = true\nshow_end = true\n\n[interface]\nshow_stats = true\nshow_coordinates = true\nshow_biome = true\nshow_prediction_debug = false\nparallel_loads = 32\npanel_opacity = 75\n\n[http]\nmax_clients = 128\naccept_per_cycle = 32\n\n[overlay]\ntext_color = #FF00AA\ntext_size = 18\n",
		quality_label(q)
	)
}
// Preserve every existing byte; insert only missing keys at the end of their section.
fn complete_config(input: &str, defaults: &str) -> Result<String, String> {
	Settings::parse(input)?;
	let mut groups: Vec<(&str, Vec<(&str, &str)>)> = Vec::new();
	for line in defaults.lines() {
		let t = line.trim();
		if let Some(s) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
			groups.push((s, Vec::new()));
		} else if !t.starts_with(';') && !t.starts_with('#') {
			if let Some((k, _)) = t.split_once('=') {
				if let Some(g) = groups.last_mut() {
					g.1.push((k.trim(), line));
				}
			}
		}
	}
	let mut section = "";
	let mut seen = BTreeSet::new();
	let mut sections = BTreeSet::new();
	for line in input.lines() {
		let t = line.trim();
		if let Some(s) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
			section = s.trim();
			sections.insert(section);
		} else if !t.starts_with(';') && !t.starts_with('#') {
			if let Some((k, _)) = t.split_once('=') {
				seen.insert((section, k.trim()));
			}
		}
	}
	let mut output = String::new();
	let mut done = BTreeSet::new();
	section = "";
	let flush = |out: &mut String, s: &str, done: &mut BTreeSet<String>| {
		if !done.insert(s.to_owned()) {
			return;
		}
		if let Some((_, keys)) = groups.iter().find(|(name, _)| *name == s) {
			for (key, line) in keys {
				if !seen.contains(&(s, *key)) {
					if !out.is_empty() && !out.ends_with('\n') {
						out.push('\n');
					}
					out.push_str(line);
					out.push('\n');
				}
			}
		}
	};
	for line in input.split_inclusive('\n') {
		let t = line.trim();
		if let Some(s) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
			flush(&mut output, section, &mut done);
			section = s.trim();
		}
		output.push_str(line);
	}
	flush(&mut output, section, &mut done);
	for (name, _) in &groups {
		if !sections.contains(name) {
			if !output.is_empty() && !output.ends_with('\n') {
				output.push('\n');
			}
			if !output.is_empty() {
				output.push('\n');
			}
			output.push_str(&format!("[{name}]\n"));
			flush(&mut output, name, &mut done);
		}
	}
	Settings::parse(&output)?;
	Ok(output)
}
pub fn ensure_quality_config(root: &Path) -> Result<(), String> {
	let path = root.join("config.ini");
	if !path.exists() {
		let old = root.join("config.json");
		let q = if old.exists() {
			let v: Value = serde_json::from_slice(&read_limited(&old, 16384)?).map_err(err)?;
			parse_quality(&v)?
		} else {
			0
		};
		atomic(&path, default_config(q).as_bytes())?;
	} else {
		let bytes = read_limited(&path, 16384)?;
		let input = std::str::from_utf8(&bytes).map_err(err)?;
		let completed = complete_config(input, &default_config(0))?;
		if completed != input {
			if completed.len() > 16384 {
				return Err("Completed config.ini exceeds size limit".into());
			}
			atomic(&path, completed.as_bytes())?;
		}
	}
	Ok(())
}
#[cfg(test)]
#[test]
fn complete_config_and_spawn_0067() {
	let old = "; keep me\n[render]\nwebp_quality = q99\nnether_height = 63\n[map_center]\noverworld_x = -42\noverworld_spawn = 1\n[http]\nmax_clients = 17";
	let full = complete_config(old, &default_config(0)).unwrap();
	let s = Settings::parse(&full).unwrap();
	assert_eq!(s.quality, 99);
	assert_eq!(s.nether_height, 63);
	assert_eq!(s.map_centers[0][0], -42);
	assert_eq!(s.map_spawn, [true, false, false]);
	assert_eq!(s.max_clients, 17);
	assert!(full.contains("; keep me"));
	assert!(full.contains("end_spawn = 0"));
	assert!(full.contains("[overlay]"));
	assert_eq!(complete_config(&full, &default_config(0)).unwrap(), full);
	assert_eq!(
		complete_config(&default_config(99), &default_config(0)).unwrap(),
		default_config(99)
	);
	assert_eq!(
		Settings::parse("[map_center]\nnether_spawn=true\nend_spawn=1\n")
			.unwrap()
			.map_spawn,
		[false, true, true]
	);
	assert!(complete_config("[map_center]\nend_spawn=2\n", &default_config(0)).is_err());
}
fn read_quality(path: &Path) -> Result<u8, String> {
	Ok(read_settings(path)?.quality)
}
fn encode_map(img: &RgbaImage, q: u8) -> Result<Vec<u8>, String> {
	if q == 0 {
		return lossless(img);
	}
	if !valid_quality(q) {
		return Err("Invalid WebP quality".into());
	}
	tola_webp::encode_rgba(img.as_raw(), img.width(), img.height(), q)
		.map_err(|e| format!("WebP encode: {e:?}"))
}

fn load_webp(path: &Path, size: u32) -> Result<RgbaImage, String> {
	let b = read_limited(path, MAX_IMAGE)?;
	if !is_webp(&b) {
		return Err("Not a WebP image".into());
	}
	let img = image::load_from_memory_with_format(&b, image::ImageFormat::WebP)
		.map_err(err)?
		.to_rgba8();
	if img.dimensions() != (size, size) {
		return Err("Invalid WebP dimensions".into());
	}
	Ok(img)
}
// 0040: exact nearest-neighbor sampling, no interpolated colors.
#[cfg(test)]
fn reduce(img: &RgbaImage) -> RgbaImage {
	imageops::resize(img, 256, 256, FilterType::Nearest)
}
// 0036: avoid allocating and resampling a chunk already at target size.

#[derive(Clone, Copy)]
struct ParentUpdate {
	base_commits: u64,
	at: std::time::Instant,
	mask: u8,
}
fn defer_parent(
	last: ParentUpdate,
	commits: u64,
	elapsed: std::time::Duration,
	level: u8,
	mask: u8,
) -> bool {
	// First publication is never deferred. Completing a 2x2 group is immediate.
	if mask == 15 && last.mask != 15 {
		return false;
	}
	let threshold = 4u64.pow(u32::from(level.saturating_sub(1)).min(3)).min(32);
	let ms = match level {
		2 => 1500,
		3 => 3000,
		_ => 6000,
	};
	commits.saturating_sub(last.base_commits) < threshold
		&& elapsed < std::time::Duration::from_millis(ms)
}
fn parse_stem(name: &str) -> Option<(i32, i32)> {
	let (x, z) = name.split_once('_')?;
	Some((x.parse().ok()?, z.parse().ok()?))
}
fn hex(v: u64) -> String {
	format!("{v:016x}")
}
#[derive(Clone, Copy, Debug)]
struct BaseInfo {
	mask: u16,
	revision: u64,
}
fn meta_header(b: &[u8]) -> Option<BaseInfo> {
	if b.get(..4)? != b"MMB5" {
		return None;
	}
	Some(BaseInfo {
		mask: u16::from_be_bytes(b.get(4..6)?.try_into().ok()?),
		revision: u64::from_be_bytes(b.get(6..14)?.try_into().ok()?),
	})
}
fn read_header(path: &Path) -> Result<BaseInfo, String> {
	let mut b = [0; 14];
	fs::File::open(path)
		.map_err(err)?
		.read_exact(&mut b)
		.map_err(err)?;
	meta_header(&b).ok_or_else(|| "Invalid base metadata".into())
}
fn decode_grid(path: &Path) -> Result<Vec<Option<Vec<String>>>, String> {
	let b = read_limited(path, MAX_META)?;
	if meta_header(&b).is_none() {
		return Err("Invalid base metadata".into());
	}
	let mut raw = Vec::new();
	ZlibDecoder::new(&b[14..])
		.take((MAX_META + 1) as u64)
		.read_to_end(&mut raw)
		.map_err(err)?;
	if raw.len() > MAX_META {
		return Err("Oversize biome metadata".into());
	}
	let g: Vec<Option<Vec<String>>> = serde_json::from_slice(&raw).map_err(err)?;
	if g.len() != 16 || g.iter().flatten().any(|v| v.len() != 256) {
		return Err("Invalid biome grid".into());
	}
	Ok(g)
}
fn encode_grid(g: &[Option<Vec<String>>]) -> Result<Vec<u8>, String> {
	let raw = serde_json::to_vec(g).map_err(err)?;
	if raw.len() > MAX_META {
		return Err("Oversize biome metadata".into());
	}
	let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
	z.write_all(&raw).map_err(err)?;
	z.finish().map_err(err)
}

/// The HTTP layer receives only this immutable, read-only view. No renderer or queue access.
pub struct Published {
	atlas: Atlas,
	atlas_id: u64,
	root: PathBuf,
	versions: BTreeMap<TileKey, u64>,
	qualities: BTreeMap<TileKey, u8>,
	subtrees: BTreeMap<TileKey, u64>,
	bases: BTreeMap<TileKey, BaseInfo>,
}
impl Published {
	fn dir(&self, k: TileKey) -> PathBuf {
		self.root
			.join(DIMENSIONS[k.dim])
			.join(format!("z{}", k.level))
	}
	fn work(&self, k: TileKey) -> PathBuf {
		self.root
			.join(DIMENSIONS[k.dim])
			.join("work")
			.join(format!("z{}", k.level))
	}
	fn meta(&self, k: TileKey) -> PathBuf {
		self.work(k).join(format!("{}.meta", k.stem()))
	}
	fn base_image(&self, k: TileKey, rev: u64, light: bool) -> PathBuf {
		self.work(k).join(format!(
			"{}.{}.{}.webp",
			k.stem(),
			hex(rev),
			if light { "light" } else { "map" }
		))
	}
	fn recipes(&self, k: TileKey, rev: u64) -> PathBuf {
		self.work(k)
			.join(format!("{}.{}.blocks", k.stem(), hex(rev)))
	}
	pub fn atlas_bytes(&self) -> Vec<u8> {
		self.atlas.binary_atlas()
	}
	pub fn atlas_id(&self) -> String {
		hex(self.atlas_id)
	}
	pub fn blocks(&self, dim: usize, x: i32, z: i32) -> Option<Vec<u8>> {
		let k = TileKey {
			dim,
			level: 1,
			x,
			z,
		};
		if !k.valid() {
			return None;
		}
		let rev = *self.versions.get(&k)?;
		read_limited(&self.recipes(k, rev), MAX_META).ok()
	}
	fn sample_light(&self, k: TileKey, rev: u64) -> Result<RgbaImage, String> {
		let size = (64u32 << (k.level - 1)).min(512);
		let img = load_webp(&self.published_image(k, rev, true), size)?;
		Ok(imageops::resize(&img, 256, 256, FilterType::Nearest))
	}
	fn public_image(&self, k: TileKey, light: bool) -> PathBuf {
		self.dir(k).join(format!(
			"{}{}.webp",
			k.stem(),
			if light { ".light" } else { "" }
		))
	}
	// 0045: Z1 is published directly from its durable, revisioned base.
	fn published_image(&self, k: TileKey, rev: u64, light: bool) -> PathBuf {
		if k.level == 1 {
			self.base_image(k, rev, light)
		} else {
			self.public_image(k, light)
		}
	}
	fn stamp(&self, k: TileKey) -> PathBuf {
		self.work(k).join(format!("{}.stamp", k.stem()))
	}
	fn dirty(&self, k: TileKey) -> PathBuf {
		self.work(k).join(format!("{}.dirty", k.stem()))
	}
	fn has_files(&self, k: TileKey, rev: u64) -> bool {
		(if k.level == 1 {
			self.recipes(k, rev).is_file()
		} else if k.level == 2 {
			true
		} else {
			self.public_image(k, false).is_file()
		}) && self.published_image(k, rev, true).is_file()
	}
	pub fn image(&self, dim: usize, level: u8, x: i32, z: i32, light: bool) -> Option<Vec<u8>> {
		let k = TileKey { dim, level, x, z };
		if !k.valid() {
			return None;
		}
		let rev = *self.versions.get(&k)?;
		if k.level <= 2 && !light {
			return None;
		}
		let b = read_limited(&self.published_image(k, rev, light), MAX_IMAGE).ok()?;
		is_webp(&b).then_some(b)
	}
	// 0053: a sparse, bounded cover using only already-published descendants.
	// Never reads image files or invokes the renderer. Prefer the coarsest available
	// tile in each quadrant; a parent in the cover masks its descendants.
	pub fn fallback(&self, dim: usize, level: u8, x: i32, z: i32) -> Value {
		let root = TileKey { dim, level, x, z };
		if !root.valid() || level <= 1 {
			return json!({"tiles":[],"limited":false});
		}
		let mut covered = BTreeSet::new();
		let mut tiles = Vec::new();
		const LIMIT: usize = 128;
		for l in (1..level).rev() {
			let f = 1i32 << (level - l);
			let x0 = x * f;
			let z0 = z * f;
			for xx in x0..x0 + f {
				let lo = TileKey {
					dim,
					level: l,
					x: xx,
					z: z0,
				};
				let hi = TileKey {
					dim,
					level: l,
					x: xx,
					z: z0 + f - 1,
				};
				for (k, v) in self.versions.range(lo..=hi) {
					if (l + 1..level).any(|p| {
						let scale = 1i32 << (p - l);
						covered.contains(&TileKey {
							dim,
							level: p,
							x: k.x.div_euclid(scale),
							z: k.z.div_euclid(scale),
						})
					}) {
						continue;
					}
					if tiles.len() >= LIMIT {
						return json!({"tiles":tiles,"limited":true});
					}
					let rev = if l >= 3 {
						format!(
							"{}-{}",
							hex(*v),
							self.qualities.get(k).copied().unwrap_or(0)
						)
					} else {
						hex(*v)
					};
					covered.insert(*k);
					tiles.push(json!([l, k.x, k.z, rev]));
				}
			}
		}
		json!({"tiles":tiles,"limited":false})
	}
	// 0055: volatile subtree fingerprints. A published parent is not proof
	// of full coverage. Track every published descendant, including beneath
	// an already published parent. O(9) updates; no disk reads in HTTP queries.
	fn revision_label(&self, k: TileKey) -> Option<String> {
		self.versions.get(&k).map(|v| {
			if k.level >= 3 {
				format!(
					"{}-{}",
					hex(*v),
					self.qualities.get(&k).copied().unwrap_or(0)
				)
			} else {
				hex(*v)
			}
		})
	}
	fn subtree_part(k: TileKey, rev: u64, q: u8) -> u64 {
		let mut b = [0u8; 19];
		b[0] = k.dim as u8;
		b[1] = k.level;
		b[2..6].copy_from_slice(&k.x.to_be_bytes());
		b[6..10].copy_from_slice(&k.z.to_be_bytes());
		b[10..18].copy_from_slice(&rev.to_be_bytes());
		b[18] = q;
		xxh64(&b, 0x0055)
	}
	fn xor_subtree(&mut self, k: TileKey, part: u64) {
		let mut next = Some(k);
		while let Some(t) = next {
			*self.subtrees.entry(t).or_default() ^= part;
			next = t.parent();
		}
	}
	fn rebuild_subtrees(&mut self) {
		self.subtrees.clear();
		let entries: Vec<_> = self
			.versions
			.iter()
			.map(|(k, r)| (*k, *r, self.qualities.get(k).copied().unwrap_or(0)))
			.collect();
		for (k, r, q) in entries {
			self.xor_subtree(k, Self::subtree_part(k, r, q));
		}
	}
	fn record_version(&mut self, k: TileKey, rev: u64, q: u8) {
		let q = if k.level >= 3 { q } else { 0 };
		if let Some(old) = self.versions.get(&k).copied() {
			let oq = self.qualities.get(&k).copied().unwrap_or(0);
			if old == rev && oq == q {
				return;
			}
			self.xor_subtree(k, Self::subtree_part(k, old, oq));
		}
		self.versions.insert(k, rev);
		if k.level >= 3 {
			self.qualities.insert(k, q);
		}
		self.xor_subtree(k, Self::subtree_part(k, rev, q));
	}
	pub fn children_index(&self, dim: usize, level: u8, x: i32, z: i32) -> Value {
		let root = TileKey { dim, level, x, z };
		if !root.valid() || level <= 1 {
			return json!({"children":[]});
		}
		let children: Vec<_> = root
			.children()
			.into_iter()
			.filter(|k| self.subtrees.contains_key(k))
			.map(|k| json!([k.level, k.x, k.z, self.revision_label(k)]))
			.collect();
		json!({"children":children})
	}
	pub fn index(&self, dim: usize, level: u8, x0: i32, z0: i32, x1: i32, z1: i32) -> Value {
		let lo = TileKey {
			dim,
			level,
			x: x0,
			z: z0,
		};
		let hi = TileKey {
			dim,
			level,
			x: x1,
			z: z1,
		};
		if !lo.valid()
			|| !hi.valid()
			|| x0 > x1
			|| z0 > z1
			|| i64::from(x1 - x0 + 1) * i64::from(z1 - z0 + 1) > 1024
		{
			return json!({"tiles":[],"pending":0,"limited":true});
		}
		let mut tiles = Vec::new();
		let mut absent = Vec::new();
		let mut coverage = Vec::new();
		for z in z0..=z1 {
			for x in x0..=x1 {
				let k = TileKey { dim, level, x, z };
				let rev = self.revision_label(k);
				if let Some(r) = rev.as_ref() {
					tiles.push(json!([x, z, r]));
				} else {
					absent.push([x, z]);
				}
				if let Some(token) = self.subtrees.get(&k) {
					coverage.push(json!([x, z, hex(*token), rev]));
				}
			}
		}
		json!({"tiles":tiles,"absent":absent,"coverage":coverage,"pending":0,"limited":false})
	}
	pub fn biome(&self, k: Key, x: usize, z: usize) -> Option<String> {
		if x >= 16 || z >= 16 {
			return None;
		}
		let t = k.tile();
		let info = self.bases.get(&t)?;
		if info.mask & (1 << k.slot()) == 0 {
			return None;
		}
		let g = decode_grid(&self.meta(t)).ok()?;
		g.get(k.slot())?
			.as_ref()?
			.get(z * 16 + x)
			.filter(|s| !s.is_empty() && s.as_str() != crate::border::OMITTED)
			.cloned()
	}
}
struct Pending {
	key: TileKey,
	map: Vec<u8>,
	light: RgbaImage,
	mask: u16,
	grid: Vec<Option<Vec<String>>>,
	dirty: bool,
}
impl Pending {
	fn load(p: &Published, key: TileKey) -> Result<Self, String> {
		if let Some(info) = p.bases.get(&key) {
			Ok(Self {
				key,
				map: unpack_recipes(&read_limited(&p.recipes(key, info.revision), MAX_META)?)?,
				light: load_webp(&p.base_image(key, info.revision, true), 64)?,
				mask: info.mask,
				grid: decode_grid(&p.meta(key))?,
				dirty: false,
			})
		} else {
			Ok(Self {
				key,
				map: vec![0; RECIPE_BYTES],
				light: RgbaImage::new(64, 64),
				mask: 0,
				grid: vec![None; 16],
				dirty: false,
			})
		}
	}
}
struct MapWork {
	key: TileKey,
	rev: u64,
	last: Option<TileKey>,
	map: RgbaImage,
}
pub struct Cache {
	config_path: PathBuf,
	quality: u8,
	config_error: Option<String>,
	map_work: BTreeMap<u8, MapWork>,
	published: Published,
	pending: Option<Pending>,
	dirty: BTreeSet<TileKey>,
	queue: VecDeque<TileKey>,
	regions: [BTreeMap<(i32, i32), usize>; 3],
	counts: [usize; 3],
	built: u64,
	errors: u64,
	last_error: Option<String>,
	base_commits: u64,
	parent_updates: BTreeMap<TileKey, ParentUpdate>,
	coalesced: u64,
}
impl Cache {
	pub fn open(root: &Path, world: &str, _nether_y: i32, atlas: Atlas) -> Result<Self, String> {
		if world.is_empty()
			|| world.len() > 100
			|| world == "."
			|| world == ".."
			|| world.contains('/')
			|| world.contains('\\')
			|| world.contains('\0')
		{
			return Err("Invalid world ID".into());
		}
		ensure_quality_config(root)?;
		let config_path = root.join("config.ini");
		let quality = read_quality(&config_path)?;
		let atlas_id = atlas.fingerprint();
		let root = root
			.join("maps-v4")
			.join(world)
			.join(format!("{atlas_id:016x}"));
		let mut c = Self {
			config_path,
			quality,
			config_error: None,
			map_work: BTreeMap::new(),
			published: Published {
				atlas,
				atlas_id,
				root,
				versions: BTreeMap::new(),
				qualities: BTreeMap::new(),
				subtrees: BTreeMap::new(),
				bases: BTreeMap::new(),
			},
			pending: None,
			dirty: BTreeSet::new(),
			queue: VecDeque::new(),
			regions: std::array::from_fn(|_| BTreeMap::new()),
			counts: [0; 3],
			built: 0,
			errors: 0,
			last_error: None,
			base_commits: 0,
			parent_updates: BTreeMap::new(),
			coalesced: 0,
		};
		for dim in 0..3 {
			for level in 1..=MAX_LEVEL {
				let sample = TileKey {
					dim,
					level,
					x: 0,
					z: 0,
				};
				let dir = c.published.work(sample);
				fs::create_dir_all(&dir).map_err(err)?;
				fs::create_dir_all(c.published.dir(sample)).map_err(err)?;
				for e in fs::read_dir(&dir).map_err(err)? {
					let e = e.map_err(err)?;
					if !e.file_type().map_err(err)?.is_file() {
						continue;
					}
					let name = e.file_name();
					let Some(name) = name.to_str() else {
						continue;
					};
					if level >= 2
						&& name
							.strip_suffix(".sample.webp")
							.and_then(parse_stem)
							.is_some()
					{
						fs::remove_file(e.path()).map_err(err)?;
						continue;
					}
					let Some((stem, ext)) = name.rsplit_once('.') else {
						continue;
					};
					let Some((x, z)) = parse_stem(stem) else {
						continue;
					};
					let k = TileKey { dim, level, x, z };
					if !k.valid() {
						continue;
					}
					match ext {
						"meta" if level == 1 => {
							let info = read_header(&e.path())?;
							if !c.published.recipes(k, info.revision).is_file()
								|| !c.published.base_image(k, info.revision, true).is_file()
							{
								return Err(format!(
									"Missing lossless base {}",
									e.path().display()
								));
							}
							c.published.bases.insert(k, info);
							let n = info.mask.count_ones() as usize;
							c.counts[dim] += n;
							*c.regions[dim]
								.entry((x.div_euclid(8), z.div_euclid(8)))
								.or_default() += n;
						}
						"stamp" => {
							let b = read_limited(&e.path(), 9)?;
							if (b.len() == 8 || b.len() == 9)
								&& b.get(8).is_none_or(|q| valid_quality(*q))
							{
								let rev = u64::from_be_bytes(b[..8].try_into().unwrap());
								let q = b.get(8).copied().unwrap_or(0);
								if c.published.has_files(k, rev) {
									c.published.versions.insert(k, rev);
									if level >= 3 {
										c.published.qualities.insert(k, q);
										if q != quality {
											c.dirty.insert(k);
										}
									}
								}
							}
						}
						"dirty" => {
							c.dirty.insert(k);
						}
						_ => {}
					}
				}
			}
		}
		// Recover interrupted publications bottom-up, without rebuilding valid tiles.
		let bases: Vec<_> = c.published.bases.keys().copied().collect();
		for k in bases {
			if c.published.versions.get(&k).copied()
				!= c.published.bases.get(&k).map(|v| v.revision)
			{
				c.dirty.insert(k);
			}
			let mut p = k;
			while let Some(parent) = p.parent() {
				if !c.published.versions.contains_key(&parent) {
					c.dirty.insert(parent);
				}
				p = parent;
			}
		}
		let parents: Vec<_> = c
			.published
			.versions
			.keys()
			.copied()
			.filter(|k| k.level > 1)
			.collect();
		for k in parents {
			let mut sig = Vec::with_capacity(36);
			for child in k.children() {
				if let Some(rev) = c.published.versions.get(&child) {
					sig.push(1);
					sig.extend_from_slice(&rev.to_be_bytes());
				} else {
					sig.push(0);
					sig.extend_from_slice(&0u64.to_be_bytes());
				}
			}
			if c.published.versions.get(&k) != Some(&xxh64(&sig, u64::from(k.level))) {
				c.dirty.insert(k);
			}
		}
		let interrupted: Vec<_> = c.dirty.iter().copied().collect();
		for k in interrupted {
			let mut p = k;
			while let Some(parent) = p.parent() {
				c.dirty.insert(parent);
				p = parent;
			}
		}
		let mut all: Vec<_> = c.dirty.iter().copied().collect();
		all.sort_by_key(|k| (k.level, k.dim, k.x, k.z));
		c.queue.extend(all);
		c.published.rebuild_subtrees();
		Ok(c)
	}
	pub fn published(&self) -> &Published {
		&self.published
	}
	pub fn has(&self, k: Key) -> bool {
		let bit = 1u16 << k.slot();
		self.pending
			.as_ref()
			.is_some_and(|p| p.key == k.tile() && p.mask & bit != 0)
			|| self
				.published
				.bases
				.get(&k.tile())
				.is_some_and(|v| v.mask & bit != 0)
	}
	// A clipped chunk is complete only for columns inside today's border.
	// Decode metadata only on missingrender, never on normal live scheduling.
	pub fn has_for_border(&self, k: Key, border: Option<crate::border::Border>) -> bool {
		if !self.has(k) {
			return false;
		}
		let complete = |names: &[String]| {
			names.iter().enumerate().all(|(i, n)| {
				n.as_str() != crate::border::OMITTED
					|| border.is_some_and(|b| !b.column(k, (i % 16) as i32, (i / 16) as i32))
			})
		};
		if let Some(p) = self.pending.as_ref().filter(|p| p.key == k.tile()) {
			return p.grid[k.slot()].as_deref().is_some_and(complete);
		}
		decode_grid(&self.published.meta(k.tile()))
			.ok()
			.and_then(|g| g.get(k.slot()).cloned().flatten())
			.is_some_and(|g| complete(&g))
	}
	pub fn count(&self, dim: usize) -> usize {
		self.counts[dim]
	}
	pub fn region_count(&self, dim: usize) -> usize {
		self.regions[dim].len()
	}
	pub fn center(&self, dim: usize) -> Option<(i32, i32)> {
		self.published
			.bases
			.keys()
			.find(|k| k.dim == dim)
			.map(|k| (k.x * 4 + 2, k.z * 4 + 2))
	}
	pub fn legacy_count(&self) -> usize {
		0
	}
	fn mark_dirty(&mut self, k: TileKey) -> Result<(), String> {
		if self.dirty.contains(&k) {
			return Ok(());
		}
		atomic(&self.published.dirty(k), b"1")?;
		self.dirty.insert(k);
		self.queue.push_back(k);
		Ok(())
	}
	fn mark_chain(&mut self, k: TileKey) -> Result<(), String> {
		let mut next = Some(k);
		while let Some(v) = next {
			self.mark_dirty(v)?;
			next = v.parent();
		}
		Ok(())
	}
	/// All input is RGBA, not PNG or a lossy WebP. Chunk images never become public files.
	pub fn save(
		&mut self,
		k: Key,
		map: &[u8],
		light: &RgbaImage,
		biomes: &[String],
	) -> Result<(), String> {
		if k.dim >= 3
			|| biomes.len() != 256
			|| map.len() != 256 * 11
			|| light.dimensions() != (16, 16)
		{
			return Err("Invalid chunk input".into());
		}
		let t = k.tile();
		if !t.valid() {
			return Err("Invalid tile coordinate".into());
		}
		if self.pending.as_ref().is_some_and(|p| p.key != t) {
			self.flush_pending()?;
			self.pending = None;
		}
		if self.pending.is_none() {
			self.pending = Some(Pending::load(&self.published, t)?);
		}
		let p = self.pending.as_mut().expect("pending base");
		let was_full = p.mask == u16::MAX;
		let slot = k.slot();
		let x = slot % 4 * 16;
		let z = slot / 4 * 16;
		for row in 0..16 {
			let dst = ((z + row) * 64 + x) * 11;
			p.map[dst..dst + 16 * 11].copy_from_slice(&map[row * 16 * 11..(row + 1) * 16 * 11]);
		}
		imageops::replace(&mut p.light, light, x as i64, z as i64);
		p.mask |= 1u16 << slot;
		p.grid[slot] = Some(biomes.to_vec());
		p.dirty = true;
		if p.mask == u16::MAX && !was_full {
			self.flush_pending()?;
			self.pending = None;
		}
		Ok(())
	}
	/// Commit complete or sparse base tiles. Old committed data survives an interrupted write.
	pub fn flush_pending(&mut self) -> Result<(), String> {
		let Some(mut p) = self.pending.take() else {
			return Ok(());
		};
		if !p.dirty {
			self.pending = Some(p);
			return Ok(());
		}
		let result = (|| -> Result<(), String> {
			let k = p.key;
			let a = pack_recipes(&p.map)?;
			let b = lossless(&p.light)?;
			let grid = encode_grid(&p.grid)?;
			let rev = xxh64(&grid, xxh64(&b, xxh64(&a, u64::from(p.mask))));
			let old = self.published.bases.get(&k).copied();
			if old.is_some_and(|v| v.revision == rev) {
				return Ok(());
			}
			// Durable dirty chain is written before the base commit, not by HTTP.
			self.mark_chain(k)?;
			atomic(&self.published.recipes(k, rev), &a)?;
			atomic(&self.published.base_image(k, rev, true), &b)?;
			let mut meta = b"MMB5".to_vec();
			meta.extend_from_slice(&p.mask.to_be_bytes());
			meta.extend_from_slice(&rev.to_be_bytes());
			meta.extend_from_slice(&grid);
			atomic(&self.published.meta(k), &meta)?;
			self.published.bases.insert(
				k,
				BaseInfo {
					mask: p.mask,
					revision: rev,
				},
			);
			let n = p.mask.count_ones() as usize - old.map_or(0, |v| v.mask.count_ones() as usize);
			self.counts[k.dim] += n;
			*self.regions[k.dim]
				.entry((k.x.div_euclid(8), k.z.div_euclid(8)))
				.or_default() += n;
			self.base_commits = self.base_commits.saturating_add(1);
			self.publish_base(k, rev)?;
			if let Some(old) = old {
				if old.revision != rev {
					let _ = fs::remove_file(self.published.recipes(k, old.revision));
					let _ = fs::remove_file(self.published.base_image(k, old.revision, true));
				}
			}
			self.finish_dirty(k)?;
			Ok(())
		})();
		if result.is_ok() {
			p.dirty = false;
		}
		self.pending = Some(p);
		result
	}
	fn publish_base(&mut self, k: TileKey, rev: u64) -> Result<(), String> {
		if !self.published.has_files(k, rev) {
			return Err("Missing committed Z1 data".into());
		}
		atomic(&self.published.stamp(k), &rev.to_be_bytes())?;
		self.published.record_version(k, rev, 0);
		self.built += 1;
		Ok(())
	}
	// One resumable exact reconstruction per level, at most seven 512² maps in RAM.
	// Only the durable Z1 recipes are read. No lossy public tile is a map input.
	fn render_map_step(&mut self, k: TileKey, rev: u64) -> Result<Option<RgbaImage>, String> {
		use std::ops::Bound::{Excluded, Included};
		let mut work = match self.map_work.remove(&k.level) {
			Some(w) if w.key != k => {
				self.map_work.insert(k.level, w);
				return Ok(None);
			}
			Some(w) if w.rev == rev => w,
			_ => MapWork {
				key: k,
				rev,
				last: None,
				map: RgbaImage::new(SIZE, SIZE),
			},
		};
		let factor = 1u32 << (k.level - 1);
		let x0 = k.x * factor as i32;
		let z0 = k.z * factor as i32;
		let hi = TileKey {
			dim: k.dim,
			level: 1,
			x: x0 + factor as i32 - 1,
			z: i32::MAX,
		};
		let lo = TileKey {
			dim: k.dim,
			level: 1,
			x: x0,
			z: i32::MIN,
		};
		let start = std::time::Instant::now();
		let side = SIZE / factor;
		for _ in 0..8 {
			let lower = work.last.map_or(Included(lo), Excluded);
			let next = self
				.published
				.versions
				.range((lower, Included(hi)))
				.find(|(t, _)| t.z >= z0 && t.z < z0 + factor as i32)
				.map(|(t, r)| (*t, *r));
			let Some((base, base_rev)) = next else {
				return Ok(Some(work.map));
			};
			let raw = unpack_recipes(&read_limited(
				&self.published.recipes(base, base_rev),
				MAX_META,
			)?)?;
			let tile = self.published.atlas.render_recipes_scaled(&raw, 64, factor);
			imageops::replace(
				&mut work.map,
				&tile,
				i64::from(base.x - x0) * i64::from(side),
				i64::from(base.z - z0) * i64::from(side),
			);
			work.last = Some(base);
			if start.elapsed() >= std::time::Duration::from_millis(4) {
				break;
			}
		}
		self.map_work.insert(k.level, work);
		Ok(None)
	}
	pub fn nether_height_marker(&self) -> Result<i32, String> {
		let p = self.published.root.join("nether-height.txt");
		if !p.exists() {
			return Ok(75);
		}
		let b = read_limited(&p, 32)?;
		std::str::from_utf8(&b)
			.map_err(err)?
			.trim()
			.parse::<i32>()
			.ok()
			.filter(|n| (16..=127).contains(n))
			.ok_or_else(|| "Invalid Nether height marker".into())
	}
	pub fn set_nether_height_marker(&self, y: i32) -> Result<(), String> {
		atomic(
			&self.published.root.join("nether-height.txt"),
			y.to_string().as_bytes(),
		)
	}
	pub fn quality_label(&self) -> String {
		quality_label(self.quality)
	}
	pub fn poll_quality(&mut self) {
		let result = read_quality(&self.config_path);
		match result {
			Ok(q) => {
				self.config_error = None;
				if q == self.quality {
					return;
				}
				self.quality = q;
				self.map_work.clear();
				// Quality-only work is recoverable from the per-tile stamps after restart.
				let mut keys: Vec<_> = self
					.published
					.versions
					.keys()
					.copied()
					.filter(|k| k.level >= 3 && self.published.qualities.get(k) != Some(&q))
					.collect();
				keys.sort_by_key(|k| (k.level, k.dim, k.x, k.z));
				for k in keys {
					if self.dirty.insert(k) {
						self.queue.push_back(k);
					}
				}
				tracing::info!(
					"MinedMap Z3-Z9 WebP quality changed to {}",
					quality_label(q)
				);
			}
			Err(e) => {
				if self.config_error.as_ref() != Some(&e) {
					tracing::warn!("MinedMap config ignored: {e}");
					self.config_error = Some(e);
				}
			}
		}
	}
	fn publish_parent(
		&mut self,
		k: TileKey,
		rev: u64,
		map: Option<&RgbaImage>,
		light: &RgbaImage,
	) -> Result<(), String> {
		let same_content = self.published.versions.get(&k) == Some(&rev)
			&& self.published.public_image(k, true).is_file();
		let size = (64u32 << (k.level - 1)).min(512);
		let b = if same_content {
			None
		} else {
			Some(lossless(&imageops::resize(
				light,
				size,
				size,
				FilterType::Nearest,
			))?)
		};
		let mut stamp = rev.to_be_bytes().to_vec();
		if k.level >= 3 {
			let a = encode_map(map.ok_or("Missing exact map")?, self.quality)?;
			// Invalidate the on-disk stamp before replacing the image. Recovery never
			// mistakes interrupted lossy output for a valid old lossless publication.
			stamp.push(255);
			atomic(&self.published.stamp(k), &stamp)?;
			atomic(&self.published.public_image(k, false), &a)?;
			stamp[8] = self.quality;
		}
		if let Some(b) = b.as_ref() {
			atomic(&self.published.public_image(k, true), b)?;
		}
		atomic(&self.published.stamp(k), &stamp)?;
		self.published.record_version(k, rev, self.quality);
		self.built += 1;
		Ok(())
	}
	fn build(&mut self, k: TileKey) -> Result<bool, String> {
		if k.level == 1 {
			let Some(info) = self.published.bases.get(&k).copied() else {
				return Ok(true);
			};
			if self.published.versions.get(&k) == Some(&info.revision)
				&& self.published.has_files(k, info.revision)
			{
				return Ok(true);
			}
			self.publish_base(k, info.revision)?;
			return Ok(true);
		}
		let children = k.children();
		if children.iter().any(|c| self.dirty.contains(c)) {
			return Ok(false);
		}
		let mut sig = Vec::with_capacity(36);
		let mut any = false;
		for c in children {
			if let Some(rev) = self.published.versions.get(&c) {
				sig.push(1);
				sig.extend_from_slice(&rev.to_be_bytes());
				any = true;
			} else {
				sig.push(0);
				sig.extend_from_slice(&0u64.to_be_bytes());
			}
		}
		if !any {
			return Ok(true);
		}
		let rev = xxh64(&sig, u64::from(k.level));
		if self.published.versions.get(&k) == Some(&rev)
			&& self.published.has_files(k, rev)
			&& (k.level < 3 || self.published.qualities.get(&k) == Some(&self.quality))
		{
			if self.map_work.get(&k.level).is_some_and(|w| w.key == k) {
				self.map_work.remove(&k.level);
			}
			return Ok(true);
		}
		let a = if k.level >= 3 {
			match self.render_map_step(k, rev)? {
				Some(a) => Some(a),
				None => return Ok(false),
			}
		} else {
			None
		};
		let mut b = RgbaImage::new(SIZE, SIZE);
		for (i, c) in children.into_iter().enumerate() {
			let Some(child_rev) = self.published.versions.get(&c).copied() else {
				continue;
			};
			let x = (i % 2 * 256) as i64;
			let z = (i / 2 * 256) as i64;
			imageops::replace(&mut b, &self.published.sample_light(c, child_rev)?, x, z);
		}
		self.publish_parent(k, rev, a.as_ref(), &b)?;
		self.parent_updates.insert(
			k,
			ParentUpdate {
				base_commits: self.base_commits,
				at: std::time::Instant::now(),
				mask: self.child_mask(k),
			},
		);
		Ok(true)
	}
	fn finish_dirty(&mut self, k: TileKey) -> Result<(), String> {
		match fs::remove_file(self.published.dirty(k)) {
			Ok(()) => {}
			Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
			Err(e) => return Err(err(e)),
		}
		self.dirty.remove(&k);
		Ok(())
	}
	fn child_mask(&self, k: TileKey) -> u8 {
		let mut mask = 0;
		for (i, c) in k.children().into_iter().enumerate() {
			if self.published.versions.contains_key(&c) {
				mask |= 1u8 << i;
			}
		}
		mask
	}
	fn should_defer(&self, k: TileKey) -> bool {
		if k.level <= 1 || !self.published.versions.contains_key(&k) {
			return false;
		}
		self.parent_updates.get(&k).is_some_and(|last| {
			defer_parent(
				*last,
				self.base_commits,
				last.at.elapsed(),
				k.level,
				self.child_mask(k),
			)
		})
	}
	/// One bounded unit of bottom-up work. Only the renderer can enqueue.
	#[cfg(test)]
	pub fn zoom_step(&mut self) {
		self.zoom_step_policy(false);
	}
	pub fn zoom_step_policy(&mut self, rendering: bool) {
		for _ in 0..self.queue.len().min(64) {
			let Some(k) = self.queue.pop_front() else {
				return;
			};
			if !self.dirty.contains(&k) {
				continue;
			}
			if rendering && self.should_defer(k) {
				self.coalesced = self.coalesced.saturating_add(1);
				self.queue.push_back(k);
				continue;
			}
			match self.build(k) {
				Ok(true) => {
					if let Err(e) = self.finish_dirty(k) {
						self.errors += 1;
						self.last_error = Some(e);
						self.queue.push_back(k);
					}
					return;
				}
				Ok(false) => {
					self.queue.push_back(k);
					if self.map_work.get(&k.level).is_some_and(|w| w.key == k) {
						return;
					}
				}
				Err(e) => {
					self.errors += 1;
					self.last_error = Some(e.clone());
					tracing::warn!("MinedMap WebP {}: {e}", k.stem());
					self.queue.push_back(k);
					return;
				}
			}
		}
	}
	pub fn zoom_diagnostics(&self) -> Value {
		let mut counts = [[0usize; 9]; 3];
		let mut pending = [[0usize; 9]; 3];
		for k in self.published.versions.keys() {
			counts[k.dim][usize::from(k.level - 1)] += 1;
		}
		for k in &self.dirty {
			pending[k.dim][usize::from(k.level - 1)] += 1;
		}
		let dimensions:Vec<_>=(0..3).map(|d|{let levels:Vec<_>=(1..=MAX_LEVEL).map(|l|json!({"level":l,"published":counts[d][usize::from(l-1)],"pending":pending[d][usize::from(l-1)]})).collect();json!({"id":DIMENSIONS[d],"levels":levels})}).collect();
		json!({"built":self.built,"errors":self.errors,"last_error":self.last_error,"queued":self.dirty.len(),"webp_quality":quality_label(self.quality),"config_error":self.config_error,"coalesced_checks":self.coalesced,"base_commits":self.base_commits,"dimensions":dimensions})
	}
	pub fn clear_dim(&mut self, dim: usize) -> Result<usize, String> {
		if dim >= 3 {
			return Err("Invalid dimension".into());
		}
		if self.pending.as_ref().is_some_and(|p| p.key.dim == dim) {
			self.pending = None;
		}
		let n = self
			.published
			.versions
			.keys()
			.filter(|k| k.dim == dim)
			.count();
		let dir = self.published.root.join(DIMENSIONS[dim]);
		if dir.exists() {
			fs::remove_dir_all(&dir).map_err(err)?;
		}
		self.published.versions.retain(|k, _| k.dim != dim);
		self.published.qualities.retain(|k, _| k.dim != dim);
		self.published.subtrees.retain(|k, _| k.dim != dim);
		self.map_work.retain(|_, w| w.key.dim != dim);
		self.published.bases.retain(|k, _| k.dim != dim);
		self.dirty.retain(|k| k.dim != dim);
		self.queue.retain(|k| k.dim != dim);
		self.parent_updates.retain(|k, _| k.dim != dim);
		self.regions[dim].clear();
		self.counts[dim] = 0;
		Ok(n)
	}
}
#[cfg(test)]
mod tests {
	use super::*;
	fn temp() -> PathBuf {
		std::env::temp_dir().join(format!(
			"mm0035-{}-{}",
			std::process::id(),
			std::time::SystemTime::now()
				.duration_since(std::time::UNIX_EPOCH)
				.unwrap()
				.as_nanos()
		))
	}
	#[test]
	fn coalescing_and_uniform_0036() {
		let last = ParentUpdate {
			base_commits: 10,
			at: std::time::Instant::now(),
			mask: 1,
		};
		assert!(defer_parent(last, 11, std::time::Duration::ZERO, 2, 3));
		assert!(!defer_parent(last, 11, std::time::Duration::ZERO, 2, 15));
		assert!(!defer_parent(last, 14, std::time::Duration::ZERO, 2, 3));
		assert!(!defer_parent(
			last,
			11,
			std::time::Duration::from_secs(2),
			2,
			3
		));
		let a = RgbaImage::from_pixel(512, 512, image::Rgba([10, 20, 30, 255]));
		assert_eq!(
			reduce(&a),
			RgbaImage::from_pixel(256, 256, image::Rgba([10, 20, 30, 255]))
		);
		let a = RgbaImage::from_pixel(512, 512, image::Rgba([0, 0, 0, 0]));
		assert_eq!(reduce(&a), RgbaImage::new(256, 256));
	}
	#[test]
	fn browser_cache_0050() {
		let root = temp();
		let key = Key {
			dim: 0,
			x: -1,
			z: -1,
		};
		let atlas = Atlas::empty_for_test();
		let mut c = Cache::open(&root, "test", 127, atlas.clone()).unwrap();
		let mut records = vec![0; 256 * 11];
		for p in records.chunks_exact_mut(11) {
			p[2..6].copy_from_slice(&[80, 120, 40, 255]);
			p[6..10].copy_from_slice(&1f32.to_le_bytes());
		}
		let light = RgbaImage::from_pixel(16, 16, image::Rgba([1, 2, 3, 255]));
		let grid = vec!["minecraft:plains".to_owned(); 256];
		c.save(key, &records, &light, &grid).unwrap();
		c.flush_pending().unwrap();
		for _ in 0..30 {
			c.zoom_step();
		}
		assert!(c.dirty.is_empty());
		let raw = unpack_recipes(&c.published().blocks(0, -1, -1).unwrap()).unwrap();
		assert_eq!(
			&raw[(48 * 64 + 48) * 11..(48 * 64 + 49) * 11],
			&records[..11]
		);
		assert!(c.published().image(0, 1, -1, -1, false).is_none());
		let mut expected = atlas.render_recipes(&raw, 64);
		for level in 2..=9 {
			let mut next = RgbaImage::new(512, 512);
			imageops::replace(&mut next, &reduce(&expected), 256, 256);
			expected = next;
			let k = TileKey {
				dim: 0,
				level,
				x: -1,
				z: -1,
			};
			assert!(
				!c.published
					.work(k)
					.join(format!("{}.sample.webp", k.stem()))
					.exists()
			);
			if level <= 2 {
				assert!(c.published().image(0, level, -1, -1, false).is_none());
			} else {
				let bytes = c.published().image(0, level, -1, -1, false).unwrap();
				assert_eq!(
					image::load_from_memory(&bytes).unwrap().to_rgba8(),
					expected
				);
			}
			let size = (64u32 << (level - 1)).min(512);
			let lit = c.published().image(0, level, -1, -1, true).unwrap();
			assert_eq!(
				image::load_from_memory(&lit)
					.unwrap()
					.to_rgba8()
					.dimensions(),
				(size, size)
			);
		}
		drop(c);
		let c = Cache::open(&root, "test", 127, atlas).unwrap();
		assert_eq!(c.count(0), 1);
		assert!(c.dirty.is_empty());
		assert_eq!(
			c.published().biome(key, 0, 0).as_deref(),
			Some("minecraft:plains")
		);
		let z3 = TileKey {
			dim: 0,
			level: 3,
			x: -1,
			z: -1,
		};
		fs::remove_file(c.published.public_image(z3, false)).unwrap();
		let k = TileKey {
			dim: 0,
			level: 2,
			x: -1,
			z: -1,
		};
		fs::remove_file(c.published.public_image(k, true)).unwrap();
		let legacy = c
			.published
			.work(k)
			.join(format!("{}.sample.webp", k.stem()));
		fs::write(&legacy, b"legacy").unwrap();
		drop(c);
		let mut c = Cache::open(&root, "test", 127, Atlas::empty_for_test()).unwrap();
		for _ in 0..30 {
			c.zoom_step();
		}
		assert!(c.dirty.is_empty());
		assert!(c.published.public_image(k, true).is_file());
		assert!(!legacy.exists());
		assert!(c.published().image(0, 3, -1, -1, false).is_some());
		assert_eq!(
			unpack_recipes(&c.published().blocks(0, -1, -1).unwrap()).unwrap(),
			raw
		);
		records[2] = 99;
		c.save(key, &records, &light, &grid).unwrap();
		c.flush_pending().unwrap();
		assert_eq!(c.count(0), 1);
		assert_eq!(c.dirty.len(), 8);
		drop(c);
		let mut c = Cache::open(&root, "test", 127, Atlas::empty_for_test()).unwrap();
		for _ in 0..30 {
			c.zoom_step();
		}
		assert!(c.dirty.is_empty());
		assert_eq!(c.clear_dim(0).unwrap(), 9);
		fs::remove_dir_all(root).unwrap();
	}
	#[test]
	fn settings_0054() {
		let root = temp();
		atomic(&root.join("config.json"), b"{\"webp_quality\":\"q99\"}").unwrap();
		let v = Settings::load(&root).unwrap();
		assert_eq!(v.quality, 99);
		assert_eq!(v.nether_height, 75);
		assert_eq!(v.show_dimensions, [true; 3]);
		assert!(root.join("config.ini").exists());
		let v = Settings::parse(
			"[render]\nnether_height=65\n[dimensions]\nshow_nether=false\n[overlay]\ntext_color=#FF00AA\n",
		)
		.unwrap();
		assert_eq!(v.nether_height, 65);
		assert!(!v.show_dimensions[1]);
		assert_eq!(v.text_color, "#FF00AA");
		assert!(Settings::parse("[interface]\npanel_opacity=49").is_err());
		assert!(Settings::parse("[overlay]\ntext_color=red").is_err());
		assert!(Settings::parse("[render]\nwebp_quality=q69").is_err());
		fs::remove_dir_all(root).unwrap();
	}
	#[test]
	fn quality_0051() {
		let root = temp();
		let key = Key { dim: 0, x: 0, z: 0 };
		let atlas = Atlas::empty_for_test();
		let mut c = Cache::open(&root, "quality", 127, atlas.clone()).unwrap();
		assert_eq!(c.quality_label(), "lossless");
		assert_eq!(read_quality(&root.join("config.ini")).unwrap(), 0);
		let mut raw = vec![0; 256 * 11];
		for (i, p) in raw.chunks_exact_mut(11).enumerate() {
			p[2..6].copy_from_slice(&[i as u8, 120, 40, 255]);
			p[6..10].copy_from_slice(&1f32.to_le_bytes());
		}
		let light = RgbaImage::new(16, 16);
		let grid = vec!["minecraft:plains".to_owned(); 256];
		c.save(key, &raw, &light, &grid).unwrap();
		c.flush_pending().unwrap();
		for _ in 0..100 {
			c.zoom_step();
		}
		assert!(c.dirty.is_empty());
		let blocks = c.published.blocks(0, 0, 0).unwrap();
		let exact: Vec<_> = (3..=9)
			.map(|l| c.published.image(0, l, 0, 0, false).unwrap())
			.collect();
		for q in ["q95", "q70", "q100", "lossless"] {
			atomic(
				&root.join("config.ini"),
				format!("[render]\nwebp_quality = {q}\n").as_bytes(),
			)
			.unwrap();
			c.poll_quality();
			assert_eq!(c.quality_label(), q);
			assert_eq!(c.dirty.len(), 7);
			for _ in 0..100 {
				c.zoom_step();
			}
			assert!(c.dirty.is_empty());
			assert_eq!(c.published.blocks(0, 0, 0).unwrap(), blocks);
			for l in 3..=9 {
				let k = TileKey {
					dim: 0,
					level: l,
					x: 0,
					z: 0,
				};
				assert_eq!(c.published.qualities[&k], c.quality);
				assert!(!c.published.work(k).join("0_0.sample.webp").exists());
				if q == "lossless" {
					assert_eq!(
						c.published.image(0, l, 0, 0, false).unwrap(),
						exact[(l - 3) as usize]
					);
				}
			}
			drop(c);
			c = Cache::open(&root, "quality", 127, atlas.clone()).unwrap();
			assert!(c.dirty.is_empty());
		}
		atomic(&root.join("config.ini"), b"[render]\nwebp_quality = q69\n").unwrap();
		c.poll_quality();
		assert_eq!(c.quality_label(), "lossless");
		assert!(c.dirty.is_empty());
		assert!(c.config_error.is_some());
		atomic(&root.join("config.ini"), b"[render]\nwebp_quality = q99\n").unwrap();
		c.poll_quality();
		drop(c);
		let mut c = Cache::open(&root, "quality", 127, atlas).unwrap();
		assert_eq!(c.dirty.len(), 7);
		for _ in 0..100 {
			c.zoom_step();
		}
		assert!(c.dirty.is_empty());
		fs::remove_dir_all(root).unwrap();
	}
	#[test]
	fn sparse_fallback_0053() {
		let root = temp();
		let mut c = Cache::open(&root, "test", 75, Atlas::empty_for_test()).unwrap();
		let a = TileKey {
			dim: 0,
			level: 6,
			x: -2,
			z: -2,
		};
		let b = TileKey {
			dim: 0,
			level: 5,
			x: -4,
			z: -4,
		};
		let d = TileKey {
			dim: 0,
			level: 5,
			x: -1,
			z: -1,
		};
		c.published.versions.insert(a, 1);
		c.published.versions.insert(b, 2);
		c.published.versions.insert(d, 3);
		let v = c.published.fallback(0, 7, -1, -1);
		let tiles = v["tiles"].as_array().unwrap();
		assert_eq!(tiles.len(), 2);
		assert_eq!(tiles[0][0], 6);
		assert_eq!(tiles[1][0], 5);
		assert_eq!(tiles[1][1], -1);
		assert_eq!(v["limited"], false);
		assert_eq!(
			c.published.fallback(1, 7, -1, -1)["tiles"]
				.as_array()
				.unwrap()
				.len(),
			0
		);
		fs::remove_dir_all(root).unwrap();
	}
	#[test]
	fn recursive_coverage_0055() {
		let root = temp();
		let mut c = Cache::open(&root, "test", 75, Atlas::empty_for_test()).unwrap();
		let k = TileKey {
			dim: 0,
			level: 1,
			x: -129,
			z: 65,
		};
		let parent = TileKey {
			dim: 0,
			level: 6,
			x: -5,
			z: 2,
		};
		let mut top = k;
		while let Some(p) = top.parent() {
			top = p;
		}
		c.published.record_version(k, 11, 0);
		assert!(c.published.subtrees.contains_key(&top));
		let old = c.published.subtrees[&top];
		let idx = c.published.index(0, 9, top.x, top.z, top.x, top.z);
		assert_eq!(idx["tiles"].as_array().unwrap().len(), 0);
		assert_eq!(idx["coverage"].as_array().unwrap().len(), 1);
		assert!(idx["coverage"][0][3].is_null());
		let mut t = top;
		for l in (1..9).rev() {
			let v = c.published.children_index(t.dim, t.level, t.x, t.z);
			let a = v["children"].as_array().unwrap();
			assert_eq!(a.len(), 1);
			assert_eq!(a[0][0], l);
			t = TileKey {
				dim: 0,
				level: l as u8,
				x: a[0][1].as_i64().unwrap() as i32,
				z: a[0][2].as_i64().unwrap() as i32,
			};
		}
		assert_eq!(t, k);
		c.published.record_version(parent, 22, 99);
		assert_ne!(c.published.subtrees[&top], old);
		let prev = c.published.subtrees[&top];
		c.published.record_version(parent, 22, 95);
		assert_ne!(c.published.subtrees[&top], prev);
		let prev = c.published.subtrees[&top];
		c.published.record_version(k, 12, 0);
		assert_ne!(c.published.subtrees[&top], prev);
		let expected = c.published.subtrees.clone();
		c.published.rebuild_subtrees();
		assert_eq!(c.published.subtrees, expected);
		assert_eq!(
			c.published.children_index(1, 9, top.x, top.z)["children"]
				.as_array()
				.unwrap()
				.len(),
			0
		);
		c.clear_dim(0).unwrap();
		assert!(c.published.subtrees.is_empty());
		fs::remove_dir_all(root).unwrap();
	}
	#[test]
	fn negative_and_levels() {
		let k = Key {
			dim: 0,
			x: -1,
			z: -5,
		};
		assert_eq!((k.tile().x, k.tile().z, k.slot()), (-1, -2, 15));
		let mut t = k.tile();
		for level in 1..=9 {
			assert_eq!(t.level, level);
			assert!(t.valid());
			if level < 9 {
				t = t.parent().unwrap();
			}
		}
		assert!(t.parent().is_none());
	}
}

#[cfg(test)]
#[test]
fn http_settings_0060() {
	let v = Settings::parse("").unwrap();
	assert_eq!(
		(v.max_clients, v.accept_per_cycle, v.parallel_loads),
		(128, 32, 32)
	);
	let v = Settings::parse(
		"[http]\nmax_clients=64\naccept_per_cycle=16\n[interface]\nparallel_loads=12",
	)
	.unwrap();
	assert_eq!(
		(v.max_clients, v.accept_per_cycle, v.parallel_loads),
		(64, 16, 12)
	);
	assert_eq!(v.interface_json()["parallel_loads"], 12);
	assert!(Settings::parse("[http]\nmax_clients=0").is_err());
	assert!(Settings::parse("[interface]\nparallel_loads=129").is_err());
}
