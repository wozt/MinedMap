//! Bounded, read-only capture of loaded chunks near players.
use crate::cache::{Cache, DIMENSIONS, Key};
use crate::offline::{Job, Radius};
use crate::texture::Atlas;
use image::{DynamicImage, RgbaImage};
use minedmap::{
	render::{ProcessedChunk, ProcessedRegion, render_chunk_lightmap, render_map_chunk},
	resource::{BiomeTypes, BlockColor, BlockFlag, BlockTypes},
	types::{BlockX, BlockZ, ChunkCoords, ChunkX, ChunkZ, LayerBlockCoords},
	world::layer::{BlockHeight, LayerData},
};
use pumpkin_plugin_api::{Server, common::BlockPos, world::Chunk};
use std::{
	collections::{HashMap, HashSet, VecDeque},
	num::NonZeroU16,
	path::{Path, PathBuf},
};

fn env_int<T: std::str::FromStr>(name: &str, default: T) -> Result<T, String> {
	match std::env::var(name) {
		Ok(v) => v.trim().parse().map_err(|_| format!("Invalid {name}")),
		Err(std::env::VarError::NotPresent) => Ok(default),
		Err(e) => Err(format!("{name}: {e}")),
	}
}
fn dimension(name: &str) -> Option<usize> {
	DIMENSIONS
		.iter()
		.position(|d| name == format!("minecraft:{d}"))
}
fn biome_name(debug: &str) -> String {
	let raw = debug
		.rsplit("::")
		.next()
		.unwrap_or(debug)
		.trim_end_matches("()");
	let mut name = String::from("minecraft:");
	for (i, c) in raw.chars().enumerate() {
		if c.is_ascii_uppercase() && i != 0 {
			name.push('_');
		}
		name.push(c.to_ascii_lowercase());
	}
	name
}

fn is_air(name: &str) -> bool {
	matches!(
		name,
		"minecraft:air"
			| "minecraft:cave_air"
			| "minecraft:void_air"
			| "air"
			| "cave_air"
			| "void_air"
	)
}
// Same roof-skipping rule as Dynmap's vertical Nether ray: do not
// consider a block until the ray has first entered air below the ceiling.
fn visible(dim: usize, gap: &mut bool, name: &str) -> bool {
	if dim != 1 {
		return true;
	}
	if !*gap && is_air(name) {
		*gap = true;
	}
	*gap
}
fn valid(x: i32, z: i32) -> bool {
	x.unsigned_abs() <= 1_875_000 && z.unsigned_abs() <= 1_875_000
}
fn player_chunk(v: f64) -> Option<i32> {
	if v.is_finite() && v.abs() <= 30_000_000.0 {
		Some((v.floor() as i32).div_euclid(16))
	} else {
		None
	}
}

