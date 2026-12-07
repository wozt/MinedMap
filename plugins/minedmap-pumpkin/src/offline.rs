//! Offline fullrender through the read-only Pumpkin saved-world extension.
//! No chunk tickets, world writes, generation, or sandbox escapes.
use crate::cache::{Cache, DIMENSIONS, Key};
use crate::texture::Atlas;
use image::{DynamicImage, RgbaImage};
use minedmap::{
	render::{ProcessedChunk, ProcessedRegion, render_chunk_lightmap, render_map_chunk},
	resource::{Biome, BiomeTypes, BlockFlag, BlockTypes},
	types::*,
	world::{
		self, de,
		layer::{BlockHeight, LayerData},
	},
};
use pumpkin_plugin_api::saved_world;
use std::{collections::VecDeque, num::NonZeroU16};
const MAX_INPUTS: usize = 65536;
#[derive(Clone, Copy)]
pub struct Radius {
	pub dim: usize,
	pub x: i32,
	pub z: i32,
	pub blocks: i32,
}
impl Radius {
	fn contains(self, k: Key) -> bool {
		if k.dim != self.dim {
			return false;
		}
		let nearest = |c: i32, p: i32| {
			let a = i64::from(c) * 16;
			let b = a + 15;
			let p = i64::from(p);
			p - p.clamp(a, b)
		};
		let dx = nearest(k.x, self.x);
		let dz = nearest(k.z, self.z);
		dx * dx + dz * dz <= i64::from(self.blocks).pow(2)
	}
	fn intersects_region(self, x: i32, z: i32) -> bool {
		let nearest = |c: i32, p: i32| {
			let a = i64::from(c) * 512;
			let b = a + 511;
			let p = i64::from(p);
			p - p.clamp(a, b)
		};
		let dx = nearest(x, self.x);
		let dz = nearest(z, self.z);
		dx * dx + dz * dz <= i64::from(self.blocks).pow(2)
	}
}
fn dimension(dim: usize) -> String {
	format!("minecraft:{}", DIMENSIONS[dim])
}
fn api_error(e: saved_world::ReadError) -> String {
	format!("Saved-world API: {e:?}")
}
pub fn inventory(world: &str) -> Result<[usize; 3], String> {
	let mut counts = [0; 3];
	for (i, count) in counts.iter_mut().enumerate() {
		match saved_world::list_regions(world, &dimension(i)) {
			Ok(v) => *count = v.len(),
			Err(saved_world::ReadError::WorldNotFound) => {}
			Err(e) => return Err(api_error(e)),
		}
	}
	Ok(counts)
}
struct Input {
	dim: usize,
	x: i32,
	z: i32,
	attempt: u8,
}
impl Input {
	fn label(&self) -> String {
		format!("{} region ({},{})", DIMENSIONS[self.dim], self.x, self.z)
	}
}
struct Current {
	input: Input,
	indices: VecDeque<usize>,
	chunk_attempt: u8,
}
struct RenderScratch {
	names: Vec<String>,
	surface_names: Vec<String>,
}
impl Default for RenderScratch {
	fn default() -> Self {
		Self {
			names: vec![String::new(); 256],
			surface_names: vec![String::new(); 256],
		}
	}
}
impl RenderScratch {
	fn reset(&mut self) {
		for s in self.names.iter_mut().chain(self.surface_names.iter_mut()) {
			s.clear();
		}
	}
}
pub struct Job {
	files: VecDeque<Input>,
	current: Option<Current>,
	world: String,
	radius: Option<Radius>,
	pub scanned: u64,
	pub rendered: u64,
	pub errors: u64,
	pub regions_done: u64,
	pub regions_total: usize,
	pub last_error: Option<String>,
	pub retries: u64,
	skip_cached: bool,
	skipped: u64,
	selected_dim: Option<usize>,
	centers: [Option<(i32, i32)>; 3],
	source_chunks: u64,
	failed: Vec<String>,
	scratch: RenderScratch,
}
fn fail(e: impl std::fmt::Display) -> String {
	e.to_string()
}
impl Job {
	pub fn new(world: &str, dim: Option<usize>, radius: Option<Radius>) -> Result<Self, String> {
		let mut files = Vec::new();
		for i in 0..DIMENSIONS.len() {
			if dim.is_some_and(|v| v != i) || radius.is_some_and(|r| r.dim != i) {
				continue;
			}
			let regions = match saved_world::list_regions(world, &dimension(i)) {
				Ok(v) => v,
				Err(saved_world::ReadError::WorldNotFound) if dim.is_none() => continue,
				Err(e) => return Err(api_error(e)),
			};
			for r in regions {
				let (x, z) = (r.x, r.z);
				if x.unsigned_abs() > 58594 || z.unsigned_abs() > 58594 {
					return Err("Invalid source region coordinates".into());
				}
				if radius.is_some_and(|r| !r.intersects_region(x, z)) {
					continue;
				}
				if files.len() >= MAX_INPUTS {
					return Err("Too many saved regions".into());
				}
				files.push(Input {
					dim: i,
					x,
					z,
					attempt: 0,
				});
			}
		}
		if files.is_empty() {
			return Err("No saved terrain regions match this render".into());
		}
		files.sort_by_key(|v| (v.dim, v.x, v.z));
		files.dedup_by_key(|v| (v.dim, v.x, v.z));
		let total = files.len();
		Ok(Self {
			files: files.into(),
			current: None,
			world: world.to_owned(),
			radius,
			scanned: 0,
			rendered: 0,
			errors: 0,
			regions_done: 0,
			regions_total: total,
			last_error: None,
			retries: 0,
			skip_cached: false,
			skipped: 0,
			selected_dim: dim,
			centers: [None; 3],
			source_chunks: 0,
			failed: Vec::new(),
			scratch: RenderScratch::default(),
		})
	}
	pub fn skip_existing(&mut self) {
		self.skip_cached = true;
	}
	pub fn prioritize(&mut self, centers: [Option<(i32, i32)>; 3]) {
		self.centers = centers;
		self.files.make_contiguous().sort_by_key(|v| {
			let (x, z) = centers[v.dim].unwrap_or((0, 0));
			let dx = i64::from(v.x) - i64::from(x.div_euclid(32));
			let dz = i64::from(v.z) - i64::from(z.div_euclid(32));
			(
				v.dim,
				dx.abs().max(dz.abs()),
				[
					(v.x.div_euclid(32), v.z.div_euclid(32)),
					(v.x.div_euclid(16), v.z.div_euclid(16)),
					(v.x.div_euclid(8), v.z.div_euclid(8)),
					(v.x.div_euclid(4), v.z.div_euclid(4)),
					(v.x.div_euclid(2), v.z.div_euclid(2)),
				],
				v.x,
				v.z,
			)
		});
	}
	pub fn checkpoint(&self, world: &str, paused: bool) -> serde_json::Value {
		let pending: Vec<_> = self
			.current
			.iter()
			.map(|c| &c.input)
			.chain(self.files.iter())
			.map(|i| [i.dim as i64, i.x as i64, i.z as i64])
			.collect();
		serde_json::json!({"version":2,"world":world,"centers":self.centers,"source_chunks":self.source_chunks,"current_slots":self.current.as_ref().map(|c|&c.indices),"current_attempt":self.current.as_ref().map(|c|c.chunk_attempt),"dimension":self.selected_dim,"radius":self.radius.map(|r|[r.dim as i64,r.x as i64,r.z as i64,r.blocks as i64]),"pending":pending,"regions_total":self.regions_total,"regions_done":self.regions_done,"rendered":self.rendered,"scanned":self.scanned,"skipped":self.skipped,"errors":self.errors,"retries":self.retries,"last_error":self.last_error,"failed":self.failed,"skip_cached":self.skip_cached,"paused":paused})
	}
	pub fn restore(world: &str, v: &serde_json::Value) -> Result<Self, String> {
		if v["version"].as_u64() != Some(2) || v["world"].as_str() != Some(world) {
			return Err("Checkpoint version/world mismatch".into());
		}
		let dim = v["dimension"].as_u64().map(|d| d as usize);
		if dim.is_some_and(|d| d >= 3) {
			return Err("Invalid checkpoint dimension".into());
		}
		let radius = if v["radius"].is_null() {
			None
		} else {
			let a = v["radius"].as_array().ok_or("Invalid checkpoint radius")?;
			if a.len() != 4 {
				return Err("Invalid checkpoint radius".into());
			}
			let get = |i: usize| {
				a[i].as_i64()
					.and_then(|n| i32::try_from(n).ok())
					.ok_or("Invalid checkpoint radius")
			};
			let d = get(0)?;
			let blocks = get(3)?;
			if !(0..3).contains(&d) || !(1..=10000).contains(&blocks) {
				return Err("Invalid checkpoint radius".into());
			}
			Some(Radius {
				dim: d as usize,
				x: get(1)?,
				z: get(2)?,
				blocks,
			})
		};
		let mut job = Self::new(world, dim, radius)?;
		let pending = v["pending"]
			.as_array()
			.ok_or("Invalid checkpoint pending list")?;
		if pending.len() > MAX_INPUTS {
			return Err("Checkpoint too large".into());
		}
		let mut available: std::collections::BTreeMap<_, _> = job
			.files
			.drain(..)
			.map(|i| ((i.dim as i64, i.x as i64, i.z as i64), i))
			.collect();
		for row in pending {
			let a = row.as_array().ok_or("Invalid checkpoint region")?;
			if a.len() != 3 {
				return Err("Invalid checkpoint region".into());
			}
			let k = (
				a[0].as_i64().ok_or("Invalid region")?,
				a[1].as_i64().ok_or("Invalid region")?,
				a[2].as_i64().ok_or("Invalid region")?,
			);
			job.files.push_back(
				available
					.remove(&k)
					.ok_or("Checkpoint source region missing; verify world and saved-world API")?,
			);
		}
		job.regions_total = v["regions_total"]
			.as_u64()
			.ok_or("Missing checkpoint total")? as usize;
		job.regions_done = v["regions_done"].as_u64().unwrap_or(0);
		if job.regions_total > MAX_INPUTS
			|| job.regions_done + job.files.len() as u64 != job.regions_total as u64
		{
			return Err("Inconsistent checkpoint region count".into());
		}
		job.rendered = v["rendered"].as_u64().unwrap_or(0);
		job.scanned = v["scanned"].as_u64().unwrap_or(0);
		job.skipped = v["skipped"].as_u64().unwrap_or(0);
		job.errors = v["errors"].as_u64().unwrap_or(0);
		job.retries = v["retries"].as_u64().unwrap_or(0);
		job.last_error = v["last_error"].as_str().map(str::to_owned);
		job.failed = v["failed"]
			.as_array()
			.map(|a| {
				a.iter()
					.filter_map(|x| x.as_str().map(str::to_owned))
					.collect()
			})
			.unwrap_or_default();
		job.skip_cached = v["skip_cached"].as_bool().unwrap_or(false);
		job.source_chunks = v["source_chunks"].as_u64().unwrap_or(0);
		job.centers = serde_json::from_value(v["centers"].clone()).map_err(fail)?;
		if let Some(slots) = v["current_slots"].as_array() {
			let input = job
				.files
				.pop_front()
				.ok_or("Missing checkpoint current region")?;
			let mut indices = VecDeque::new();
			for slot in slots {
				let n = slot
					.as_u64()
					.filter(|n| *n < 1024)
					.ok_or("Invalid checkpoint chunk slot")?;
				indices.push_back(n as usize);
			}
			let attempt = v["current_attempt"].as_u64().unwrap_or(0).min(2) as u8;
			job.current = Some(Current {
				input,
				indices,
				chunk_attempt: attempt,
			});
		}
		job.prioritize(job.centers);
		Ok(job)
	}
	fn error(&mut self, message: String) {
		self.errors = self.errors.saturating_add(1);
		tracing::warn!("MinedMap offline: {message}");
		if self.failed.len() < 65536 {
			self.failed.push(message.clone());
		}
		self.last_error = Some(message);
	}
	fn retry(&mut self, mut input: Input, message: String) {
		if input.attempt < 2 {
			input.attempt += 1;
			self.retries += 1;
			tracing::warn!("MinedMap source retry {}: {message}", input.label());
			self.files.push_back(input);
		} else {
			self.error(format!("{}: {message}", input.label()));
			self.regions_done += 1;
		}
	}
	pub fn failure_report(&self) -> serde_json::Value {
		serde_json::json!({"world":self.world,"failed":self.failed,"errors":self.errors,"truncated":self.errors>self.failed.len() as u64})
	}
	pub fn status(&self) -> serde_json::Value {
		serde_json::json!({"mode":if self.skip_cached{"missingrender"}else if self.radius.is_some(){"radiusrender"}else{"fullrender"},"source_chunks_seen":self.source_chunks,"regions_done":self.regions_done,"regions_total":self.regions_total,"scanned":self.scanned,"rendered":self.rendered,"errors":self.errors,"retries":self.retries,"skipped":self.skipped,"last_error":self.last_error,"failed_records":self.failed.len(),"current_region":self.current.as_ref().map(|c|serde_json::json!({"dimension":DIMENSIONS[c.input.dim],"x":c.input.x,"z":c.input.z,"remaining":c.indices.len()}))})
	}
	/// A single region open or a single verified chunk per invocation.
	/// Returns true only after all matching saved regions are exhausted.
	pub fn step(
		&mut self,
		cache: &mut Cache,
		blocks: &BlockTypes,
		biomes: &BiomeTypes,
		nether_y: i32,
		atlas: &Atlas,
		borders: &[Option<crate::border::Border>; 3],
	) -> bool {
		if self.current.is_none() {
			let Some(input) = self.files.pop_front() else {
				return true;
			};
			if borders[input.dim].is_some_and(|b| !b.region(input.x, input.z)) {
				self.regions_done += 1;
				return false;
			}
			match saved_world::list_chunk_slots(
				&self.world,
				&dimension(input.dim),
				input.x,
				input.z,
			) {
				Ok(slots) if slots.iter().all(|&s| s < 1024) => {
					let mut slots = slots;
					slots.sort_unstable();
					slots.dedup();
					self.source_chunks += slots.len() as u64;
					// Each region is processed in contiguous 4x4 chunk tiles, starting nearest the spawn.
					let (sx, sz) = self.centers[input.dim].unwrap_or((0, 0));
					slots.sort_by_key(|s| {
						let x = i32::from(*s % 32);
						let z = i32::from(*s / 32);
						let tx = input.x * 8 + x.div_euclid(4);
						let tz = input.z * 8 + z.div_euclid(4);
						let dx = i64::from(tx - sx.div_euclid(4));
						let dz = i64::from(tz - sz.div_euclid(4));
						{
							let gx = tx.div_euclid(2);
							let gz = tz.div_euclid(2);
							let px = gx - sx.div_euclid(8);
							let pz = gz - sz.div_euclid(8);
							(
								i64::from(px).abs().max(i64::from(pz).abs()),
								gx,
								gz,
								dx.abs().max(dz.abs()),
								tx,
								tz,
								z.rem_euclid(4),
								x.rem_euclid(4),
							)
						}
					});
					self.current = Some(Current {
						input,
						indices: slots.into_iter().map(usize::from).collect(),
						chunk_attempt: 0,
					});
				}
				Ok(_) => self.retry(input, "Invalid saved chunk slot".into()),
				Err(e) => self.retry(input, api_error(e)),
			}
			return false;
		}
		let Some(mut current) = self.current.take() else {
			return false;
		};
		let Some(slot) = current.indices.pop_front() else {
			self.regions_done += 1;
			return false;
		};
		let key = Key {
			dim: current.input.dim,
			x: current.input.x * 32 + (slot % 32) as i32,
			z: current.input.z * 32 + (slot / 32) as i32,
		};
		if borders[key.dim].is_some_and(|b| !b.chunk(key)) {
			self.skipped += 1;
			current.chunk_attempt = 0;
			self.current = Some(current);
			return false;
		}
		if self.radius.is_none_or(|r| r.contains(key)) {
			if self.skip_cached && cache.has_for_border(key, borders[key.dim]) {
				self.skipped += 1;
				self.current = Some(current);
				return false;
			}
			let raw =
				match saved_world::read_chunk_nbt(&self.world, &dimension(key.dim), key.x, key.z) {
					Ok(Some(raw)) => raw,
					Ok(None) => {
						self.error(format!(
							"{} chunk ({},{}): saved chunk disappeared",
							DIMENSIONS[key.dim], key.x, key.z
						));
						current.chunk_attempt = 0;
						self.current = Some(current);
						return false;
					}
					Err(e) => {
						let message = format!(
							"{} chunk ({},{}): {}",
							DIMENSIONS[key.dim],
							key.x,
							key.z,
							api_error(e)
						);
						if current.chunk_attempt < 2 {
							current.chunk_attempt += 1;
							self.retries += 1;
							tracing::warn!("MinedMap chunk retry: {message}");
							current.indices.push_front(slot);
						} else {
							current.chunk_attempt = 0;
							self.error(message);
						}
						self.current = Some(current);
						return false;
					}
				};
			current.chunk_attempt = 0;
			self.scanned += 1;
			let result = (|| -> Result<(), String> {
				let data = fastnbt::from_bytes::<de::Chunk>(&raw).map_err(fail)?;
				let (mut map, mut light) = render(
					&data,
					key,
					blocks,
					biomes,
					nether_y,
					atlas,
					&mut self.scratch,
					borders[key.dim],
				)?;
				if let Some(b) = borders[key.dim] {
					b.mask(key, &mut map, &mut light, &mut self.scratch.names);
				}
				cache.save(key, &map, &light, &self.scratch.names)
			})();
			match result {
				Ok(()) => self.rendered += 1,
				Err(e) => self.error(format!(
					"{} chunk ({},{}): {e}",
					DIMENSIONS[key.dim], key.x, key.z
				)),
			}
		}
		self.current = Some(current);
		false
	}
}
// Names for the cursor footer come from the original modern biome palette,
// never by guessing a biome from its colour. Legacy chunks keep an empty name.
fn biome_name(
	data: &de::Chunk,
	section_index: Option<usize>,
	y: i32,
	x: usize,
	z: usize,
) -> Option<&str> {
	let de::ChunkVariant::V1_18 { sections, .. } = &data.chunk else {
		return None;
	};
	let section = sections.get(section_index?)?;
	let de::SectionV1_18Variant::V1_18 { biomes, .. } = &section.section else {
		return None;
	};
	if biomes.palette.len() == 1 {
		return biomes.palette.first().map(String::as_str);
	}
	let n = biomes.palette.len();
	if !(2..=64).contains(&n) {
		return None;
	}
	let bits = (usize::BITS - (n - 1).leading_zeros()) as usize;
	let per = 64 / bits;
	let i = (y.rem_euclid(16) as usize / 4) * 16 + (z / 4) * 4 + x / 4;
	let packed = biomes.data.as_ref()?;
	let word = *packed.get(i / per)? as u64;
	let index = (word >> ((i % per) * bits)) & ((1u64 << bits) - 1);
	biomes.palette.get(index as usize).map(String::as_str)
}
// Exact modern palette entry at the selected surface; legacy data falls back to flat colours.
fn block_name(
	data: &de::Chunk,
	section_index: Option<usize>,
	y: i32,
	x: usize,
	z: usize,
) -> Option<&str> {
	let de::ChunkVariant::V1_18 { sections, .. } = &data.chunk else {
		return None;
	};
	let section = sections.get(section_index?)?;
	let de::SectionV1_18Variant::V1_18 { block_states, .. } = &section.section else {
		return None;
	};
	let n = block_states.palette.len();
	if !(1..=4096).contains(&n) {
		return None;
	}
	let idx = if n == 1 {
		0
	} else {
		let bits = ((usize::BITS - (n - 1).leading_zeros()) as usize).max(4);
		let per = 64 / bits;
		let i = y.rem_euclid(16) as usize * 256 + z * 16 + x;
		let word = *block_states.data.as_ref()?.get(i / per)? as u64;
		((word >> ((i % per) * bits)) & ((1u64 << bits) - 1)) as usize
	};
	Some(block_states.palette.get(idx)?.as_ref())
}
fn render(
	data: &de::Chunk,
	key: Key,
	blocks: &BlockTypes,
	biomes: &BiomeTypes,
	nether_y: i32,
	atlas: &Atlas,
	scratch: &mut RenderScratch,
	border: Option<crate::border::Border>,
) -> Result<(Vec<u8>, RgbaImage), String> {
	scratch.reset();
	let (chunk, _unknown) = world::chunk::Chunk::new(data, blocks, biomes).map_err(fail)?;
	let mut layer = LayerData::default();
	let mut list: Vec<Biome> = Vec::new();
	let names = &mut scratch.names;
	let surface_names = &mut scratch.surface_names;
	let mut gap = [key.dim != 1; 256];
	let mut complete = [false; 256];
	let mut pending: Vec<LayerBlockCoords> = BlockZ::iter()
		.flat_map(|z| BlockX::iter().map(move |x| LayerBlockCoords { x, z }))
		.collect();
	pending.retain(|c| border.is_none_or(|b| b.column(key, c.x.0 as i32, c.z.0 as i32)));
	let mut previous_y = if key.dim == 1 {
		Some(nether_y.div_euclid(16) + 1)
	} else {
		None
	};
	let air = [
		blocks.get("minecraft:air"),
		blocks.get("minecraft:cave_air"),
		blocks.get("minecraft:void_air"),
	];
	let mut ceiling = Vec::new();
	for section in chunk.sections().rev() {
		let sy = section.y.0;
		let section_index = match &data.chunk {
			de::ChunkVariant::V1_18 { sections, .. } => sections.iter().position(|s| s.y == sy),
			_ => None,
		};
		if key.dim == 1 && sy > nether_y.div_euclid(16) {
			continue;
		}
		if key.dim == 1 && previous_y.is_some_and(|p| p > sy + 1) {
			gap.fill(true);
		}
		previous_y = Some(sy);
		for y in BlockY::iter().rev() {
			let height = BlockHeight::new(section.y, y).map_err(fail)?;
			if key.dim == 1 && height.0 > nether_y {
				continue;
			}
			for &xz in &pending {
				let x = xz.x;
				let z = xz.z;
				let i = xz.offset();
				let coords = SectionBlockCoords { xz, y };
				let block = section.section.block_at(coords).map_err(fail)?;
				if key.dim == 1 && height.0 == nether_y && !gap[i] {
					if let Some(b) =
						block.filter(|b| !air.iter().flatten().any(|a| std::ptr::eq(*b, *a)))
					{
						let biome = *section.biomes.biome_at(section.y, coords).map_err(fail)?;
						let bn =
							biome_name(data, section_index, height.0, x.0 as usize, z.0 as usize)
								.unwrap_or_default()
								.to_owned();
						let sn =
							block_name(data, section_index, height.0, x.0 as usize, z.0 as usize)
								.unwrap_or_default()
								.to_owned();
						ceiling.push((
							xz,
							b.block_color,
							biome,
							bn,
							sn,
							height,
							section.block_light.block_light_at(coords),
						));
					}
				}
				if !gap[i] {
					if block.is_some_and(|b| air.iter().flatten().any(|a| std::ptr::eq(b, *a))) {
						gap[i] = true;
					} else {
						continue;
					}
				}
				if let Some(b) = block.filter(|b| b.block_color.is(BlockFlag::Opaque)) {
					if layer.blocks[xz].is_none() {
						layer.blocks[xz] = Some(b.block_color);
						let biome = *section.biomes.biome_at(section.y, coords).map_err(fail)?;
						let idx = if let Some(i) = list.iter().position(|v| *v == biome) {
							i
						} else {
							list.push(biome);
							list.len() - 1
						};
						layer.biomes[xz] = NonZeroU16::new((idx + 1) as u16);
						names[i].push_str(
							biome_name(data, section_index, height.0, x.0 as usize, z.0 as usize)
								.unwrap_or_default(),
						);
						if atlas.scale() > 1 {
							surface_names[i].push_str(
								block_name(
									data,
									section_index,
									height.0,
									x.0 as usize,
									z.0 as usize,
								)
								.unwrap_or_default(),
							);
						}
					}
					if !b.block_color.is(BlockFlag::Water) {
						layer.depths[xz] = Some(height);
						complete[i] = true;
					}
				} else if layer.blocks[xz].is_none() {
					layer.block_light[xz] = section.block_light.block_light_at(coords);
				}
			}
			pending.retain(|c| !complete[c.offset()]);
			if pending.is_empty() {
				break;
			}
		}
		if pending.is_empty() {
			break;
		}
	}
	for (xz, color, biome, bn, sn, height, light) in ceiling {
		let i = xz.offset();
		if gap[i] || layer.blocks[xz].is_some() {
			continue;
		}
		layer.blocks[xz] = Some(color);
		layer.depths[xz] = Some(height);
		layer.block_light[xz] = light;
		let idx = if let Some(i) = list.iter().position(|v| *v == biome) {
			i
		} else {
			list.push(biome);
			list.len() - 1
		};
		layer.biomes[xz] = NonZeroU16::new((idx + 1) as u16);
		names[i].push_str(&bn);
		if atlas.scale() > 1 {
			surface_names[i].push_str(&sn);
		}
	}
	let coords = ChunkCoords {
		x: ChunkX::new(key.x.rem_euclid(32)),
		z: ChunkZ::new(key.z.rem_euclid(32)),
	};
	let mut region = ProcessedRegion::default();
	region.biome_list = list;
	region.chunks[coords] = Some(Box::new(ProcessedChunk {
		blocks: layer.blocks,
		biomes: layer.biomes,
		depths: layer.depths,
	}));
	let map = render_map_chunk(&region, coords);
	let map = atlas.recipes(
		map,
		&region.chunks[coords].as_ref().expect("inserted chunk"),
		surface_names,
	);
	let light = render_chunk_lightmap(layer.block_light);
	Ok((map, DynamicImage::ImageLumaA8(light).to_rgba8()))
}
#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn radius_boundaries() {
		let r = Radius {
			dim: 0,
			x: 0,
			z: 0,
			blocks: 16,
		};
		assert!(r.contains(Key {
			dim: 0,
			x: -1,
			z: 0
		}));
		assert!(r.contains(Key { dim: 0, x: 1, z: 0 }));
		assert!(!r.contains(Key { dim: 0, x: 1, z: 1 }));
		assert!(!r.contains(Key { dim: 1, x: 0, z: 0 }));
		assert!(r.intersects_region(-1, 0));
		assert!(!r.intersects_region(1, 0));
	}
}
