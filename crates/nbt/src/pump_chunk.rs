//! Read-only decoder for Pumpkin PCHK version 1 terrain payloads.
use std::io::Cursor;
use anyhow::{bail, ensure, Result};

/// Decoded chunk, with numeric Pumpkin registry identifiers.
#[derive(Debug)]
pub struct PumpChunk {
    /// Minecraft data version.
    pub data_version: i32,
    /// Absolute chunk X.
    pub x: i32,
    /// Absolute chunk Z.
    pub z: i32,
    /// Lowest block Y.
    pub min_y: i32,
    /// Generation status (0 through 9).
    pub status: u8,
    /// Light and optional-field flags.
    pub flags: u8,
    /// Inhabited time in ticks.
    pub inhabited_time: u64,
    /// Surface, motion blocking, motion blocking without leaves.
    pub heightmaps: [Option<Vec<u64>>; 3],
    /// Sections in ascending Y order.
    pub sections: Vec<PumpSection>,
    /// Raw unnamed NBT block entities.
    pub block_entities: Vec<Vec<u8>>,
    /// Raw optional custom NBT.
    pub custom: Option<Vec<u8>>,
    /// Raw optional preserved root NBT.
    pub preserved: Option<Vec<u8>>,
}
/// One section, with arrays in Y,Z,X order.
#[derive(Debug)]
pub struct PumpSection {
    /// Block state IDs (4096 entries).
    pub blocks: Vec<u16>,
    /// Biome IDs (64 entries).
    pub biomes: Vec<u8>,
    /// Optional packed block light.
    pub block_light: Option<Vec<u8>>,
    /// Optional packed sky light.
    pub sky_light: Option<Vec<u8>>,
}
struct Reader<'a>(Cursor<&'a [u8]>);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let p = self.0.position() as usize;
        let end = p.checked_add(n).ok_or_else(|| anyhow::anyhow!("PCHK offset overflow"))?;
        let bytes = self.0.get_ref().get(p..end).ok_or_else(|| anyhow::anyhow!("Truncated PCHK at {p}, need {n} bytes"))?;
        self.0.set_position(end as u64);
        Ok(bytes)
    }
    fn u8(&mut self) -> Result<u8> { Ok(self.take(1)?[0]) }
    fn u16(&mut self) -> Result<u16> { Ok(u16::from_be_bytes(self.take(2)?.try_into()?)) }
    fn u32(&mut self) -> Result<u32> { Ok(u32::from_be_bytes(self.take(4)?.try_into()?)) }
    fn i32(&mut self) -> Result<i32> { Ok(i32::from_be_bytes(self.take(4)?.try_into()?)) }
    fn u64(&mut self) -> Result<u64> { Ok(u64::from_be_bytes(self.take(8)?.try_into()?)) }
    fn blob(&mut self) -> Result<Vec<u8>> { let n = self.u32()? as usize; Ok(self.take(n)?.to_vec()) }
    fn blocks(&mut self) -> Result<Vec<u16>> {
        match self.u8()? {
            0 => Ok(vec![self.u16()?; 4096]),
            1 => {
                let n = self.u16()? as usize;
                ensure!((1..=256).contains(&n), "Invalid block palette size {n}");
                let mut ids = Vec::with_capacity(n);
                for _ in 0..n { ids.push(self.u16()?); self.u16()?; }
                self.take(4096)?.iter().map(|&i| ids.get(i as usize).copied().ok_or_else(|| anyhow::anyhow!("Invalid block palette index {i}"))).collect()
            }
            2 => (0..4096).map(|_| self.u16()).collect(),
            m => bail!("Unknown block palette mode {m}"),
        }
    }
    fn biomes(&mut self) -> Result<Vec<u8>> {
        match self.u8()? {
            0 => Ok(vec![self.u8()?; 64]),
            1 => {
                let n = self.u8()? as usize;
                ensure!((1..=64).contains(&n), "Invalid biome palette size {n}");
                let mut ids = Vec::with_capacity(n);
                for _ in 0..n { ids.push(self.u8()?); self.u16()?; }
                let dense = self.take(64)?.to_vec();
                ensure!(dense.iter().all(|id| ids.contains(id)), "Unknown dense biome ID");
                Ok(dense)
            }
            m => bail!("Unknown biome palette mode {m}"),
        }
    }
}
impl PumpChunk {
    /// Decode a PCHK payload, validating bounds and expected coordinates.
    pub fn decode(bytes: &[u8], expected_x: i32, expected_z: i32) -> Result<Self> {
        ensure!(bytes.len() <= 64 * 1024 * 1024, "PCHK too large");
        let mut r = Reader(Cursor::new(bytes));
        ensure!(r.take(4)? == b"PCHK", "Invalid PCHK magic");
        ensure!(r.u8()? == 1, "Unsupported PCHK version");
        let data_version = r.i32()?;
        let x = r.i32()?; let z = r.i32()?; let min_y = r.i32()?;
        ensure!((x,z) == (expected_x,expected_z), "PCHK coordinates mismatch: {x},{z} expected {expected_x},{expected_z}");
        let status = r.u8()?; let flags = r.u8()?;
        ensure!(status <= 9 && flags & !0x3f == 0, "Unsupported PCHK status/flags");
        let inhabited_time = r.u64()?;
        let mut heightmaps = [None, None, None];
        for (i, hm) in heightmaps.iter_mut().enumerate() {
            if flags & (2 << i) != 0 { *hm = Some((0..37).map(|_| r.u64()).collect::<Result<Vec<_>>>()?); }
        }
        let n = r.u16()? as usize;
        ensure!(n <= 256, "Too many PCHK sections");
        let mut sections = Vec::with_capacity(n);
        for _ in 0..n {
            let blocks = r.blocks()?; let biomes = r.biomes()?;
            let lf = r.u8()?;
            ensure!(lf & !3 == 0, "Unknown section light flags");
            let block_light = if lf & 1 != 0 { Some(r.take(2048)?.to_vec()) } else { None };
            let sky_light = if lf & 2 != 0 { Some(r.take(2048)?.to_vec()) } else { None };
            sections.push(PumpSection { blocks, biomes, block_light, sky_light });
        }
        for _ in 0..2 {
            let n = r.u32()? as usize;
            ensure!(n <= 65536, "Too many scheduled ticks");
            r.take(n * 16)?;
        }
        let n = r.u32()? as usize;
        ensure!(n <= 65536, "Too many block entities");
        let mut block_entities = Vec::with_capacity(n);
        for _ in 0..n { block_entities.push(r.blob()?); }
        let custom = if flags & 16 != 0 { Some(r.blob()?) } else { None };
        let preserved = if flags & 32 != 0 { Some(r.blob()?) } else { None };
        ensure!(r.0.position() as usize == bytes.len(), "Unexpected trailing PCHK bytes");
        Ok(Self { data_version,x,z,min_y,status,flags,inhabited_time,heightmaps,sections,block_entities,custom,preserved })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn header(n: u16) -> Vec<u8> {
        let mut b = b"PCHK\x01".to_vec();
        for v in [5000i32,-3,7,-64] { b.extend(v.to_be_bytes()); }
        b.extend([9,0]); b.extend(0u64.to_be_bytes()); b.extend(n.to_be_bytes()); b
    }
    fn tail(b: &mut Vec<u8>) { b.extend([0;12]); }
    #[test] fn homogeneous() {
        let mut b=header(1); b.extend([0,0,42,0,7,0]); tail(&mut b);
        let c=PumpChunk::decode(&b,-3,7).unwrap();
        assert_eq!(c.sections[0].blocks,vec![42;4096]); assert_eq!(c.sections[0].biomes,vec![7;64]);
    }
    #[test] fn indexed_and_biome_dense() {
        let mut b=header(1); b.extend([1,0,2,0,12,15,255,0,23,0,1]);
        let mut idx=vec![0;4096]; idx[17]=1; b.extend(idx);
        b.extend([1,2,3,0,63,8,0,1]); let mut bio=vec![3;64]; bio[5]=8; b.extend(bio);
        b.push(0); tail(&mut b); let c=PumpChunk::decode(&b,-3,7).unwrap();
        assert_eq!(c.sections[0].blocks[17],23); assert_eq!(c.sections[0].biomes[5],8);
        b[43]=255; assert!(PumpChunk::decode(&b,-3,7).is_err());
    }
    #[test] fn dense_with_light() {
        let mut b=header(1); b.push(2); for i in 0..4096u16 { b.extend(i.to_be_bytes()); }
        b.extend([0,2,3]); b.extend(vec![0xab;2048]); b.extend(vec![0xcd;2048]); tail(&mut b);
        let c=PumpChunk::decode(&b,-3,7).unwrap(); assert_eq!(c.sections[0].blocks[4095],4095);
        assert_eq!(c.sections[0].sky_light.as_ref().unwrap()[0],0xcd);
    }
    #[test] fn rejects_truncated_and_wrong_coords() {
        let mut b=header(1); b.extend([0,0,42,0,7,0]); tail(&mut b);
        assert!(PumpChunk::decode(&b,0,0).is_err());
        for n in 0..b.len() { assert!(PumpChunk::decode(&b[..n],-3,7).is_err()); }
        b.push(0); assert!(PumpChunk::decode(&b,-3,7).is_err());
    }
}