struct Work {
	key: Key,
	min_y: i32,
	max_y: i32,
	column: usize,
	y: Option<i32>,
	gap: bool,
	surface: bool,
	light: u8,
	layer: LayerData,
	biome_list: Vec<minedmap::resource::Biome>,
	biome_names: Vec<String>,
	surface_names: Vec<String>,
	unknown: bool,
}
impl Work {
	fn new(key: Key, min_y: i32, max_y: i32) -> Self {
		Self {
			key,
			min_y,
			max_y,
			column: 0,
			y: None,
			gap: false,
			surface: false,
			light: 0,
			layer: LayerData::default(),
			biome_list: Vec::new(),
			biome_names: vec![String::new(); 256],
			surface_names: vec![String::new(); 256],
			unknown: false,
		}
	}
	fn finish_column(&mut self) {
		self.column += 1;
		self.y = None;
		self.gap = false;
		self.surface = false;
		self.light = 0;
	}
	fn render(self, atlas: &Atlas) -> Result<(Vec<u8>, RgbaImage, Vec<String>), String> {
		let lx = self.key.x.rem_euclid(32) as usize;
		let lz = self.key.z.rem_euclid(32) as usize;
		let coords = ChunkCoords {
			x: ChunkX::new(lx),
			z: ChunkZ::new(lz),
		};
		let mut region = ProcessedRegion::default();
		region.biome_list = self.biome_list;
		region.chunks[coords] = Some(Box::new(ProcessedChunk {
			blocks: self.layer.blocks,
			biomes: self.layer.biomes,
			depths: self.layer.depths,
		}));
		let light = render_chunk_lightmap(self.layer.block_light);
		let map = render_map_chunk(&region, coords);
		let map = atlas.recipes(
			map,
			&region.chunks[coords].as_ref().expect("inserted chunk"),
			&self.surface_names,
		);
		Ok((
			map,
			DynamicImage::ImageLumaA8(light).to_rgba8(),
			self.biome_names,
		))
	}
	// One position per iteration, with bounded additional calls on new IDs and surfaces.
	fn step(
		&mut self,
		chunk: &Chunk,
		budget: usize,
		blocks: &BlockTypes,
		biomes: &BiomeTypes,
		names: &mut HashMap<u16, (String, Option<BlockColor>)>,
		border: Option<crate::border::Border>,
	) {
		for _ in 0..budget {
			if self.column >= 256 {
				break;
			}
			let x = (self.column % 16) as i32;
			let z = (self.column / 16) as i32;
			if border.is_some_and(|b| !b.column(self.key, x, z)) {
				self.finish_column();
				continue;
			}
			let coords = LayerBlockCoords {
				x: BlockX::new(x as usize),
				z: BlockZ::new(z as usize),
			};
			let y = match self.y {
				Some(y) => y,
				None => {
					let y = if self.key.dim == 1 {
						self.max_y
					} else {
						{
							let top = chunk.get_top_block_y(x, z);
							if top <= self.min_y {
								self.max_y
							} else {
								top.saturating_add(1).clamp(self.min_y, self.max_y)
							}
						}
					};
					self.y = Some(y);
					y
				}
			};
			let pos = || BlockPos { x, y, z };
			let id = chunk.get_block_state_id(pos());
			let (name, color) = names.entry(id).or_insert_with(|| {
				let n = chunk.get_block_state(pos()).block_name;
				let c = blocks.get(&n).map(|b| b.block_color);
				(n, c)
			});
			let color = *color;
			if color.is_none() {
				self.unknown = true;
			}
			// Ignore the Nether roof until the ray enters an interior air pocket.
			if visible(self.key.dim, &mut self.gap, name.as_str()) {
				if let Some(c) = color.filter(|c| c.is(BlockFlag::Opaque)) {
					if !self.surface {
						self.surface = true;
						self.surface_names[self.column] = name.clone();
						self.layer.blocks[coords] = Some(c);
						let biome = biome_name(&format!("{:?}", chunk.get_biome(pos())));
						self.biome_names[self.column] = biome.clone();
						let b = *biomes.get(&biome).unwrap_or_else(|| {
							self.unknown = true;
							biomes.get_fallback()
						});
						let i = if let Some(i) = self.biome_list.iter().position(|v| *v == b) {
							i
						} else {
							self.biome_list.push(b);
							self.biome_list.len() - 1
						};
						self.layer.biomes[coords] = NonZeroU16::new((i + 1) as u16);
						self.layer.block_light[coords] = self.light;
					}
					if !c.is(BlockFlag::Water) {
						self.layer.depths[coords] = Some(BlockHeight(y));
						self.finish_column();
						continue;
					}
				} else if !self.surface {
					self.light = chunk.get_block_light(pos()).min(15);
				}
			}
			if y <= self.min_y {
				// No interior air pocket: use the actual block at the scan ceiling.
				if self.key.dim == 1 && !self.gap && !self.surface {
					let top_y = self.max_y;
					let top = || BlockPos { x, y: top_y, z };
					let id = chunk.get_block_state_id(top());
					let (name, color) = names.entry(id).or_insert_with(|| {
						let n = chunk.get_block_state(top()).block_name;
						let c = blocks.get(&n).map(|b| b.block_color);
						(n, c)
					});
					if !is_air(name) {
						if let Some(c) = *color {
							self.layer.blocks[coords] = Some(c);
							self.layer.depths[coords] = Some(BlockHeight(self.max_y));
							self.surface_names[self.column] = name.clone();
							let biome = biome_name(&format!("{:?}", chunk.get_biome(top())));
							self.biome_names[self.column] = biome.clone();
							let b = *biomes.get(&biome).unwrap_or_else(|| {
								self.unknown = true;
								biomes.get_fallback()
							});
							let i = if let Some(i) = self.biome_list.iter().position(|v| *v == b) {
								i
							} else {
								self.biome_list.push(b);
								self.biome_list.len() - 1
							};
							self.layer.biomes[coords] = NonZeroU16::new((i + 1) as u16);
							self.layer.block_light[coords] = chunk.get_block_light(top()).min(15);
						}
					}
				}
				self.finish_column();
			} else {
				self.y = Some(y - 1);
			}
		}
	}
}

