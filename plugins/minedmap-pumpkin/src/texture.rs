//! Embedded libre 8x8 atlas with optional local override.
use image::{Rgba, RgbaImage};
use minedmap::{
	render::ProcessedChunk,
	resource::{BlockFlag, needs_biome},
	types::{BlockX, BlockZ, LayerBlockCoords},
};
use std::{collections::HashMap, fs, io::Read, path::Path};
const SIZE: u32 = 8;
const PIXELS: usize = (SIZE * SIZE) as usize;
const RGBA_BYTES: usize = PIXELS * 4;
#[cfg(target_arch = "wasm32")]
const EMBEDDED: &[u8] = include_bytes!("../generated/textures.json");
#[cfg(not(target_arch = "wasm32"))]
const EMBEDDED: &[u8] = b"{}";
#[derive(Clone)]
struct PreparedTile {
	rgba: Vec<u8>,
	alpha: [f32; PIXELS],
	tint: [f32; PIXELS],
}
impl PreparedTile {
	fn new(rgba: Vec<u8>) -> Self {
		let mean = (rgba
			.chunks_exact(4)
			.map(|p| (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0)
			.sum::<f32>()
			/ PIXELS as f32)
			.max(1.0);
		let alpha = std::array::from_fn(|i| rgba[i * 4 + 3] as f32 / 255.0);
		let tint = std::array::from_fn(|i| {
			let p = &rgba[i * 4..i * 4 + 4];
			let lum = (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0;
			(lum / mean).clamp(0.45, 1.65)
		});
		Self { rgba, alpha, tint }
	}
}
#[derive(Clone)]
pub struct Atlas {
	tiles: HashMap<String, PreparedTile>,
	ordered: Vec<PreparedTile>,
	ids: HashMap<String, u16>,
	source: &'static str,
}
impl Atlas {
	pub fn load(path: &Path) -> Result<Self, String> {
		let mode = std::env::var("MINEDMAP_TEXTURE_MODE").unwrap_or_else(|_| "embedded".into());
		let (bytes, source) = match mode.as_str() {
			"classic" => (b"{}".to_vec(), "classic"),
			"embedded" => (EMBEDDED.to_vec(), "embedded"),
			"auto" | "custom" => match fs::File::open(path) {
				Ok(f) => {
					let mut b = Vec::new();
					f.take(16 * 1024 * 1024 + 1)
						.read_to_end(&mut b)
						.map_err(|e| e.to_string())?;
					(b, "custom")
				}
				Err(e) if e.kind() == std::io::ErrorKind::NotFound && mode == "auto" => {
					(EMBEDDED.to_vec(), "embedded")
				}
				Err(e) => return Err(e.to_string()),
			},
			_ => {
				return Err(
					"Invalid MINEDMAP_TEXTURE_MODE (auto, embedded, custom, classic)".into(),
				);
			}
		};
		if bytes.len() > 16 * 1024 * 1024 {
			return Err("Texture atlas exceeds 16 MiB".into());
		}
		let tiles: HashMap<String, Vec<u8>> =
			serde_json::from_slice(&bytes).map_err(|e| format!("Invalid texture atlas: {e}"))?;
		if tiles.len() > 10000
			|| tiles
				.iter()
				.any(|(k, v)| k.len() > 200 || v.len() != RGBA_BYTES)
		{
			return Err("Invalid 8x8 texture atlas entries; regenerate textures.json from the original JAR/resource pack with tools/generate_texture_atlas.py (0041), or use embedded mode".into());
		}
		let tiles: HashMap<String, PreparedTile> = tiles
			.into_iter()
			.map(|(k, v)| (k, PreparedTile::new(v)))
			.collect();
		let source = if tiles.is_empty() { "classic" } else { source };
		tracing::info!(
			"MinedMap: {} block textures loaded (8x8), source {}",
			tiles.len(),
			source
		);
		{
			let mut keys: Vec<_> = tiles.keys().cloned().collect();
			keys.sort();
			let ordered = keys.iter().map(|k| tiles[k].clone()).collect();
			let ids = keys
				.into_iter()
				.enumerate()
				.map(|(i, k)| (k, (i + 1) as u16))
				.collect();
			Ok(Self {
				tiles,
				ordered,
				ids,
				source,
			})
		}
	}
	pub fn source(&self) -> &str {
		self.source
	}
	pub fn len(&self) -> usize {
		self.tiles.len()
	}
	pub fn scale(&self) -> u32 {
		if self.tiles.is_empty() { 1 } else { SIZE }
	}
	// Record: texture ID LE u16, base RGBA, exact relief f32 LE, biome tint flag.
	pub fn recipes(&self, base: RgbaImage, chunk: &ProcessedChunk, names: &[String]) -> Vec<u8> {
		let mut out = vec![0; 16 * 16 * 11];
		for z in 0..16u32 {
			for x in 0..16u32 {
				let p = base.get_pixel(x, z).0;
				if p[3] == 0 {
					continue;
				}
				let coord = |x, z| LayerBlockCoords {
					x: BlockX::new(x),
					z: BlockZ::new(z),
				};
				let c = coord(x, z);
				let color = chunk.blocks[c];
				let h = chunk.depths[c].map(|v| v.0);
				let n = chunk.depths[coord(x, z.saturating_sub(1))].map(|v| v.0);
				let w = chunk.depths[coord(x.saturating_sub(1), z)].map(|v| v.0);
				let shade: f32 = if self.tiles.is_empty() {
					1.0
				} else {
					match (h, n, w) {
						(Some(h), Some(n), Some(w)) => {
							(1.0 + ((h - n) as f32 + (h - w) as f32) * 0.035).clamp(0.75, 1.22)
						}
						_ => 1.0,
					}
				};
				let id = names
					.get((z * 16 + x) as usize)
					.and_then(|n| self.ids.get(n.strip_prefix("minecraft:").unwrap_or(n)))
					.copied()
					.unwrap_or(0);
				let i = (z * 16 + x) as usize * 11;
				out[i..i + 2].copy_from_slice(&id.to_le_bytes());
				out[i + 2..i + 6].copy_from_slice(&p);
				out[i + 6..i + 10].copy_from_slice(&shade.to_le_bytes());
				out[i + 10] =
					u8::from(color.is_some_and(|c| needs_biome(c) || c.is(BlockFlag::Water)));
			}
		}
		out
	}
	pub fn binary_atlas(&self) -> Vec<u8> {
		self.ordered
			.iter()
			.flat_map(|t| t.rgba.iter().copied())
			.collect()
	}
	pub fn fingerprint(&self) -> u64 {
		let mut keys: Vec<_> = self.ids.iter().collect();
		keys.sort_by_key(|(_, id)| **id);
		let mut h = xxhash_rust::xxh64::xxh64(&self.binary_atlas(), 0);
		for (key, _) in keys {
			h = xxhash_rust::xxh64::xxh64(key.as_bytes(), h);
		}
		h
	}
	#[cfg(test)]
	pub fn render_recipes(&self, raw: &[u8], blocks: u32) -> RgbaImage {
		let mut out = RgbaImage::new(blocks * 8, blocks * 8);
		for (i, p) in raw.chunks_exact(11).enumerate() {
			if p[5] == 0 {
				continue;
			}
			let id = u16::from_le_bytes([p[0], p[1]]) as usize;
			let tile = id.checked_sub(1).and_then(|i| self.ordered.get(i));
			let shade = f32::from_le_bytes(p[6..10].try_into().unwrap());
			for ty in 0..8u32 {
				for tx in 0..8u32 {
					let j = (ty * 8 + tx) as usize;
					let mut rgb = [0, 0, 0, p[5]];
					for ch in 0..3 {
						let base = p[2 + ch] as f32;
						let v = if let Some(t) = tile {
							let a = t.alpha[j];
							let tex = if p[10] != 0 {
								base * t.tint[j]
							} else {
								t.rgba[j * 4 + ch] as f32
							};
							base * (1.0 - a) + tex * a
						} else {
							base
						};
						rgb[ch] = (v * shade).clamp(0.0, 255.0) as u8;
					}
					out.put_pixel(
						(i as u32 % blocks) * 8 + tx,
						(i as u32 / blocks) * 8 + ty,
						Rgba(rgb),
					);
				}
			}
		}
		out
	}
	pub fn render_recipes_scaled(&self, raw: &[u8], blocks: u32, step: u32) -> RgbaImage {
		assert!(step.is_power_of_two() && blocks * 8 % step == 0);
		assert_eq!(raw.len(), (blocks * blocks * 11) as usize);
		let size = blocks * 8 / step;
		let mut out = RgbaImage::new(size, size);
		for y in 0..size {
			for x in 0..size {
				let sx = x * step + step - 1;
				let sy = y * step + step - 1;
				let i = ((sy / 8 * blocks + sx / 8) * 11) as usize;
				let p = &raw[i..i + 11];
				if p[5] == 0 {
					continue;
				}
				let id = u16::from_le_bytes([p[0], p[1]]) as usize;
				let tile = id.checked_sub(1).and_then(|i| self.ordered.get(i));
				let shade = f32::from_le_bytes(p[6..10].try_into().unwrap());
				let j = ((sy % 8) * 8 + sx % 8) as usize;
				let mut rgb = [0, 0, 0, p[5]];
				for ch in 0..3 {
					let base = p[2 + ch] as f32;
					let v = if let Some(t) = tile {
						let a = t.alpha[j];
						let tex = if p[10] != 0 {
							base * t.tint[j]
						} else {
							t.rgba[j * 4 + ch] as f32
						};
						base * (1.0 - a) + tex * a
					} else {
						base
					};
					rgb[ch] = (v * shade).clamp(0.0, 255.0) as u8;
				}
				out.put_pixel(x, y, Rgba(rgb));
			}
		}
		out
	}
	#[cfg(test)]
	pub fn empty_for_test() -> Self {
		Self {
			tiles: HashMap::new(),
			ordered: Vec::new(),
			ids: HashMap::new(),
			source: "classic",
		}
	}
}

#[cfg(test)]
mod cpu_0032_tests {
	use super::*;
	#[test]
	fn direct_scale_matches_iterative_nearest_0051() {
		let rgba: Vec<u8> = (0..64)
			.flat_map(|i| [i as u8 * 3, 255 - i as u8, 77, (i as u8).wrapping_mul(13)])
			.collect();
		let tile = PreparedTile::new(rgba);
		let mut atlas = Atlas::empty_for_test();
		atlas.ordered.push(tile);
		let mut raw = vec![0; 8 * 8 * 11];
		for (i, p) in raw.chunks_exact_mut(11).enumerate() {
			p[0] = 1;
			p[2..6].copy_from_slice(&[80, i as u8, 120, 255]);
			p[6..10].copy_from_slice(&0.9f32.to_le_bytes());
			p[10] = (i % 2) as u8;
		}
		let mut expected = atlas.render_recipes(&raw, 8);
		for step in [2, 4, 8, 16, 32, 64] {
			let size = 64 / step;
			expected = image::imageops::resize(
				&expected,
				size,
				size,
				image::imageops::FilterType::Nearest,
			);
			assert_eq!(
				atlas.render_recipes_scaled(&raw, 8, step),
				expected,
				"step {step}"
			);
		}
	}
	#[test]
	fn native_8x8_pixels_0041() {
		assert_eq!(SIZE, 8);
		assert_eq!(RGBA_BYTES, 256);
		let rgba: Vec<u8> = (0..PIXELS)
			.flat_map(|i| [i as u8, (255 - i) as u8, 77, 255])
			.collect();
		let tile = PreparedTile::new(rgba);
		assert_eq!(tile.alpha[63], 1.0);
		assert_eq!(&tile.rgba[63 * 4..64 * 4], &[63, 192, 77, 255]);
		assert_eq!(16 * SIZE, 128);
	}
	#[test]
	fn prepared_texture_matches_original_math() {
		let bytes: Vec<u8> = (0..RGBA_BYTES).map(|i| (i * 37 % 256) as u8).collect();
		let tile = PreparedTile::new(bytes.clone());
		let mean = (bytes
			.chunks_exact(4)
			.map(|p| (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0)
			.sum::<f32>()
			/ PIXELS as f32)
			.max(1.0);
		for i in 0..PIXELS {
			let p = &bytes[i * 4..i * 4 + 4];
			let lum = (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0;
			assert_eq!(tile.alpha[i], p[3] as f32 / 255.0);
			assert_eq!(tile.tint[i], (lum / mean).clamp(0.45, 1.65));
		}
	}
}
