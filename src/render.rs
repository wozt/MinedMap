//! Portable, in-memory terrain rendering shared by the CLI and future plugins.
//!
//! This module does not open files, spawn threads, or use a network socket.
//! A caller supplies decoded chunks and, optionally, neighbouring regions.

use anyhow::{Context, Result, ensure};
use indexmap::IndexSet;
use serde::{Deserialize, Serialize};
use crate::{
    region_group::RegionGroup,
    resource::{Biome, BiomeTypes, BlockTypes, Colorf, block_color, needs_biome},
    types::*,
    util::coord_offset,
    world::{self, block_entity::BlockEntity, layer},
};

/// Data structure for storing chunk data between processing and rendering steps
#[derive(Debug, Serialize, Deserialize)]
pub struct ProcessedChunk {
	/// Block type data
	pub blocks: Box<layer::BlockArray>,
	/// Biome data
	pub biomes: Box<layer::BiomeArray>,
	/// Block height/depth data
	pub depths: Box<layer::DepthArray>,
}

/// Data structure for storing region data between processing and rendering steps
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ProcessedRegion {
	/// List of biomes used in the region
	///
	/// Indexed by [ProcessedChunk] biome data
	pub biome_list: Vec<Biome>,
	/// Processed chunk data
	pub chunks: ChunkArray<Option<Box<ProcessedChunk>>>,
}

/// Data structure for storing entity data between processing and collection steps
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ProcessedEntities {
	/// List of block entities
	pub block_entities: Vec<BlockEntity>,
}

/// Copies a chunk image into a region tile
pub fn overlay_chunk<I, J>(image: &mut I, chunk: &J, coords: ChunkCoords)
where
	I: image::GenericImage,
	J: image::GenericImageView<Pixel = I::Pixel>,
{
	image::imageops::overlay(
		image,
		chunk,
		coords.x.0 as i64 * BLOCKS_PER_CHUNK as i64,
		coords.z.0 as i64 * BLOCKS_PER_CHUNK as i64,
	);
}

/// Returns the index of the biome at a block coordinate
///
/// The passed chunk and block coordinates relative to the center of the
/// region group is offset by *dx* and *dz*.
///
/// The returned tuple contains the relative region coordinates the offset coordinate
/// ends up in (in the range -1..1) and the index in that region's biome list.
fn biome_at(
	region_group: &RegionGroup<&ProcessedRegion>,
	chunk: ChunkCoords,
	block: LayerBlockCoords,
	dx: i32,
	dz: i32,
) -> Option<(i8, i8, u16)> {
	let (region_x, chunk_x, block_x) = coord_offset(chunk.x, block.x, dx);
	let (region_z, chunk_z, block_z) = coord_offset(chunk.z, block.z, dz);
	let chunk = ChunkCoords {
		x: chunk_x,
		z: chunk_z,
	};
	let block = LayerBlockCoords {
		x: block_x,
		z: block_z,
	};
	let region = region_group.get(region_x, region_z)?;
	Some((
		region_x,
		region_z,
		region.chunks[chunk].as_ref()?.biomes[block]?.get() - 1,
	))
}

/// Computes the color of a tile pixel
fn block_color_at(
	region_group: &RegionGroup<&ProcessedRegion>,
	chunk: &ProcessedChunk,
	chunk_coords: ChunkCoords,
	block_coords: LayerBlockCoords,
) -> Option<Colorf> {
	/// Helper for keys in the weight table
	///
	/// Hashing the value as a single u32 is more efficient than hashing
	/// the tuple elements separately.
	fn biome_key((dx, dz, index): (i8, i8, u16)) -> u32 {
		(dx as u8 as u32) | ((dz as u8 as u32) << 8) | ((index as u32) << 16)
	}

	/// One quadrant of the kernel used to smooth biome edges
	///
	/// The kernel is mirrored in X und Z direction to build the full 5x5
	/// smoothing kernel.
	const SMOOTH: [[f32; 3]; 3] = [[41.0, 26.0, 7.0], [26.0, 16.0, 4.0], [7.0, 4.0, 1.0]];
	/// Maximum X coordinate offset to take into account for biome smoothing
	const X: isize = SMOOTH[0].len() as isize - 1;
	/// Maximum Z coordinate offset to take into account for biome smoothing
	const Z: isize = SMOOTH.len() as isize - 1;

	let block = chunk.blocks[block_coords]?;
	let depth = chunk.depths[block_coords]?;

	if !needs_biome(block) {
		return Some(block_color(block, None, depth.0 as f32));
	}

	let mut weights = rustc_hash::FxHashMap::<u32, ((i8, i8, u16), f32)>::default();
	for dz in -Z..=Z {
		for dx in -X..=X {
			let w = SMOOTH[dz.unsigned_abs()][dx.unsigned_abs()];
			if w == 0.0 {
				continue;
			}

			let Some(biome) = biome_at(
				region_group,
				chunk_coords,
				block_coords,
				dx as i32,
				dz as i32,
			) else {
				continue;
			};

			let value = weights.entry(biome_key(biome)).or_default();
			value.0 = biome;
			value.1 += w;
		}
	}

	if weights.is_empty() {
		return None;
	}

	let mut color = Colorf::ZERO;
	let mut total = 0.0;

	for ((region_x, region_z, index), w) in weights.into_values() {
		let region = region_group.get(region_x, region_z)?;
		let biome = region.biome_list.get(usize::from(index))?;

		total += w;
		color += w * block_color(block, Some(biome), depth.0 as f32);
	}

	Some(color / total)
}