pub struct Capture {
	pub borders: [Option<crate::border::Border>; 3],
	pub budget: usize,
	radius: i32,
	refresh: u64,
	nether_y: i32,
	settings: crate::cache::Settings,
	settings_error: Option<String>,
	root: PathBuf,
	world: Option<String>,
	pub cache: Option<Cache>,
	pub status: &'static str,
	pub tick: u64,
	pub centers: [Option<(i32, i32)>; 3],
	spawn_centers: [Option<(i32, i32)>; 3],
	browser_spawns: [Option<[i32; 2]>; 3],
	changed: std::collections::BTreeMap<Key, u64>,
	live_forced: HashSet<Key>,
	last_report_completed: u64,
	work: Option<Work>,
	queue: VecDeque<Key>,
	attempted: HashMap<Key, u64>,
	names: HashMap<u16, (String, Option<BlockColor>)>,
	blocks: BlockTypes,
	biomes: BiomeTypes,
	fallback: (i32, i32),
	online: usize,
	matching: usize,
	probes: u64,
	misses: u64,
	completed: u64,
	atlas: Atlas,
	offline: Option<Job>,
	last_offline: Option<serde_json::Value>,
	paused: bool,
	offline_budget: usize,
	offline_ms: u64,
	zoom_interval: u64,
	source_counts: [usize; 3],
	source_error: Option<String>,
	players: serde_json::Value,
	mintps: f64,
	restore_pending: bool,
	rate: f64,
	rate_sample: Option<(std::time::Instant, u64)>,
}
impl Capture {
	pub fn http_limits(&self) -> (usize, usize) {
		(self.settings.max_clients, self.settings.accept_per_cycle)
	}
	pub fn from_env(root: &Path) -> Result<Self, String> {
		let budget = env_int("MINEDMAP_SCAN_BUDGET", 64usize)?;
		let radius = env_int("MINEDMAP_RADIUS", 2i32)?;
		let offline_budget = env_int("MINEDMAP_OFFLINE_CHUNKS_PER_TICK", 8usize)?;
		let offline_ms = env_int("MINEDMAP_OFFLINE_MS_PER_TICK", 8u64)?;
		let zoom_interval = env_int("MINEDMAP_ZOOM_INTERVAL", 1u64)?;
		if !(1..=20).contains(&zoom_interval) {
			return Err("MINEDMAP_ZOOM_INTERVAL must be 1..20".into());
		}
		if !(1..=64).contains(&offline_budget) || !(1..=30).contains(&offline_ms) {
			return Err("Invalid offline render budget".into());
		}
		let refresh = env_int("MINEDMAP_REFRESH_TICKS", 1200u64)?;
		let settings = crate::cache::Settings::load(root)?;
		let nether_y = settings.nether_height;
		let fallback = (
			env_int("MINEDMAP_CHUNK_X", 0i32)?,
			env_int("MINEDMAP_CHUNK_Z", 0i32)?,
		);
		if !(1..=128).contains(&budget)
			|| !(0..=4).contains(&radius)
			|| !(200..=72000).contains(&refresh)
			|| !(16..=127).contains(&nether_y)
			|| !valid(fallback.0, fallback.1)
		{
			return Err("Invalid MINEDMAP capture settings".into());
		}
		let world = match std::env::var("MINEDMAP_WORLD") {
			Ok(v) if !v.is_empty() => Some(v),
			Ok(_) | Err(std::env::VarError::NotPresent) => None,
			Err(e) => return Err(e.to_string()),
		};
		let atlas = Atlas::load(&root.join("textures.json"))?;
		Ok(Self {
			borders: [None; 3],
			atlas,
			budget,
			radius,
			refresh,
			nether_y,
			settings,
			settings_error: None,
			root: root.to_owned(),
			world,
			cache: None,
			status: "initializing",
			tick: 0,
			centers: [None; 3],
			spawn_centers: [None; 3],
			browser_spawns: [None; 3],
			changed: std::collections::BTreeMap::new(),
			live_forced: HashSet::new(),
			last_report_completed: 0,
			work: None,
			queue: VecDeque::new(),
			attempted: HashMap::new(),
			names: HashMap::new(),
			blocks: BlockTypes::default(),
			biomes: BiomeTypes::default(),
			fallback,
			online: 0,
			matching: 0,
			probes: 0,
			misses: 0,
			completed: 0,
			offline: None,
			last_offline: None,
			paused: false,
			offline_budget,
			offline_ms,
			zoom_interval,
			source_counts: [0; 3],
			source_error: Some("Waiting for world inventory".into()),
			players: serde_json::json!([]),
			mintps: 18.0,
			restore_pending: root.join("render-job-v4.json").is_file(),
			rate: 0.0,
			rate_sample: None,
		})
	}
	pub fn status_json(&self) -> serde_json::Value {
		let active=self.work.as_ref().map(|w|serde_json::json!({"dimension":DIMENSIONS[w.key.dim],"x":w.key.x,"z":w.key.z,"columns":w.column,"total":256}));
		let dims:Vec<_>=DIMENSIONS.iter().enumerate().map(|(i,d)|serde_json::json!({"id":d,"world_border":self.borders[i].map(|b|b.json()),"count":self.cache.as_ref().map_or(0,|c|c.count(i)),"regions":self.cache.as_ref().map_or(0,|c|c.region_count(i)),"center":self.centers[i].or_else(||self.cache.as_ref().and_then(|c|c.center(i)))})).collect();
		serde_json::json!({"status":self.status,"world":self.world,"active":active,"dimensions":dims,"queue":self.queue.len(),"budget":self.budget,"ui_version":"0072","navigation_patch":"0072","config_patch":"0067","http":{"max_clients":self.settings.max_clients,"accept_per_cycle":self.settings.accept_per_cycle},"interface":self.settings.interface_json(),"spawn_positions":self.browser_spawns,"settings_error":self.settings_error,"nether_requested":self.settings.nether_height,"nether_ceiling":self.nether_y,"architecture":"blocks-v4","render_patch":"0038","image_patch":"0051","image_codec":"webp-configurable","webp_quality":self.cache.as_ref().map(|c|c.quality_label()),"z1_codec":"browser-z12","atlas_id":self.cache.as_ref().map(|c|c.published().atlas_id()),"z2plus_codec":"browser-z2;webp-configurable-z3-z9","resampling":"nearest","live_pending":self.changed.len(),"live_queue":self.queue.len(),"live_completed":self.completed,"zoom_levels":9,"tile_size":512,"performance_patch":"0032","zoom_interval":self.zoom_interval,"zoom":self.cache.as_ref().map(|c|c.zoom_diagnostics()),"mintps":self.mintps,"render_rate":self.rate,"restore_pending":self.restore_pending,"offline_sources":{"overworld":self.source_counts[0],"the_nether":self.source_counts[1],"the_end":self.source_counts[2]},"players":self.players,"texture_patch":"0041","texture_pixels_per_block":self.atlas.scale(),"texture_count":self.atlas.len(),"texture_source":self.atlas.source(),"cache_ready":self.cache.is_some(),"snapshot_ready":self.source_error.is_none(),"source_error":self.source_error,"source_backend":"pumpkin-saved-world","paused":self.paused,"offline_budget":self.offline_budget,"offline_ms":self.offline_ms,"offline":self.offline.as_ref().map(Job::status),"last_offline":self.last_offline,"legacy_pending":self.cache.as_ref().map_or(0,Cache::legacy_count),"online_players":self.online,"matching_players":self.matching,"chunk_probes":self.probes,"chunk_misses":self.misses,"completed":self.completed})
	}
	fn atomic_json(&self, name: &str, v: &serde_json::Value) -> Result<(), String> {
		use std::io::Write;
		let path = self.root.join(name);
		let temp = path.with_extension("tmp");
		let mut f = std::fs::File::create(&temp).map_err(|e| e.to_string())?;
		f.write_all(v.to_string().as_bytes())
			.map_err(|e| e.to_string())?;
		f.sync_all().map_err(|e| e.to_string())?;
		drop(f);
		std::fs::rename(temp, path).map_err(|e| e.to_string())
	}
	fn persist_job(&mut self) {
		if let Some(cache) = self.cache.as_mut() {
			if let Err(e) = cache.flush_pending() {
				tracing::warn!("MinedMap checkpoint flush: {e}");
				return;
			}
		}
		if let (Some(job), Some(world)) = (&self.offline, &self.world) {
			if let Err(e) =
				self.atomic_json("render-job-v4.json", &job.checkpoint(world, self.paused))
			{
				tracing::warn!("MinedMap checkpoint: {e}");
			}
		}
	}
	fn forget_job(&mut self) {
		self.restore_pending = false;
		if let Err(e) = std::fs::remove_file(self.root.join("render-job-v4.json")) {
			if e.kind() != std::io::ErrorKind::NotFound {
				tracing::warn!("MinedMap checkpoint removal: {e}");
			}
		}
	}
	pub fn tune(&mut self, kind: u8, n: u64) -> Result<String, String> {
		match kind {
			0 if (1..=64).contains(&n) => self.offline_budget = n as usize,
			1 if (1..=30).contains(&n) => self.offline_ms = n,
			2 if (10..=20).contains(&n) => self.mintps = n as f64,
			_ => return Err("Allowed: budget 1..64, timebudget 1..30 ms, mintps 10..20".into()),
		};
		self.atomic_json(
			"render-settings.json",
			&serde_json::json!({"budget":self.offline_budget,"ms":self.offline_ms,"mintps":self.mintps}),
		)?;
		Ok(format!(
			"Render budget: {} chunks / {} ms, min TPS {}",
			self.offline_budget, self.offline_ms, self.mintps
		))
	}
	pub fn missing_job(&mut self, dim: Option<usize>) -> Result<String, String> {
		let message = self.start_job(dim, None)?;
		if let Some(j) = self.offline.as_mut() {
			j.skip_existing();
		}
		self.persist_job();
		Ok(format!("{message} Existing cached chunks will be skipped."))
	}
	pub fn matches_world(&self, id: &str) -> bool {
		self.world.as_deref() == Some(id)
	}
	pub fn shutdown(&mut self) {
		self.persist_job();
	}
	pub fn set_paused(&mut self, paused: bool) {
		self.paused = paused;
		self.status = if paused { "paused" } else { "idle" };
		self.persist_job();
	}
	pub fn cancel_job(&mut self) {
		self.persist_job();
		self.forget_job();
		self.rate = 0.0;
		self.rate_sample = None;
		if let Some(job) = self.offline.take() {
			let mut s = job.status();
			s["result"] = serde_json::json!("cancelled");
			self.last_offline = Some(s);
		}
		self.work = None;
		self.queue.clear();
		self.changed.clear();
		self.live_forced.clear();
		self.attempted.clear();
		self.status = if self.paused { "paused" } else { "idle" };
	}
	pub fn start_job(
		&mut self,
		dim: Option<usize>,
		radius: Option<Radius>,
	) -> Result<String, String> {
		if self.offline.is_some() || self.restore_pending {
			return Err(
				"A fullrender or pending checkpoint already exists; cancel it first".into(),
			);
		}
		if self.cache.is_none() {
			return Err("Map cache not initialized".into());
		}
		let world = self.world.as_deref().ok_or("World not initialized")?;
		let mut job = Job::new(world, dim, radius)?;
		job.prioritize(self.spawn_centers);
		let n = job.regions_total;
		self.offline = Some(job);
		self.paused = false;
		self.last_offline = None;
		self.status = "offline_render";
		self.rate = 0.0;
		self.rate_sample = None;
		self.persist_job();
		Ok(format!(
			"Offline render queued: {n} accessible region(s). No chunks will be loaded or generated."
		))
	}
	pub fn clear(&mut self, dim: Option<usize>) -> Result<String, String> {
		self.set_paused(true);
		self.cancel_job();
		let cache = self.cache.as_mut().ok_or("Map cache not initialized")?;
		let mut n = 0;
		for d in 0..3 {
			if dim.is_none_or(|v| v == d) {
				n += cache.clear_dim(d)?;
			}
		}
		Ok(format!(
			"Removed {n} map-cache file(s). Minecraft world untouched. Rendering paused; use /minedmap resume or fullrender."
		))
	}
	fn refresh_queue(&mut self, server: &Server) {
		let mut targets = Vec::new();
		let mut seen = HashSet::new();
		let Some(world_id) = self.world.as_deref() else {
			return;
		};
		let players = server.get_all_players();
		self.online = players.len();
		self.matching = 0;
		for p in players.into_iter().take(16) {
			let w = p.get_world();
			if w.get_id() != world_id {
				continue;
			}
			let Some(dim) = dimension(&w.get_dimension()) else {
				continue;
			};
			let (x, _, z) = p.get_position();
			let (Some(x), Some(z)) = (player_chunk(x), player_chunk(z)) else {
				continue;
			};
			self.matching += 1;
			self.centers[dim] = Some((x, z));
			for dz in -self.radius..=self.radius {
				for dx in -self.radius..=self.radius {
					let k = Key {
						dim,
						x: x + dx,
						z: z + dz,
					};
					if valid(k.x, k.z) && seen.insert(k) {
						targets.push((dx.abs().max(dz.abs()), k));
					}
				}
			}
		}
		// Retain a configured seed only when no player is present. Never load it.
		if targets.is_empty() {
			// Probe each dimension's actual spawn neighbourhood, without loading chunks.
			for w in server.get_all_worlds() {
				if w.get_id() != world_id {
					continue;
				}
				let Some(dim) = dimension(&w.get_dimension()) else {
					continue;
				};
				let spawn = w.get_spawn_location().pos;
				let (x, z) = (spawn.x.div_euclid(16), spawn.z.div_euclid(16));
				self.centers[dim] = Some((x, z));
				self.spawn_centers[dim] = Some((x, z));
				for dz in -self.radius..=self.radius {
					for dx in -self.radius..=self.radius {
						let k = Key {
							dim,
							x: x + dx,
							z: z + dz,
						};
						if valid(k.x, k.z) && seen.insert(k) {
							targets.push((dx.abs().max(dz.abs()), k));
						}
					}
				}
			}
			let k = Key {
				dim: 0,
				x: self.fallback.0,
				z: self.fallback.1,
			};
			if seen.insert(k) {
				targets.push((0, k));
			}
		}
		let Some(cache) = &self.cache else {
			return;
		};
		targets.sort_by_key(|(distance, k)| (cache.has(*k), *distance, *k));
		self.queue = targets
			.into_iter()
			.map(|(_, k)| k)
			.filter(|k| {
				self.work.as_ref().is_none_or(|w| w.key != *k)
					&& self.attempted.get(k).is_none_or(|t| {
						self.tick.saturating_sub(*t)
							>= if cache.has(*k) { self.refresh } else { 100 }
					})
			})
			.collect();
		// Keep retry metadata bounded to active neighbourhoods and recent captures.
		self.attempted
			.retain(|_, t| self.tick.saturating_sub(*t) < self.refresh.max(100) * 2);
	}

