//! The [RegionProcessor] and related functions

use std::{
	ffi::OsStr,
	path::{Path, PathBuf},
	sync::mpsc,
	time::SystemTime,
};

use anyhow::{Context, Result};
use enum_map::{Enum, EnumMap};
use indexmap::IndexSet;
use minedmap_resource::Biome;
use rayon::prelude::*;
use tracing::{debug, info, warn};

use super::common::*;
use crate::{
	io::{fs, storage},
	resource,
	types::*,
	world::{self, layer},
};

/// Parses a filename in the format r.X.Z.mca into the contained X and Z values
fn parse_region_filename(file_name: &OsStr) -> Option<TileCoords> {
	let parts: Vec<_> = file_name.to_str()?.split('.').collect();
	let &["r", x, z, "mca" | "pump"] = parts.as_slice() else {
		return None;
	};

	Some(TileCoords {
		x: x.parse().ok()?,
		z: z.parse().ok()?,
	})
}

/// Builds an iterator over the regions of input Minecraft save data
fn region_iterator(region_dir: &Path) -> Result<impl Iterator<Item = TileCoords>> {
	Ok(region_dir
		.read_dir()
		.with_context(|| format!("Failed to read directory {}", region_dir.display()))?
		.filter_map(|entry| entry.ok())
		.filter(|entry| {
			(|| {
				// We are only interested in regular files
				let file_type = entry.file_type().ok()?;
				if !file_type.is_file() {
					return None;
				}

				let metadata = entry.metadata().ok()?;
				if metadata.len() == 0 {
					return None;
				}
				Some(())
			})()
			.is_some()
		})
		.filter_map(|entry| parse_region_filename(&entry.file_name())))
}

/// Determines whether the given directory contains any Minecraft region files
pub fn has_regions(region_dir: &Path) -> bool {
	let Ok(mut iter) = region_iterator(region_dir) else {
		return false;
	};
	iter.next().is_some()
}

/// [RegionProcessor::process_region] return values
#[derive(Debug, Clone, Copy, PartialEq, Eq, Enum)]
enum RegionProcessorStatus {
	/// Region was processed
	Ok,
	/// Region was processed, unknown blocks or biomes were encountered
	OkWithUnknown,
	/// Region was unchanged and skipped
	Skipped,
	/// Reading the region failed, previous processed data is reused
	ErrorOk,
	/// Reading the region failed, no previous data available
	ErrorMissing,
}

/// Data of a region being processed by a [SingleRegionProcessor]
#[derive(Debug)]
struct SingleRegionData {
	/// [IndexSet] of biomes used by the processed region
	biome_list: IndexSet<Biome>,
	/// Processed region chunk intermediate data
	chunks: ChunkArray<Option<Box<ProcessedChunk>>>,
	/// Lightmap intermediate data
	lightmap: image::GrayAlphaImage,
	/// Processed entity intermediate data
	entities: ProcessedEntities,
	/// True if any unknown block or biome types were encountered during processing
	has_unknown: bool,
}

impl Default for SingleRegionData {
	fn default() -> Self {
		/// Width/height of the region data
		const N: u32 = (BLOCKS_PER_CHUNK * CHUNKS_PER_REGION) as u32;

		let lightmap = image::GrayAlphaImage::new(N, N);
		Self {
			biome_list: Default::default(),
			chunks: Default::default(),
			lightmap,
			entities: Default::default(),
			has_unknown: false,
		}
	}
}

/// Detect common concurrent modifications and atomic file replacement.
#[derive(Debug, PartialEq, Eq)]
struct InputStamp {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

impl InputStamp {
    fn read(path: &Path) -> Result<Self> {
        let meta = std::fs::metadata(path)?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            len: meta.len(), modified: meta.modified()?,
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
        })
    }
}

