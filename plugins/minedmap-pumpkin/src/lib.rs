//! Read-only SDK and rendering smoke test. No world generation or sockets.
use minedmap::{plugin_config::PluginWebConfig, render::{RegionBuilder, render_map}, resource::{BlockTypes, BiomeTypes}, types::{ChunkCoords, ChunkX, ChunkZ}, world::de};
use pumpkin_plugin_api::{Context, Plugin, PluginMetadata, Server, register_plugin, scheduler::{SchedulerExt, cancel_task}};
use std::sync::{Mutex, atomic::{AtomicBool, Ordering}};

fn render_probe() -> Result<(), String> {
    let blocks = BlockTypes::default();
    let biomes = BiomeTypes::default();
    let mut builder = RegionBuilder::new(&blocks, &biomes);
    let chunk = de::Chunk {
        data_version: Some(5023),
        chunk: de::ChunkVariant::V1_18 {
            sections: vec![de::SectionV1_18 { y: 0, section: de::SectionV1_18Variant::V1_18 {
                block_states: de::BlockStatesV1_18 { palette: vec![de::BlockStatePaletteEntry::String("minecraft:stone".into())], data: None },
                biomes: de::BiomesV1_18 { palette: vec!["minecraft:plains".into()], data: None },
                block_light: None,
            }}],
            block_entities: vec![],
        },
    };
    builder.insert_chunk(ChunkCoords { x: ChunkX::new(0), z: ChunkZ::new(0) }, &chunk).map_err(|e| e.to_string())?;
    let output = builder.finish();
    let map = render_map(&output.processed, |_, _| None);
    if output.has_unknown || map.get_pixel(0, 0).0[3] != 255 || map.get_pixel(16, 0).0[3] != 0 {
        return Err("MinedMap rendering probe failed".into());
    }
    tracing::info!("MinedMap: in-memory renderer OK (512x512)");
    Ok(())
}

fn inspect_worlds(server: Server) {
    let worlds = server.get_all_worlds();
    tracing::info!("MinedMap: API returned {} world(s)", worlds.len());
    for world in worlds {
        // Metadata only; do not request chunks until get_chunk semantics are validated.
        tracing::info!("MinedMap: world={} dimension={} min_y={}", world.get_id(), world.get_dimension(), world.get_min_y());
    }
}

struct MinedMapPlugin { task: Mutex<Option<u32>> }
impl Plugin for MinedMapPlugin {
    fn new() -> Self { Self { task: Mutex::new(None) } }
    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "minedmap-pumpkin".into(), version: "0.1.0".into(),
            authors: vec!["wozt".into()], description: "MinedMap native Pumpkin renderer integration probe".into(),
            dependencies: vec![], permissions: vec![],
        }
    }
    fn on_load(&self, context: Context) -> pumpkin_plugin_api::Result<()> {
        let config = PluginWebConfig::from_env().map_err(|e| e.to_string())?;
        render_probe()?;
        tracing::info!("MinedMap: configured HTTP address {} (not bound in this build)", config.socket_addr());
        let done = AtomicBool::new(false);
        let id = context.schedule_repeating_task(20, 200, move |server| {
            if !done.swap(true, Ordering::Relaxed) { inspect_worlds(server); }
        });
        *self.task.lock().map_err(|_| "MinedMap task lock poisoned".to_owned())? = Some(id);
        Ok(())
    }
    fn on_unload(&self, _context: Context) -> pumpkin_plugin_api::Result<()> {
        if let Some(id) = self.task.lock().map_err(|_| "MinedMap task lock poisoned".to_owned())?.take() { cancel_task(id); }
        Ok(())
    }
}
register_plugin!(MinedMapPlugin);
