//! Read-only PUMP v1 region container. PCHK interpretation is a separate layer.
/// Native PCHK terrain payload decoder.
#[path = "pump_chunk.rs"]
pub mod chunk;
use std::io::{Read, Seek, SeekFrom};
use anyhow::{bail, Context, Result};

const SECTOR: u64 = 256;
const HEADER: usize = 8448;
const LIMIT: usize = 64 * 1024 * 1024;
const MAGIC: &[u8; 8] = b"PUMP\x00\x00\x00\x01";

#[derive(Debug, Clone, Copy)]
struct Entry { index: usize, start: u64, len: usize }

/// Coordinates are local to the region; payload is decompressed but not interpreted.
pub struct PumpRegion<R> {
    reader: R,
    /// Region X coordinate.
    pub x: i32,
    /// Region Z coordinate.
    pub z: i32,
    entries: Vec<Entry>,
    lookup: [u16; 1024],
}

impl<R: Read + Seek> PumpRegion<R> {
    /// Open and validate a region reader.
    pub fn new(mut reader: R) -> Result<Self> {
        let size = reader.seek(SeekFrom::End(0))?;
        reader.seek(SeekFrom::Start(0))?;
        let mut header = [0u8; HEADER];
        reader.read_exact(&mut header).context("Truncated Pump header")?;
        if &header[..8] != MAGIC { bail!("Unsupported Pump region signature/version"); }
        let x = i32::from_be_bytes(header[8..12].try_into()?);
        let z = i32::from_be_bytes(header[12..16].try_into()?);
        let mut entries = Vec::new();
        for (index, record) in header[256..].chunks_exact(8).enumerate() {
            let offset = u32::from_be_bytes(record[..4].try_into()?) as u64;
            let len = u32::from_be_bytes(record[4..].try_into()?) as usize;
            if offset == 0 && len == 0 { continue; }
            let start = offset * SECTOR;
            if start < HEADER as u64 || len < 12 || len > LIMIT + 1024*1024 || start + len as u64 > size {
                bail!("Invalid Pump table entry {index}: offset={offset}, length={len}");
            }
            entries.push(Entry { index, start, len });
        }
        entries.sort_by_key(|e| e.start);
        for pair in entries.windows(2) {
            if pair[0].start + (pair[0].len as u64).div_ceil(SECTOR)*SECTOR > pair[1].start {
                bail!("Overlapping Pump chunk sectors");
            }
        }
        let mut lookup = [u16::MAX; 1024];
        for (i, entry) in entries.iter().enumerate() { lookup[entry.index] = i as u16; }
        Ok(Self { reader, x, z, entries, lookup })
    }

    /// Number of populated chunk records.
    pub fn chunk_count(&self) -> usize { self.entries.len() }

    /// Iterate over populated slots in their on-disk order.
    pub fn chunk_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.entries.iter().map(|entry| entry.index)
    }

    /// Read and validate a single populated slot, without decoding other chunks.
    pub fn read_raw_chunk(&mut self, index: usize) -> Result<Option<Vec<u8>>> {
        let pos = *self.lookup.get(index).context("Pump slot outside region")?;
        if pos == u16::MAX { return Ok(None); }
        let entry = self.entries[pos as usize];
        self.read_entry(entry).map(Some)
    }

    fn read_entry(&mut self, entry: Entry) -> Result<Vec<u8>> {
        self.reader.seek(SeekFrom::Start(entry.start))?;
        let mut record = vec![0u8; entry.len];
        self.reader.read_exact(&mut record)?;
        let len = u32::from_be_bytes(record[..4].try_into()?) as usize;
        let checksum = u64::from_be_bytes(record[4..12].try_into()?);
        if len > LIMIT { bail!("Pump chunk {} exceeds decompression limit", entry.index); }
        #[cfg(not(target_arch = "wasm32"))]
        let decoder = zstd::stream::read::Decoder::new(&record[12..])?;
        #[cfg(target_arch = "wasm32")]
        let decoder = ruzstd::decoding::StreamingDecoder::new(&record[12..])
            .map_err(|e| anyhow::anyhow!("Pump Zstandard header: {e:?}"))?;
        let mut payload = Vec::with_capacity(len.min(1024*1024));
        decoder.take(len as u64 + 1).read_to_end(&mut payload)?;
        if payload.len() != len || xxhash_rust::xxh64::xxh64(&payload, 0) != checksum {
            bail!("Pump chunk {} checksum or length mismatch", entry.index);
        }
        Ok(payload)
    }

    /// Visit each verified, decompressed chunk payload.
    pub fn foreach_raw_chunk(mut self, mut f: impl FnMut(usize, &[u8]) -> Result<()>) -> Result<()> {
        for i in 0..self.entries.len() {
            let entry = self.entries[i];
            let payload = self.read_entry(entry)?;
            f(entry.index, &payload)?;
        }
        Ok(())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn fixture() -> Vec<u8> {
        let payload = b"PCHK\x01test payload";
        let mut record = Vec::new();
        record.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        record.extend_from_slice(&xxhash_rust::xxh64::xxh64(payload, 0).to_be_bytes());
        record.extend(zstd::stream::encode_all(&payload[..], 1).unwrap());
        let mut region = vec![0u8; HEADER];
        region[..8].copy_from_slice(MAGIC);
        region[8..12].copy_from_slice(&(-2i32).to_be_bytes());
        region[12..16].copy_from_slice(&3i32.to_be_bytes());
        let pos = 256 + 37*8;
        region[pos..pos+4].copy_from_slice(&33u32.to_be_bytes());
        region[pos+4..pos+8].copy_from_slice(&(record.len() as u32).to_be_bytes());
        region.extend(record);
        region
    }
    #[test]
    fn roundtrip() {
        let region = PumpRegion::new(Cursor::new(fixture())).unwrap();
        assert_eq!((region.x, region.z, region.chunk_count()), (-2, 3, 1));
        let mut count = 0;
        region.foreach_raw_chunk(|i, bytes| {
            assert_eq!(i, 37);
            assert_eq!(bytes, b"PCHK\x01test payload");
            count += 1;
            Ok(())
        }).unwrap();
        assert_eq!(count, 1);
    }
    #[test]
    fn random_access() {
        let mut region = PumpRegion::new(Cursor::new(fixture())).unwrap();
        assert_eq!(region.chunk_indices().collect::<Vec<_>>(), vec![37]);
        assert_eq!(region.read_raw_chunk(37).unwrap().as_deref(), Some(b"PCHK\x01test payload".as_slice()));
        assert!(region.read_raw_chunk(38).unwrap().is_none());
        assert!(region.read_raw_chunk(1024).is_err());
    }
    #[test]
    fn rejects_bad_checksum() {
        let mut data = fixture(); data[HEADER+4] ^= 1;
        assert!(PumpRegion::new(Cursor::new(data)).unwrap().foreach_raw_chunk(|_,_| Ok(())).is_err());
    }
    #[test]
    fn rejects_truncated_record() {
        let mut data = fixture(); data.pop();
        assert!(PumpRegion::new(Cursor::new(data)).is_err());
    }
    #[test]
    fn rejects_bad_magic() {
        let mut data = fixture(); data[0] = 0;
        assert!(PumpRegion::new(Cursor::new(data)).is_err());
    }
}