/// Handles processing for a single region
struct SingleRegionProcessor<'a> {
	/// Numeric registry for Pump inputs.
	pump_registry: Option<&'a super::pump_adapter::PumpRegistry>,
	/// Registry of known block types
	block_types: &'a resource::BlockTypes,
	/// Registry of known biome types
	biome_types: &'a resource::BiomeTypes,
	/// Coordinates of the region this instance is processing
	coords: TileCoords,
	/// Input region filename
	input_path: PathBuf,
	/// Processed region data output filename
	output_path: PathBuf,
	/// Lightmap output filename
	lightmap_path: PathBuf,
	/// Processed entity output filename
	entities_path: PathBuf,
	/// Identity of the Pump input at the beginning of processing.
	pump_stamp: Option<InputStamp>,
	/// Timestamp of last modification of input file
	input_timestamp: SystemTime,
	/// Timestamp of last modification of processed region output file (if valid)
	output_timestamp: Option<SystemTime>,
	/// Timestamp of last modification of lightmap output file (if valid)
	lightmap_timestamp: Option<SystemTime>,
	/// Timestamp of last modification of entity list output file (if valid)
	entities_timestamp: Option<SystemTime>,
	/// True if processed region output file needs to be updated
	output_needed: bool,
	/// True if lightmap output file needs to be updated
	lightmap_needed: bool,
	/// True if entity output file needs to be updated
	entities_needed: bool,
	/// Format of generated map tiles
	image_format: image::ImageFormat,
}

impl<'a> SingleRegionProcessor<'a> {
	/// Initializes a [SingleRegionProcessor]
	fn new(processor: &'a RegionProcessor<'a>, coords: TileCoords) -> Result<Self> {
		let input_path = processor.config.region_path(coords);
		let pump_stamp = if input_path.extension() == Some(OsStr::new("pump")) {
			Some(InputStamp::read(&input_path)?)
		} else { None };
		let mut input_timestamp = match &pump_stamp {
			Some(stamp) => stamp.modified,
			None => fs::modified_timestamp(&input_path)?,
		};
		if input_path.extension() == Some(OsStr::new("pump")) {
			anyhow::ensure!(!input_path.with_extension("mca").is_file(), "Both Anvil and Pump exist for {:?}; remove ambiguity before rendering", coords);
			let registry_path = processor.config.pump_registry.as_ref().context("Pump input requires --pump-registry PATH")?;
			input_timestamp = input_timestamp.max(fs::modified_timestamp(registry_path)?);
		}

		let output_path = processor.config.processed_path(coords);
		let output_timestamp = fs::read_timestamp(&output_path, REGION_FILE_META_VERSION);

		let lightmap_path = processor.config.tile_path(TileKind::Lightmap, 0, coords);
		let lightmap_timestamp = fs::read_timestamp(&lightmap_path, LIGHTMAP_FILE_META_VERSION);

		let entities_path = processor.config.entities_path(0, coords);
		let entities_timestamp = fs::read_timestamp(&entities_path, ENTITIES_FILE_META_VERSION);

		let output_needed = Some(input_timestamp) > output_timestamp;
		let lightmap_needed = Some(input_timestamp) > lightmap_timestamp;
		let entities_needed = Some(input_timestamp) > entities_timestamp;

		Ok(SingleRegionProcessor {
			pump_registry: processor.pump_registry.as_ref(),
			block_types: &processor.block_types,
			biome_types: &processor.biome_types,
			coords,
			input_path,
			output_path,
			lightmap_path,
			entities_path,
			pump_stamp,
			input_timestamp,
			output_timestamp,
			lightmap_timestamp,
			entities_timestamp,
			output_needed,
			lightmap_needed,
			entities_needed,
			image_format: processor.config.tile_image_format(),
		})
	}

	/// Renders a lightmap subtile from chunk block light data
	fn render_chunk_lightmap(
		block_light: Box<world::layer::BlockLightArray>,
	) -> image::GrayAlphaImage {
		/// Width/height of generated chunk lightmap
		const N: u32 = BLOCKS_PER_CHUNK as u32;

		image::GrayAlphaImage::from_fn(N, N, |x, z| {
			let v: f32 = block_light[LayerBlockCoords {
				x: BlockX::new(x),
				z: BlockZ::new(z),
			}]
			.into();
			image::LumaA([0, (192.0 * (1.0 - v / 15.0)) as u8])
		})
	}

	/// Saves processed region data
	///
	/// The timestamp is the time of the last modification of the input region data.
	fn save_region(&self, processed_region: &ProcessedRegion) -> Result<()> {
		if !self.output_needed {
			return Ok(());
		}

		storage::write_file(
			&self.output_path,
			processed_region,
			storage::Format::Postcard,
			REGION_FILE_META_VERSION,
			self.input_timestamp,
		)
	}

	/// Saves a lightmap tile
	///
	/// The timestamp is the time of the last modification of the input region data.
	fn save_lightmap(&self, lightmap: &image::GrayAlphaImage) -> Result<()> {
		if !self.lightmap_needed {
			return Ok(());
		}

		fs::create_with_timestamp(
			&self.lightmap_path,
			LIGHTMAP_FILE_META_VERSION,
			self.input_timestamp,
			|file| {
				lightmap
					.write_to(file, self.image_format)
					.context("Failed to save image")
			},
		)
	}

