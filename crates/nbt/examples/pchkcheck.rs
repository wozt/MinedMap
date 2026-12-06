//! Validate native PCHK payloads in one or more regions.
use std::{fs::File, path::PathBuf};
use anyhow::{Context, Result, ensure};
use minedmap_nbt::region::pump::{PumpRegion, chunk::PumpChunk};
fn main() -> Result<()> {
    let mut total=0usize;
    let mut sections=0usize;
    for arg in std::env::args_os().skip(1) {
        let path=PathBuf::from(arg);
        let region=PumpRegion::new(File::open(&path)?)?;
        let (rx,rz)=(region.x,region.z);
        let mut count=0usize;
        let mut versions=std::collections::BTreeSet::new();
        region.foreach_raw_chunk(|index, bytes| {
            let x=rx.checked_mul(32).and_then(|v| v.checked_add((index%32) as i32)).context("X overflow")?;
            let z=rz.checked_mul(32).and_then(|v| v.checked_add((index/32) as i32)).context("Z overflow")?;
            let c=PumpChunk::decode(bytes,x,z).with_context(|| format!("{} chunk {index}",path.display()))?;
            count+=1; sections+=c.sections.len(); versions.insert(c.data_version); Ok(())
        })?;
        total+=count;
        println!("{}: chunks={count} data_versions={versions:?}",path.display());
    }
    ensure!(total>0,"No chunks decoded; pass nonempty Pump regions");
    println!("verified: chunks={total} sections={sections}"); Ok(())
}