/// Renders a chunk subtile into a region tile image
fn render_chunk(
	image: &mut image::RgbaImage,
	region_group: &RegionGroup<&ProcessedRegion>,
	chunk: &ProcessedChunk,
	chunk_coords: ChunkCoords,
) {
	/// Width/height of a chunk subtile
	const N: u32 = BLOCKS_PER_CHUNK as u32;

	let chunk_image = image::RgbaImage::from_fn(N, N, |x, z| {
		let block_coords = LayerBlockCoords {
			x: BlockX::new(x),
			z: BlockZ::new(z),
		};
		let color = block_color_at(region_group, chunk, chunk_coords, block_coords);
		image::Rgba(
			color
				.map(|c| [c[0] as u8, c[1] as u8, c[2] as u8, 255])
				.unwrap_or_default(),
		)
	});
	overlay_chunk(image, &chunk_image, chunk_coords);
}

/// Renders a region tile image
fn render_region(image: &mut image::RgbaImage, region_group: &RegionGroup<&ProcessedRegion>) {
	for (coords, chunk) in region_group.center().chunks.iter() {
		let Some(chunk) = chunk else {
			continue;
		};

		render_chunk(image, region_group, chunk, coords);
	}
}

/// Renders a lightmap subtile from chunk block light data
pub fn render_chunk_lightmap(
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

/// Render a 512x512 region tile using the existing MinedMap colour algorithm.
///
/// `neighbour` receives offsets in -1..=1. The centre is always `centre`.
/// Supply adjacent processed regions when available for exact biome blending
/// at tile boundaries. Missing neighbours are treated as absent, as in the CLI.
pub fn render_map<'a>(
    centre: &'a ProcessedRegion,
    neighbour: impl Fn(i8, i8) -> Option<&'a ProcessedRegion>,
) -> image::RgbaImage {
    let group = RegionGroup::new(|x, z| {
        if (x, z) == (0, 0) { Some(centre) } else { neighbour(x, z) }
    });
    const N: u32 = (BLOCKS_PER_CHUNK * CHUNKS_PER_REGION) as u32;
    let mut image = image::RgbaImage::new(N, N);
    render_region(&mut image, &group);
    image
}

/// Render one 16x16 chunk without allocating a whole 512x512 region image.
/// Uses the same block colour algorithm as `render_map` and no external I/O.
/// Missing neighbouring regions are treated as absent.
pub fn render_map_chunk(centre: &ProcessedRegion, coords: ChunkCoords) -> image::RgbaImage {
    let Some(chunk) = centre.chunks[coords].as_ref() else { return image::RgbaImage::new(16, 16); };
    let group = RegionGroup::new(|x, z| if (x,z)==(0,0) { Some(centre) } else { None });
    image::RgbaImage::from_fn(16,16,|x,z| {
        let at = LayerBlockCoords { x: BlockX::new(x), z: BlockZ::new(z) };
        image::Rgba(block_color_at(&group, chunk, coords, at).map(|c| [c[0] as u8,c[1] as u8,c[2] as u8,255]).unwrap_or_default())
    })
}

/// Results of processing a region, before map-colour blending with neighbours.
#[derive(Debug)]
pub struct RegionOutput {
    /// Intermediate terrain data for the shared map renderer.
    pub processed: ProcessedRegion,
    /// Illumination tile, independent of neighbouring regions.
    pub lightmap: image::GrayAlphaImage,
    /// Processed block entities, including signs.
    pub entities: ProcessedEntities,
    /// True if the existing MinedMap registries could not resolve a block or biome.
    pub has_unknown: bool,
}