	/// Saves processed entity data
	///
	/// The timestamp is the time of the last modification of the input region data.
	fn save_entities(&self, entities: &mut ProcessedEntities) -> Result<()> {
		if !self.entities_needed {
			return Ok(());
		}

		entities.block_entities.sort_unstable();

		storage::write_file(
			&self.entities_path,
			entities,
			storage::Format::Json,
			ENTITIES_FILE_META_VERSION,
			self.input_timestamp,
		)
	}

	/// Processes a single chunk
	fn process_chunk(
		&self,
		data: &mut SingleRegionData,
		chunk_coords: ChunkCoords,
		chunk_data: world::de::Chunk,
	) -> Result<()> {
		let (chunk, has_unknown) =
			world::chunk::Chunk::new(&chunk_data, self.block_types, self.biome_types)
				.with_context(|| format!("Failed to decode chunk {chunk_coords:?}"))?;
		data.has_unknown |= has_unknown;

		if (self.output_needed || self.lightmap_needed)
			&& let Some(layer::LayerData {
				blocks,
				biomes,
				block_light,
				depths,
			}) = world::layer::top_layer(&mut data.biome_list, &chunk)
				.with_context(|| format!("Failed to process chunk {chunk_coords:?}"))?
		{
			if self.output_needed {
				data.chunks[chunk_coords] = Some(Box::new(ProcessedChunk {
					blocks,
					biomes,
					depths,
				}));
			}

			if self.lightmap_needed {
				let chunk_lightmap = Self::render_chunk_lightmap(block_light);
				overlay_chunk(&mut data.lightmap, &chunk_lightmap, chunk_coords);
			}
		}

		if self.entities_needed {
			let mut block_entities = chunk.block_entities().with_context(|| {
				format!("Failed to process block entities for chunk {chunk_coords:?}")
			})?;
			data.entities.block_entities.append(&mut block_entities);
		}

		Ok(())
	}

	/// Processes the chunks of the region
	fn process_chunks(&self, data: &mut SingleRegionData) -> Result<()> {
		if self.input_path.extension() == Some(OsStr::new("pump")) {
			let registry = self.pump_registry.context("Missing Pump registry")?;
			let region = crate::nbt::region::pump::PumpRegion::new(std::fs::File::open(&self.input_path)?)?;
			anyhow::ensure!((region.x, region.z) == (self.coords.x, self.coords.z), "Pump region coordinates mismatch");
			let (rx, rz) = (region.x, region.z);
			return region.foreach_raw_chunk(|index, bytes| {
				let (lx, lz) = (index % 32, index / 32);
				let x = rx.checked_mul(32).and_then(|v| v.checked_add(lx as i32)).context("Chunk X overflow")?;
				let z = rz.checked_mul(32).and_then(|v| v.checked_add(lz as i32)).context("Chunk Z overflow")?;
				let chunk = if bytes.starts_with(b"PCHK") {
					registry.decode(bytes, x, z)?
				} else {
					fastnbt::from_bytes::<world::de::Chunk>(bytes).context("Invalid preserved NBT chunk")?
				};
				self.process_chunk(data, ChunkCoords { x: ChunkX::new(lx), z: ChunkZ::new(lz) }, chunk)
			});
		}
		crate::nbt::region::from_file(&self.input_path)?.foreach_chunk(
			|chunk_coords, chunk_data| self.process_chunk(data, chunk_coords, chunk_data),
		)
	}

	/// Processes the region
	fn run(&self) -> Result<RegionProcessorStatus> {
		if !self.output_needed && !self.lightmap_needed && !self.entities_needed {
			debug!(
				"Skipping unchanged region r.{}.{}",
				self.coords.x, self.coords.z
			);
			return Ok(RegionProcessorStatus::Skipped);
		}

		debug!(
			"Processing region r.{}.{}",
			self.coords.x, self.coords.z
		);

		let mut data = SingleRegionData::default();

		let result = self.process_chunks(&mut data).and_then(|()| {
			if let Some(before) = &self.pump_stamp {
				anyhow::ensure!(&InputStamp::read(&self.input_path)? == before,
					"Pump region changed during read: {}", self.input_path.display());
			}
			Ok(())
		});
		if let Err(err) = result {
			if self.output_timestamp.is_some()
				&& self.lightmap_timestamp.is_some()
				&& self.entities_timestamp.is_some()
			{
				warn!(
					"Failed to process region {:?}, using old data: {:?}",
					self.coords, err
				);
				return Ok(RegionProcessorStatus::ErrorOk);
			} else {
				warn!(
					"Failed to process region {:?}, no old data available: {:?}",
					self.coords, err
				);
				return Ok(RegionProcessorStatus::ErrorMissing);
			}
		}

		let processed_region = ProcessedRegion {
			biome_list: data.biome_list.into_iter().collect(),
			chunks: data.chunks,
		};

		self.save_region(&processed_region)?;
		self.save_lightmap(&data.lightmap)?;
		self.save_entities(&mut data.entities)?;

		Ok(if data.has_unknown {
			RegionProcessorStatus::OkWithUnknown
		} else {
			RegionProcessorStatus::Ok
		})
	}
}

