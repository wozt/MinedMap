//! Validate mixed Pump payloads without modifying the world.
use std::{fs::File, path::PathBuf};
use anyhow::{Context, Result, ensure};
use minedmap_nbt::region::pump::{PumpRegion, chunk::PumpChunk};
fn main() -> Result<()> {
    let mut total=0usize;
    let mut failures=0usize;
    let mut files=0usize;
    let mut native=0usize;
    let mut nbt=0usize;
    let mut sections=0usize;
    for arg in std::env::args_os().skip(1) {
        let path=PathBuf::from(arg);
        files+=1;
        let result=(|| -> Result<()> {
            let region=PumpRegion::new(File::open(&path)?)?;
            let (rx,rz)=(region.x,region.z);
            let mut versions=std::collections::BTreeSet::new();
            region.foreach_raw_chunk(|index, bytes| {
                let result=(|| -> Result<()> {
                    let x=rx.checked_mul(32).and_then(|v| v.checked_add((index%32) as i32)).context("X overflow")?;
                    let z=rz.checked_mul(32).and_then(|v| v.checked_add((index/32) as i32)).context("Z overflow")?;
                    if bytes.starts_with(b"PCHK") {
                        let c=PumpChunk::decode(bytes,x,z)?;
                        sections+=c.sections.len(); versions.insert(c.data_version); native+=1;
                    } else if bytes.first()==Some(&10) {
                        let root: fastnbt::Value=fastnbt::from_bytes(bytes).context("Invalid preserved NBT")?;
                        ensure!(matches!(root,fastnbt::Value::Compound(_)),"Expected NBT compound");
                        nbt+=1;
                    } else {
                        anyhow::bail!("Unknown payload prefix {:02x?}", &bytes[..bytes.len().min(12)]);
                    }
                    total+=1; Ok(())
                })();
                if let Err(e)=result { failures+=1; eprintln!("ERROR {} chunk {index}: {e:#}",path.display()); }
                Ok(())
            })?;
            println!("{}: PCHK data_versions={versions:?}",path.display());
            Ok(())
        })();
        if let Err(e)=result { failures+=1; eprintln!("ERROR {} region: {e:#}",path.display()); }
    }
    println!("verified: regions={files} chunks={total} PCHK={native} NBT={nbt} sections={sections} errors={failures}");
    ensure!(files>0 && total>0 && failures==0,"Audit incomplete or failed");
    Ok(())
}