/// Incremental builder for one region's intermediate data.
///
/// Feed each available chunk once; then call `finish`. Do not reuse the builder
/// after an insertion error. The caller chooses its own scheduling and storage.
pub struct RegionBuilder<'a> {
    block_types: &'a BlockTypes,
    biome_types: &'a BiomeTypes,
    biome_list: IndexSet<Biome>,
    processed: ProcessedRegion,
    lightmap: image::GrayAlphaImage,
    entities: ProcessedEntities,
    seen: ChunkArray<bool>,
    has_unknown: bool,
}

impl<'a> RegionBuilder<'a> {
    /// Create an empty region using caller-owned resource registries.
    pub fn new(block_types: &'a BlockTypes, biome_types: &'a BiomeTypes) -> Self {
        const N: u32 = (BLOCKS_PER_CHUNK * CHUNKS_PER_REGION) as u32;
        Self {
            block_types, biome_types, biome_list: IndexSet::new(),
            processed: ProcessedRegion::default(),
            lightmap: image::GrayAlphaImage::new(N, N),
            entities: ProcessedEntities::default(), seen: ChunkArray::default(),
            has_unknown: false,
        }
    }

    /// Process a decoded chunk at coordinates local to this region (0..32).
    pub fn insert_chunk(&mut self, coords: ChunkCoords, data: &world::de::Chunk) -> Result<()> {
        ensure!(!self.seen[coords], "Duplicate chunk {coords:?}");
        let (chunk, unknown) = world::chunk::Chunk::new(data, self.block_types, self.biome_types)
            .with_context(|| format!("Failed to decode chunk {coords:?}"))?;
        let entities = chunk.block_entities()?;
        if let Some(layer::LayerData { blocks, biomes, block_light, depths }) =
            layer::top_layer(&mut self.biome_list, &chunk)?
        {
            self.processed.chunks[coords] = Some(Box::new(ProcessedChunk { blocks, biomes, depths }));
            let light = render_chunk_lightmap(block_light);
            overlay_chunk(&mut self.lightmap, &light, coords);
        }
        self.entities.block_entities.extend(entities);
        self.has_unknown |= unknown;
        self.seen[coords] = true;
        Ok(())
    }

    /// Finalize the region. The caller can cache it or render it with its neighbours.
    pub fn finish(mut self) -> RegionOutput {
        self.processed.biome_list = self.biome_list.into_iter().collect();
        self.entities.block_entities.sort_unstable();
        RegionOutput {
            processed: self.processed, lightmap: self.lightmap,
            entities: self.entities, has_unknown: self.has_unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::de;

    #[test]
    fn portable_region_renders_only_inserted_chunk() {
        let blocks = BlockTypes::default();
        let biomes = BiomeTypes::default();
        let mut builder = RegionBuilder::new(&blocks, &biomes);
        let coords = ChunkCoords { x: ChunkX::new(1), z: ChunkZ::new(2) };
        let chunk = de::Chunk {
            data_version: Some(5023),
            chunk: de::ChunkVariant::V1_18 {
                sections: vec![de::SectionV1_18 { y: 0, section: de::SectionV1_18Variant::V1_18 {
                    block_states: de::BlockStatesV1_18 {
                        palette: vec![de::BlockStatePaletteEntry::String("minecraft:stone".to_owned())], data: None,
                    },
                    biomes: de::BiomesV1_18 { palette: vec!["minecraft:plains".to_owned()], data: None },
                    block_light: None,
                }}],
                block_entities: vec![],
            },
        };
        builder.insert_chunk(coords, &chunk).unwrap();
        assert!(builder.insert_chunk(coords, &chunk).is_err());
        let output = builder.finish();
        assert!(!output.has_unknown);
        let map = render_map(&output.processed, |_, _| None);
        assert_eq!(map.dimensions(), (512, 512));
        assert_eq!(map.get_pixel(16, 32).0[3], 255);
        assert_eq!(map.get_pixel(31, 47).0[3], 255);
        assert_eq!(map.get_pixel(15, 32).0[3], 0);
        assert_eq!(map.get_pixel(32, 32).0[3], 0);
        let small = render_map_chunk(&output.processed, coords);
        assert_eq!(small, image::imageops::crop_imm(&map, 16, 32, 16, 16).to_image());
        assert_eq!(output.lightmap.dimensions(), (512, 512));
        assert!(output.entities.block_entities.is_empty());
    }
}