/// Type with methods for processing the regions of a Minecraft save directory
///
/// The RegionProcessor builds lightmap tiles as well as processed region data
/// consumed by subsequent generation steps.
pub struct RegionProcessor<'a> {
	/// Optional registry for native Pump input.
	pump_registry: Option<super::pump_adapter::PumpRegistry>,
	/// Registry of known block types
	block_types: resource::BlockTypes,
	/// Registry of known biome types
	biome_types: resource::BiomeTypes,
	/// Common MinedMap configuration from command line
	config: &'a Config,
}

impl<'a> RegionProcessor<'a> {
	/// Constructs a new RegionProcessor
	pub fn new(config: &'a Config) -> Result<Self> {
		let pump_registry = config.pump_registry.as_deref().map(super::pump_adapter::PumpRegistry::load).transpose()?;
		Ok(RegionProcessor {
			pump_registry,
			block_types: resource::BlockTypes::default(),
			biome_types: resource::BiomeTypes::default(),
			config,
		})
	}

	/// Generates a list of all regions of the input Minecraft save data
	fn collect_regions(&self) -> Result<Vec<TileCoords>> {
		Ok(region_iterator(&self.config.region_dir)?.collect::<std::collections::BTreeSet<_>>().into_iter().collect())
	}

	/// Processes a single region file
	fn process_region(&self, coords: TileCoords) -> Result<RegionProcessorStatus> {
		SingleRegionProcessor::new(self, coords)?.run()
	}

	/// Iterates over all region files of a Minecraft save directory
	///
	/// Returns a list of the coordinates of all processed regions
	pub fn run(self) -> Result<Vec<TileCoords>> {
		use RegionProcessorStatus as Status;

		fs::create_dir_all(&self.config.processed_dir)?;
		fs::create_dir_all(&self.config.tile_dir(TileKind::Lightmap, 0))?;
		fs::create_dir_all(&self.config.entities_dir(0))?;

		info!("Processing region files...");

		let (region_send, region_recv) = mpsc::channel();
		let (status_send, status_recv) = mpsc::channel();

		self.collect_regions()?.par_iter().try_for_each(|&coords| {
			let ret = self
				.process_region(coords)
				.with_context(|| format!("Failed to process region {coords:?}"))?;

			if ret != Status::ErrorMissing {
				region_send.send(coords).unwrap();
			}

			status_send.send(ret).unwrap();

			anyhow::Ok(())
		})?;

		drop(region_send);
		let mut regions: Vec<_> = region_recv.into_iter().collect();

		drop(status_send);

		let mut status = EnumMap::<_, usize>::default();
		for ret in status_recv {
			status[ret] += 1;
		}

		info!(
			"Processed region files ({} processed, {} unchanged, {} errors)",
			status[Status::Ok] + status[Status::OkWithUnknown],
			status[Status::Skipped],
			status[Status::ErrorOk] + status[Status::ErrorMissing],
		);

		if status[Status::OkWithUnknown] > 0 {
			warn!("Unknown block or biome types found during processing");
			eprint!(concat!(
				"\n",
				"  If you're encountering this issue with an unmodified Minecraft version supported by MinedMap,\n",
				"  please file a bug report including the output with the --verbose flag.\n",
				"\n",
			));
		}

		anyhow::ensure!(status[Status::ErrorOk] + status[Status::ErrorMissing] == 0,
			"Incomplete region pass; retry before rendering tiles");

		// Sort regions in a zig-zag pattern to optimize cache usage
		regions.sort_unstable_by_key(|&TileCoords { x, z }| (x, if x % 2 == 0 { z } else { -z }));

		Ok(regions)
	}
}
