//! Link and exercise the portable renderer on a native or WASI target.
//! This executable is a probe, not a Pumpkin plugin or HTTP server.

use anyhow::{Result, ensure};
use minedmap::{
    plugin_config::PluginWebConfig,
    render::{RegionBuilder, render_map},
    resource::{BlockTypes, BiomeTypes},
    types::{ChunkCoords, ChunkX, ChunkZ},
    world::de,
};

fn main() -> Result<()> {
    let config = PluginWebConfig::from_env()?;
    let blocks = BlockTypes::default();
    let biomes = BiomeTypes::default();
    let mut builder = RegionBuilder::new(&blocks, &biomes);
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
    builder.insert_chunk(ChunkCoords { x: ChunkX::new(0), z: ChunkZ::new(0) }, &chunk)?;
    let region = builder.finish();
    ensure!(!region.has_unknown, "Unknown resource in fixture");
    let map = render_map(&region.processed, |_, _| None);
    ensure!(map.dimensions() == (512, 512) && map.get_pixel(0, 0).0[3] == 255, "Unexpected fixture image");
    let mut png = std::io::Cursor::new(Vec::new());
    map.write_to(&mut png, image::ImageFormat::Png)?;
    ensure!(png.get_ref().starts_with(b"\x89PNG\r\n\x1a\n"), "Invalid PNG signature");
    println!("render_probe: OK 512x512 PNG={} bytes; configured listen={} (not bound)", png.get_ref().len(), config.socket_addr());
    Ok(())
}