	pub fn accept_changes(&mut self, inbox: &crate::live_events::Inbox) {
		let Ok(mut q) = inbox.lock() else {
			return;
		};
		let Some(world) = self.world.as_deref() else {
			return;
		};
		for ((id, k), _) in std::mem::take(&mut *q) {
			if id == world && self.changed.len() < 8192 {
				self.changed.insert(k, self.tick.saturating_add(100));
			}
		}
	}
	fn collect_live(&mut self, server: &Server) {
		self.online = 0;
		self.matching = 0;
		let Some(id) = self.world.as_deref() else {
			return;
		};
		let Some(cache) = self.cache.as_ref() else {
			return;
		};
		let players = server.get_all_players();
		self.online = players.len();
		let mut targets = Vec::new();
		for p in players.into_iter().take(128) {
			let w = p.get_world();
			if w.get_id() != id {
				continue;
			}
			let Some(dim) = dimension(&w.get_dimension()) else {
				continue;
			};
			let (x, _, z) = p.get_position();
			let (Some(x), Some(z)) = (player_chunk(x), player_chunk(z)) else {
				continue;
			};
			self.matching += 1;
			self.centers[dim] = Some((x, z));
			for dz in -self.radius..=self.radius {
				for dx in -self.radius..=self.radius {
					let k = Key {
						dim,
						x: x + dx,
						z: z + dz,
					};
					if valid(k.x, k.z)
						&& !cache.has(k)
						&& self
							.attempted
							.get(&k)
							.is_none_or(|t| self.tick.saturating_sub(*t) >= 100)
					{
						targets.push(k);
					}
				}
			}
		}
		// Explicit edits bypass the normal mapped-chunk refresh cooldown.
		let ready: Vec<_> = self
			.changed
			.iter()
			.filter(|(_, due)| **due <= self.tick)
			.map(|(k, _)| *k)
			.collect();
		for k in ready {
			if self.queue.len() >= 8192 {
				break;
			}
			if self.work.as_ref().is_some_and(|w| w.key == k) {
				continue;
			}
			self.changed.remove(&k);
			self.attempted.remove(&k);
			self.queue.retain(|v| *v != k);
			self.queue.push_front(k);
			self.live_forced.insert(k);
		}
		for k in targets {
			if self.queue.len() >= 8192 {
				break;
			}
			if !self.queue.contains(&k) && self.work.as_ref().is_none_or(|w| w.key != k) {
				self.queue.push_back(k);
			}
		}
		self.attempted
			.retain(|_, t| self.tick.saturating_sub(*t) < self.refresh.max(100) * 2);
	}
	fn report_ops(&mut self, server: &Server) {
		if self.tick % 600 != 1 {
			return;
		}
		if self.offline.is_none()
			&& self.queue.is_empty()
			&& self.changed.is_empty()
			&& self.work.is_none()
			&& self.completed == self.last_report_completed
		{
			return;
		}
		self.last_report_completed = self.completed;
		let global = self
			.offline
			.as_ref()
			.map(|j| {
				format!(
					"{}/{} regions, {} chunks, {} errors",
					j.regions_done, j.regions_total, j.rendered, j.errors
				)
			})
			.unwrap_or_else(|| "idle".into());
		let msg = format!(
			"[MinedMap] Fullrender: {global} | Live: {} queued, {} edits, {} completed | {:.1} chunks/s | TPS {:.1}",
			self.queue.len(),
			self.changed.len(),
			self.completed,
			self.rate,
			server.get_tps()
		);
		for p in server.get_all_players() {
			use pumpkin_plugin_api::permission::PermissionLevel::*;
			if matches!(p.get_permission_level(), One | Two | Three | Four) {
				p.send_system_message(pumpkin_plugin_api::text::TextComponent::text(&msg), false);
			}
		}
	}

