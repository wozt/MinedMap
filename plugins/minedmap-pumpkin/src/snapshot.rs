//! Single loaded vanilla overworld chunk, captured incrementally without forcing loads.
use std::{collections::HashMap, io::Cursor};
use fastnbt::{ByteArray, LongArray};
use image::{DynamicImage, ImageFormat};
use minedmap::{render::{RegionBuilder, render_map}, resource::{BlockTypes, BiomeTypes}, types::{ChunkCoords, ChunkX, ChunkZ}, world::de};
use pumpkin_plugin_api::{Server, common::BlockPos};

const MIN_Y: i32 = -64;
const SECTIONS: usize = 24;
const CELLS: usize = SECTIONS * 4096;

pub struct Preview { pub map: Vec<u8>, pub light: Vec<u8>, pub unknown: bool }

pub struct Capture {
    pub x: i32, pub z: i32, pub budget: usize,
    pub progress: usize, pub status: &'static str,
    pub preview: Option<Preview>,
    states: Vec<u16>, light: Vec<i8>, biomes: Vec<String>, names: HashMap<u16, String>,
    retry: u8,
}
fn env_int<T: std::str::FromStr>(name: &str, default: T) -> Result<T,String> {
    match std::env::var(name) {
        Ok(v) => v.trim().parse().map_err(|_| format!("Invalid {name}")),
        Err(std::env::VarError::NotPresent) => Ok(default),
        Err(e) => Err(format!("{name}: {e}")),
    }
}
fn biome_name(debug: &str) -> String {
    let raw = debug.rsplit("::").next().unwrap_or(debug).trim_end_matches("()");
    let mut name = String::from("minecraft:");
    for (i,c) in raw.chars().enumerate() {
        if c.is_ascii_uppercase() && i != 0 { name.push('_'); }
        name.push(c.to_ascii_lowercase());
    }
    name
}
fn pack<T: Clone + Eq + std::hash::Hash>(values: &[T], minimum: usize) -> (Vec<T>, Option<LongArray>) {
    let mut palette = Vec::new();
    let mut lookup = HashMap::new();
    let indices: Vec<usize> = values.iter().map(|value| *lookup.entry(value).or_insert_with(|| {
        let i = palette.len(); palette.push(value.clone()); i
    })).collect();
    if palette.len() == 1 { return (palette, None); }
    let bits = ((usize::BITS - (palette.len()-1).leading_zeros()) as usize).max(minimum);
    let per = 64 / bits;
    let mut words = vec![0i64; values.len().div_ceil(per)];
    for (i, index) in indices.into_iter().enumerate() { words[i/per] |= (index as i64) << ((i%per)*bits); }
    (palette, Some(LongArray::new(words)))
}
fn png(image: DynamicImage) -> Result<Vec<u8>, String> {
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}
impl Capture {
    pub fn from_env() -> Result<Self,String> {
        let x = env_int("MINEDMAP_CHUNK_X", 0i32)?;
        let z = env_int("MINEDMAP_CHUNK_Z", 0i32)?;
        let budget = env_int("MINEDMAP_SCAN_BUDGET", 64usize)?;
        if !(1..=128).contains(&budget) { return Err("MINEDMAP_SCAN_BUDGET must be 1..128".into()); }
        if x.unsigned_abs() > 1_875_000 || z.unsigned_abs() > 1_875_000 { return Err("Chunk coordinates outside vanilla world bounds".into()); }
        Ok(Self { x, z, budget, progress: 0, status: "waiting_for_loaded_chunk", preview: None,
            states: vec![0; CELLS], light: vec![0; CELLS/2], biomes: vec![String::new(); SECTIONS*64], names: HashMap::new(), retry: 0 })
    }
    pub fn total(&self) -> usize { CELLS }
    fn reset(&mut self) {
        self.progress = 0;
        self.names.clear(); self.light.fill(0); self.biomes.fill(String::new());
    }
    pub fn step(&mut self, server: Server) {
        if self.preview.is_some() || self.status == "render_error" || self.status == "unsupported_height" { return; }
        if self.retry > 0 { self.retry -= 1; return; }
        let Some(world) = server.get_all_worlds().into_iter().find(|w| w.get_dimension() == "minecraft:overworld") else {
            self.retry = 19; self.status = "waiting_for_overworld"; return;
        };
        if world.get_min_y() != MIN_Y { self.status = "unsupported_height"; return; }
        let Some(chunk) = world.get_chunk(self.x, self.z) else {
            self.reset(); self.retry = 19; self.status = "waiting_for_loaded_chunk"; return;
        };
        self.status = "sampling";
        let end = (self.progress + self.budget).min(CELLS);
        for i in self.progress..end {
            let y = MIN_Y + (i / 256) as i32;
            let z = ((i / 16) % 16) as i32;
            let x = (i % 16) as i32;
            let id = chunk.get_block_state_id(BlockPos { x, y, z });
            if let std::collections::hash_map::Entry::Vacant(slot) = self.names.entry(id) {
                slot.insert(chunk.get_block_state(BlockPos { x, y, z }).block_name);
            }
            self.states[i] = id;
            let l = chunk.get_block_light(BlockPos { x, y, z }).min(15);
            if i%2 == 0 { self.light[i/2] = l as i8; }
            else { self.light[i/2] = ((self.light[i/2] as u8) | (l << 4)) as i8; }
            if x%4 == 0 && z%4 == 0 && y.rem_euclid(4) == 0 {
                let index = (i/4096)*64 + ((y-MIN_Y).rem_euclid(16)/4) as usize*16 + (z/4) as usize*4 + (x/4) as usize;
                self.biomes[index] = biome_name(&format!("{:?}", chunk.get_biome(BlockPos { x, y, z })));
            }
        }
        self.progress = end;
        if end == CELLS {
            match self.render() {
                Ok(preview) => {
                    tracing::info!("MinedMap: rendered real overworld chunk ({}, {}) unknown={}",self.x,self.z,preview.unknown);
                    self.preview = Some(preview); self.status = "ready";
                }
                Err(err) => { tracing::warn!("MinedMap snapshot render: {err}"); self.status = "render_error"; }
            }
        }
    }
    fn render(&self) -> Result<Preview,String> {
        let mut sections = Vec::with_capacity(SECTIONS);
        for i in 0..SECTIONS {
            let (ids, data) = pack(&self.states[i*4096..(i+1)*4096], 4);
            let palette = ids.into_iter().map(|id| self.names.get(&id).cloned().map(de::BlockStatePaletteEntry::String).ok_or_else(|| format!("Unknown captured ID {id}"))).collect::<Result<Vec<_>,_>>()?;
            let (biome_palette, biome_data) = pack(&self.biomes[i*64..(i+1)*64], 1);
            if biome_palette.iter().any(|b| b.is_empty()) { return Err("Incomplete biome capture".into()); }
            sections.push(de::SectionV1_18 { y: MIN_Y/16+i as i32, section: de::SectionV1_18Variant::V1_18 {
                block_states: de::BlockStatesV1_18 { palette, data },
                biomes: de::BiomesV1_18 { palette: biome_palette, data: biome_data },
                block_light: Some(ByteArray::new(self.light[i*2048..(i+1)*2048].to_vec())),
            }});
        }
        let data = de::Chunk { data_version: Some(5023), chunk: de::ChunkVariant::V1_18 { sections, block_entities: vec![] } };
        let blocks = BlockTypes::default(); let biomes = BiomeTypes::default();
        let mut builder = RegionBuilder::new(&blocks, &biomes);
        let lx = self.x.rem_euclid(32) as usize; let lz = self.z.rem_euclid(32) as usize;
        builder.insert_chunk(ChunkCoords { x: ChunkX::new(lx), z: ChunkZ::new(lz) }, &data).map_err(|e| e.to_string())?;
        let out = builder.finish();
        let map = render_map(&out.processed, |_,_| None);
        let (px,pz) = (lx as u32*16,lz as u32*16);
        Ok(Preview {
            map: png(DynamicImage::ImageRgba8(image::imageops::crop_imm(&map,px,pz,16,16).to_image()))?,
            light: png(DynamicImage::ImageLumaA8(image::imageops::crop_imm(&out.lightmap,px,pz,16,16).to_image()))?,
            unknown: out.has_unknown,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn biome_names() { assert_eq!(biome_name("Biome::DarkForest"),"minecraft:dark_forest"); assert_eq!(biome_name("Plains"),"minecraft:plains"); }
    #[test] fn aligned_pack() {
        let v: Vec<u16>=(0..4096).map(|i|(i%19) as u16).collect();
        let (p,d)=pack(&v,4);let d=d.unwrap();
        for (i,value) in v.iter().enumerate() { assert_eq!(p[((d[i/12] as u64 >> ((i%12)*5))&31) as usize],*value); }
    }
}
