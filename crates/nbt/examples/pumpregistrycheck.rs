//! Check numeric registry coverage in native PCHK payloads, without modifying regions.
use std::{collections::HashSet, fs::{self, File}, path::PathBuf};
use anyhow::{Context, Result, ensure};
use minedmap_nbt::region::pump::{PumpRegion, chunk::PumpChunk};
fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let registry = fs::read_to_string(args.next().context("usage: pumpregistrycheck REGISTRY REGION...")?)?;
    let mut lines = registry.lines();
    let head: Vec<_> = lines.next().context("Empty registry")?.split('\t').collect();
    ensure!(head.len()==4 && head[..3]==["PUMP_REGISTRY","1","5023"], "Unsupported registry header");
    let mut blocks=HashSet::<u16>::new(); let mut biomes=HashSet::<u8>::new();
    for line in lines {
        let fields: Vec<_>=line.split('\t').collect();
        match fields.as_slice() {
            ["S", id, name, _] => { ensure!(name.contains(':') && blocks.insert(id.parse()?), "Invalid or duplicate block state: {line}"); },
            ["B", id, name] => { ensure!(name.contains(':') && biomes.insert(id.parse()?), "Invalid or duplicate biome: {line}"); },
            _ => anyhow::bail!("Invalid registry line: {line}"),
        }
    }
    ensure!(blocks.contains(&0) && !biomes.is_empty(), "Incomplete registry");
    let mut used_blocks=[false; 65536]; let mut used_biomes=[false; 256];
    let (mut native,mut nbt,mut errors,mut regions)=(0u64,0u64,0u64,0u64);
    for arg in args {
        let path=PathBuf::from(arg); regions+=1;
        let result=(|| -> Result<()> {
            let region=PumpRegion::new(File::open(&path)?)?;
            let (rx,rz)=(region.x,region.z);
            region.foreach_raw_chunk(|index,bytes| {
                if bytes.first()==Some(&10) {
                    let _: fastnbt::Value=fastnbt::from_bytes(bytes)?;
                    nbt+=1; return Ok(());
                }
                let x=rx.checked_mul(32).and_then(|v|v.checked_add((index%32) as i32)).context("X overflow")?;
                let z=rz.checked_mul(32).and_then(|v|v.checked_add((index/32) as i32)).context("Z overflow")?;
                let chunk=PumpChunk::decode_compact(bytes,x,z).with_context(||format!("chunk {index}"))?;
                ensure!(chunk.data_version==5023,"Unsupported data version {}",chunk.data_version);
                native+=1;
                for section in chunk.sections {
                    for &id in section.blocks.stored_ids() { used_blocks[id as usize] = true; }
                    for &id in section.biomes.stored_ids() { used_biomes[id as usize] = true; }
                }
                Ok(())
            })
        })();
        if let Err(e)=result { errors+=1; eprintln!("ERROR {}: {e:#}",path.display()); }
        if regions % 32 == 0 { eprintln!("progress: regions={regions} PCHK={native} NBT={nbt} errors={errors}"); }
    }
    let used_blocks: Vec<u16> = used_blocks.iter().enumerate().filter_map(|(id,&used)| used.then_some(id as u16)).collect();
    let used_biomes: Vec<u8> = used_biomes.iter().enumerate().filter_map(|(id,&used)| used.then_some(id as u8)).collect();
    let missing_blocks: Vec<_>=used_blocks.iter().filter(|id|!blocks.contains(*id)).collect();
    let missing_biomes: Vec<_>=used_biomes.iter().filter(|id|!biomes.contains(*id)).collect();
    println!("registry commit={} regions={regions} PCHK={native} NBT={nbt} errors={errors} used_states={} used_biomes={} missing_states={missing_blocks:?} missing_biomes={missing_biomes:?}",head[3],used_blocks.len(),used_biomes.len());
    ensure!(native>0 && errors==0 && missing_blocks.is_empty() && missing_biomes.is_empty(),"Registry coverage check failed");
    Ok(())
}