	pub fn step(&mut self, server: &Server) {
		self.tick = self.tick.saturating_add(1);
		if self.tick == 1 {
			if let Ok(bytes) = std::fs::read(self.root.join("render-settings.json")) {
				if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) {
					if let Some(n) = v["budget"].as_u64().filter(|n| (1..=64).contains(n)) {
						self.offline_budget = n as usize;
					}
					if let Some(n) = v["ms"].as_u64().filter(|n| (1..=30).contains(n)) {
						self.offline_ms = n;
					}
					if let Some(n) = v["mintps"].as_f64().filter(|n| (10.0..=20.0).contains(n)) {
						self.mintps = n;
					}
				}
			}
		}
		if self.cache.is_none() {
			if self.tick != 1 && self.tick % 100 != 0 {
				return;
			}
			let worlds = server.get_all_worlds();
			if self.world.is_none() {
				self.world = worlds
					.iter()
					.find(|w| w.get_dimension() == "minecraft:overworld")
					.map(|w| w.get_id());
			}
			let Some(id) = self.world.as_deref() else {
				self.status = "waiting_for_world";
				return;
			};
			if !worlds.iter().any(|w| w.get_id() == id) {
				self.status = "waiting_for_world";
				return;
			}
			for w in &worlds {
				if w.get_id() != id {
					continue;
				}
				if let Some(dim) = dimension(&w.get_dimension()) {
					let p = w.get_spawn_location().pos;
					let center = (p.x.div_euclid(16), p.z.div_euclid(16));
					self.spawn_centers[dim] = Some(center);
					self.centers[dim] = Some(center);
					self.browser_spawns[dim] = Some([p.x, p.z]);
				}
			}
			match Cache::open(&self.root, id, self.nether_y, self.atlas.clone()) {
				Ok(c) => {
					match c.nether_height_marker() {
						Ok(y) => self.nether_y = y,
						Err(e) => {
							tracing::warn!("MinedMap Nether marker: {e}");
							self.status = "cache_error";
							return;
						}
					}
					self.cache = Some(c);
					self.status = "idle";
				}
				Err(e) => {
					tracing::warn!("MinedMap cache: {e}");
					self.status = "cache_error";
					return;
				}
			}
		}
		// The API is read-only here; each dimension reports its own border.
		if self.tick % 20 == 1 || self.borders.iter().all(Option::is_none) {
			for w in server.get_all_worlds() {
				if self.world.as_deref() != Some(w.get_id().as_str()) {
					continue;
				}
				if let Some(d) = dimension(&w.get_dimension()) {
					let spawn = w.get_spawn_location().pos;
					self.browser_spawns[d] = Some([spawn.x, spawn.z]);
					let border = w.get_border();
					let next = crate::border::Border::new(
						border.get_center_x(),
						border.get_center_z(),
						border.get_diameter(),
					);
					if next != self.borders[d] {
						if self.work.as_ref().is_some_and(|work| work.key.dim == d) {
							if let Some(work) = self.work.take() {
								self.live_forced.insert(work.key);
								self.queue.push_front(work.key);
							}
						}
						self.borders[d] = next;
					}
				}
			}
		}
		if self.tick % 20 == 1 {
			match crate::cache::Settings::load(&self.root) {
				Ok(v) => {
					self.settings = v;
					self.settings_error = None;
				}
				Err(e) => {
					self.settings_error = Some(e);
				}
			}
			if let Some(cache) = self.cache.as_mut() {
				cache.poll_quality();
			}
		}
		if self.tick % 1200 == 1 || (self.source_error.is_some() && self.tick % 100 == 0) {
			if let Some(world) = self.world.as_deref() {
				match crate::offline::inventory(world) {
					Ok(counts) => {
						self.source_counts = counts;
						self.source_error = None;
					}
					Err(e) => {
						self.source_error = Some(e);
					}
				}
			}
		}
		if self.restore_pending && (self.tick % 100 == 1 || self.tick % 100 == 0) {
			if let Some(world) = self.world.as_deref() {
				let result = (|| -> Result<(Job, bool), String> {
					let b = std::fs::read(self.root.join("render-job-v4.json"))
						.map_err(|e| e.to_string())?;
					let v: serde_json::Value =
						serde_json::from_slice(&b).map_err(|e| e.to_string())?;
					Ok((
						Job::restore(world, &v)?,
						v["paused"].as_bool().unwrap_or(false),
					))
				})();
				match result {
					Ok((job, paused)) => {
						self.offline = Some(job);
						self.paused = paused;
						self.restore_pending = false;
						tracing::info!("MinedMap restored offline render");
					}
					Err(e) => {
						self.status = "waiting_for_checkpoint_sources";
						tracing::warn!("MinedMap restore: {e}");
					}
				}
			}
		}
		if self.tick % 20 == 1
			&& !self.restore_pending
			&& self.offline.is_none()
			&& !self.paused
			&& self.settings.nether_height != self.nether_y
		{
			let wanted = self.settings.nether_height;
			let result = (|| -> Result<(), String> {
				let world = self.world.as_deref().ok_or("Missing world")?;
				let mut job = Job::new(world, Some(1), None)?;
				job.prioritize(self.spawn_centers);
				let cache = self.cache.as_mut().ok_or("Missing cache")?;
				cache.flush_pending()?;
				cache.clear_dim(1)?;
				if self.work.as_ref().is_some_and(|w| w.key.dim == 1) {
					self.work = None;
				}
				self.queue.retain(|k| k.dim != 1);
				self.changed.retain(|k, _| k.dim != 1);
				self.live_forced.retain(|k| k.dim != 1);
				self.attempted.retain(|k, _| k.dim != 1);
				// Persist the replacement job before committing the height marker.
				let checkpoint = job.checkpoint(world, false);
				self.atomic_json("render-job-v4.json", &checkpoint)?;
				self.cache
					.as_ref()
					.ok_or("Missing cache")?
					.set_nether_height_marker(wanted)?;
				self.nether_y = wanted;
				self.offline = Some(job);
				self.last_offline = None;
				self.rate = 0.0;
				self.rate_sample = None;
				tracing::info!("MinedMap rebuilding Nether at Y={wanted}");
				Ok(())
			})();
			if let Err(e) = result {
				self.settings_error = Some(e);
			}
		}
		if self.tick % 20 == 1 {
			self.players = crate::players::snapshot(&server, self.world.as_deref());
		}
		let tps = server.get_tps();
		let healthy = !tps.is_finite() || tps <= 0.0 || tps >= self.mintps;
		let rendering = self.offline.is_some() && !self.paused && healthy && !self.restore_pending;
		if let Some(cache) = self.cache.as_mut() {
			if !rendering {
				if let Err(e) = cache.flush_pending() {
					tracing::warn!("MinedMap base flush: {e}");
				}
			}
			if !rendering || self.tick % self.zoom_interval == 0 {
				let start = std::time::Instant::now();
				for _ in 0..4 {
					cache.zoom_step_policy(rendering);
					if start.elapsed() >= std::time::Duration::from_millis(8) {
						break;
					}
				}
			}
		}
		if self.restore_pending {
			self.status = "waiting_for_checkpoint_sources";
			return;
		}
		if self.tick % 20 == 1 {
			if let Some(j) = self.offline.as_ref() {
				let now = std::time::Instant::now();
				if let Some((prev, n)) = self.rate_sample {
					let dt = now.duration_since(prev).as_secs_f64();
					if dt > 0.0 {
						let r = j.rendered.saturating_sub(n) as f64 / dt;
						self.rate = if self.rate == 0.0 {
							r
						} else {
							self.rate * 0.7 + r * 0.3
						};
					}
				}
				self.rate_sample = Some((now, j.rendered));
			}
		}
		if !healthy && self.offline.is_some() {
			self.status = "waiting_for_tps";
			return;
		}
		if self.paused {
			self.status = "paused";
			return;
		}
		if self.tick % 100 == 1 {
			self.collect_live(&server);
		}
		self.report_ops(&server);
		// One out of four scheduler callbacks is available to the live lane;
		// all others keep processing the global job. No player-triggered pause.
		if healthy
			&& (self.offline.is_none() || self.tick % 4 == 0)
			&& (!self.queue.is_empty() || self.work.is_some())
		{
			self.live_step(&server);
			return;
		}
		if let Some(job) = self.offline.as_mut() {
			self.status = "offline_render";
			// Cap both completed units and elapsed time. One difficult chunk can
			// exceed the soft time budget; never render a whole region in one call.
			let start = std::time::Instant::now();
			let mut finished = false;
			let before = job.regions_done;
			for _ in 0..self.offline_budget {
				if job.step(
					self.cache.as_mut().expect("cache initialized"),
					&self.blocks,
					&self.biomes,
					self.nether_y,
					&self.atlas,
					&self.borders,
				) {
					finished = true;
					break;
				}
				if start.elapsed() >= std::time::Duration::from_millis(self.offline_ms) {
					break;
				}
			}
			let changed = job.regions_done != before;
			if finished {
				if let Err(e) = self
					.cache
					.as_mut()
					.expect("cache initialized")
					.flush_pending()
				{
					self.status = "cache_error";
					tracing::warn!("MinedMap final base flush: {e}");
					return;
				}
				let mut status = job.status();
				status["result"] = serde_json::json!(if job.errors == 0 {
					"complete"
				} else {
					"complete_with_errors"
				});
				tracing::info!("MinedMap offline render finished: {status}");
				let mut report = job.failure_report();
				report["status"] = status.clone();
				if let Err(e) = self.atomic_json("render-result-v4.json", &report) {
					tracing::warn!("MinedMap result persistence: {e}");
				}
				self.last_offline = Some(status);
				self.offline = None;
				self.forget_job();
				self.rate = 0.0;
				self.rate_sample = None;
				self.attempted.clear();
				self.status = "idle";
			} else if changed || self.tick % 100 == 0 {
				self.persist_job();
			}
			return;
		}
		if healthy
			&& self.online == 0
			&& self.tick % 100 == 1
			&& self.queue.is_empty()
			&& self.work.is_none()
		{
			self.refresh_queue(&server);
		}
		if healthy {
			self.live_step(&server);
		}
	}
	fn live_step(&mut self, server: &Server) {
		if self.work.is_none() {
			let key = loop {
				let Some(k) = self.queue.pop_front() else {
					self.status = "waiting_for_loaded_chunks";
					return;
				};
				if self.borders[k.dim].is_some_and(|b| !b.chunk(k)) {
					self.live_forced.remove(&k);
					continue;
				}
				let cached = self.cache.as_ref().is_some_and(|c| c.has(k));
				if self.live_forced.remove(&k)
					|| self.attempted.get(&k).is_none_or(|t| {
						self.tick.saturating_sub(*t) >= if cached { self.refresh } else { 100 }
					}) {
					break k;
				}
			};
			self.attempted.insert(key, self.tick);
			let min_y = if key.dim == 0 { -64 } else { 0 };
			let max_y = match key.dim {
				0 => 319,
				1 => self.nether_y,
				_ => 255,
			};
			self.work = Some(Work::new(key, min_y, max_y));
		}
		let Some(mut work) = self.work.take() else {
			return;
		};
		let key = work.key;
		if self.borders[key.dim].is_some_and(|b| !b.chunk(key)) {
			return;
		}
		let Some(world) = server.get_all_worlds().into_iter().find(|w| {
			self.world.as_deref() == Some(w.get_id().as_str())
				&& dimension(&w.get_dimension()) == Some(key.dim)
		}) else {
			self.status = "waiting_for_dimension";
			return;
		};
		if world.get_min_y() != work.min_y {
			self.status = "unsupported_height";
			return;
		}
		self.probes = self.probes.saturating_add(1);
		let Some(chunk) = world.get_chunk(key.x, key.z) else {
			self.misses = self.misses.saturating_add(1);
			self.status = "waiting_for_loaded_chunks";
			return;
		};
		self.status = "sampling";
		work.step(
			&chunk,
			self.budget,
			&self.blocks,
			&self.biomes,
			&mut self.names,
			self.borders[key.dim],
		);
		if work.column < 256 {
			self.work = Some(work);
			return;
		}
		let unknown = work.unknown;
		let border = self.borders[key.dim];
		match work
			.render(&self.atlas)
			.and_then(|(mut map, mut light, mut names)| {
				if let Some(b) = border {
					b.mask(key, &mut map, &mut light, &mut names);
				}
				self.cache
					.as_mut()
					.expect("cache initialized")
					.save(key, &map, &light, &names)
			}) {
			Ok(()) => {
				self.completed = self.completed.saturating_add(1);
				self.status = "ready";
				self.attempted.insert(key, self.tick);
				tracing::debug!(
					"MinedMap: rendered {} ({},{}) unknown={}",
					DIMENSIONS[key.dim],
					key.x,
					key.z,
					unknown
				);
			}
			Err(e) => {
				self.status = "render_error";
				tracing::warn!("MinedMap tile: {e}");
			}
		}
	}
}
#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn negative_coordinates() {
		assert_eq!(player_chunk(-0.1), Some(-1));
		assert_eq!(player_chunk(-16.1), Some(-2));
		assert_eq!(player_chunk(16.0), Some(1));
	}
	#[test]
	fn air_names() {
		assert!(is_air("minecraft:cave_air"));
		assert!(!is_air("minecraft:bedrock"));
	}
	#[test]
	fn nether_roof() {
		let mut gap = false;
		for n in [
			"minecraft:bedrock",
			"minecraft:netherrack",
			"minecraft:lava",
		] {
			assert!(!visible(1, &mut gap, n));
		}
		assert!(visible(1, &mut gap, "minecraft:cave_air"));
		assert!(visible(1, &mut gap, "minecraft:netherrack"));
		assert!(visible(1, &mut gap, "minecraft:lava"));
		assert!(visible(0, &mut false, "minecraft:stone"));
	}
	#[test]
	fn dimension_ids() {
		assert_eq!(dimension("minecraft:the_nether"), Some(1));
		assert_eq!(dimension("minecraft:the_end"), Some(2));
	}
}
