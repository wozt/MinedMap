//! Inspect a Pump region without writing to it.
use std::{fs::File, path::PathBuf};
use anyhow::{Context, Result};
use minedmap_nbt::region::pump::PumpRegion;
fn main() -> Result<()> {
    let path = PathBuf::from(std::env::args_os().nth(1).context("usage: pumpdump REGION.pump")?);
    let region = PumpRegion::new(File::open(&path)?)?;
    println!("region=({}, {}) chunks={}", region.x, region.z, region.chunk_count());
    let mut native = 0;
    let mut other = 0;
    region.foreach_raw_chunk(|index, bytes| {
        if bytes.starts_with(b"PCHK") { native += 1; } else { other += 1; }
        println!("index={index} bytes={} prefix={:02x?}", bytes.len(), &bytes[..bytes.len().min(5)]);
        Ok(())
    })?;
    println!("verified: PCHK={native} other={other}");
    Ok(())
}
