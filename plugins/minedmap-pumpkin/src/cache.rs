//! Region-packed, bounded, append-only tile cache. Each .mmr covers 32x32 chunks.
//! A record is independently compressed; a partial tail is never published.
use std::{collections::{BTreeMap,BTreeSet,VecDeque}, fs, io::{self, Read, Write, Seek, SeekFrom, BufReader,Cursor}, path::{Path,PathBuf}};
use flate2::{read::ZlibDecoder,write::ZlibEncoder,Compression};
use xxhash_rust::xxh64::xxh64;
pub const DIMENSIONS:[&str;3]=["overworld","the_nether","the_end"];
const MAGIC:&[u8;8]=b"MMREG002";
const HEADER:u32=14;
const MAX_RECORD:usize=65536;
const MAX_PNG:usize=65536;
const MAX_GRID:usize=32768;
const MAX_RAW:usize=8+2*MAX_PNG+MAX_GRID;
const MAX_ARCHIVE:u32=128*1024*1024;
const MAX_REGIONS:usize=65536;
const MAX_LEGACY:usize=65536;
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord,Hash)]
pub struct Key {pub dim:usize,pub x:i32,pub z:i32}
impl Key {
    pub fn new(dim:&str,x:&str,z:&str)->Option<Self>{let dim=DIMENSIONS.iter().position(|v|*v==dim)?;let x=x.parse::<i32>().ok()?;let z=z.parse::<i32>().ok()?;if x.unsigned_abs()>1_875_000||z.unsigned_abs()>1_875_000{return None;}Some(Self{dim,x,z})}
    fn region(self)->RegionKey{RegionKey{dim:self.dim,x:self.x.div_euclid(32),z:self.z.div_euclid(32)}}
    fn slot(self)->usize{(self.z.rem_euclid(32)*32+self.x.rem_euclid(32)) as usize}
}
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
struct RegionKey{dim:usize,x:i32,z:i32}
impl RegionKey{
    fn chunk(self,slot:usize)->Key{Key{dim:self.dim,x:self.x*32+(slot%32) as i32,z:self.z*32+(slot/32) as i32}}
    fn from_filename(dim:usize,name:&str)->Option<Self>{let stem=name.strip_suffix(".mmr")?;let (x,z)=stem.split_once('_')?;let (x,z)=(x.parse::<i32>().ok()?,z.parse::<i32>().ok()?);if x.unsigned_abs()>58594||z.unsigned_abs()>58594{return None;}Some(Self{dim,x,z})}
}
#[derive(Clone,Copy,Default)]
struct Entry{offset:u32,len:u32,revision:u32}
struct RegionInfo{entries:Box<[Entry;1024]>,end:u32,live:u32,count:usize,revision:u32}
impl RegionInfo{
    fn empty()->Self{Self{entries:Box::new([Entry::default();1024]),end:8,live:0,count:0,revision:0}}
    fn put(&mut self,slot:usize,entry:Entry){let old=self.entries[slot];if old.offset==0{self.count+=1;}else{self.live-=HEADER+old.len;}self.live+=HEADER+entry.len;self.entries[slot]=entry;self.revision=self.revision.max(entry.revision);}
    fn scan(path:&Path)->Result<Self,String>{
        let file=fs::File::open(path).map_err(err)?;let size=file.metadata().map_err(err)?.len();if size<8||size>u64::from(MAX_ARCHIVE){return Err(format!("Invalid region archive size: {}",path.display()));}
        let mut reader=BufReader::new(file);let mut magic=[0;8];reader.read_exact(&mut magic).map_err(err)?;if &magic!=MAGIC{return Err(format!("Unknown region archive: {}",path.display()));}
        let mut info=Self::empty();
        while u64::from(info.end)+u64::from(HEADER)<=size{
            let mut h=[0;HEADER as usize];reader.read_exact(&mut h).map_err(err)?;let slot=u16::from_be_bytes([h[0],h[1]]) as usize;let len=u32::from_be_bytes(h[2..6].try_into().unwrap());
            if slot>=1024||len==0||len as usize>MAX_RECORD||u64::from(info.end)+u64::from(HEADER)+u64::from(len)>size{break;}
            info.put(slot,Entry{offset:info.end,len,revision:1});info.end+=HEADER+len;reader.seek_relative(i64::from(len)).map_err(err)?;
        }
        if u64::from(info.end)!=size{tracing::warn!("MinedMap: ignoring incomplete region-cache tail {}",path.display());}
        Ok(info)
    }
}
fn err(e:impl std::fmt::Display)->String{e.to_string()}
fn record(slot:usize,bytes:&[u8])->Vec<u8>{let mut out=Vec::with_capacity(HEADER as usize+bytes.len());out.extend_from_slice(&(slot as u16).to_be_bytes());out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());out.extend_from_slice(&xxh64(bytes,0).to_be_bytes());out.extend_from_slice(bytes);out}
fn read_record(file:&mut fs::File,slot:usize,e:Entry)->Result<Vec<u8>,String>{
    if e.offset==0||e.len==0||e.len as usize>MAX_RECORD{return Err("Missing cache record".into());}
    file.seek(SeekFrom::Start(u64::from(e.offset))).map_err(err)?;let mut h=[0;HEADER as usize];file.read_exact(&mut h).map_err(err)?;
    if u16::from_be_bytes([h[0],h[1]]) as usize!=slot||u32::from_be_bytes(h[2..6].try_into().unwrap())!=e.len{return Err("Invalid cache record header".into());}
    let mut bytes=vec![0;e.len as usize];file.read_exact(&mut bytes).map_err(err)?;if xxh64(&bytes,0)!=u64::from_be_bytes(h[6..14].try_into().unwrap()){return Err("Cache record checksum mismatch".into());}Ok(bytes)
}
fn encode(map:&[u8],light:&[u8],biomes:&[String])->Result<Vec<u8>,String>{
    if map.len()>MAX_PNG||light.len()>MAX_PNG||biomes.len()!=256{return Err("Invalid tile sizes".into());}
    let grid=serde_json::to_vec(biomes).map_err(err)?;if grid.len()>MAX_GRID{return Err("Oversize biome grid".into());}
    let mut out=ZlibEncoder::new(Vec::new(),Compression::fast());out.write_all(&(map.len() as u32).to_be_bytes()).map_err(err)?;out.write_all(&(light.len() as u32).to_be_bytes()).map_err(err)?;out.write_all(map).map_err(err)?;out.write_all(light).map_err(err)?;out.write_all(&grid).map_err(err)?;let bytes=out.finish().map_err(err)?;if bytes.len()>MAX_RECORD{return Err("Oversize compressed tile".into());}Ok(bytes)
}
fn decode(bytes:&[u8])->Result<Vec<u8>,String>{let mut raw=Vec::new();ZlibDecoder::new(bytes).take((MAX_RAW+1) as u64).read_to_end(&mut raw).map_err(err)?;if raw.len()>MAX_RAW{return Err("Oversize decoded cache tile".into());}Ok(raw)}
fn split(raw:&[u8])->Option<(&[u8],&[u8],&[u8])>{let a=u32::from_be_bytes(raw.get(0..4)?.try_into().ok()?) as usize;let b=u32::from_be_bytes(raw.get(4..8)?.try_into().ok()?) as usize;if a>MAX_PNG||b>MAX_PNG||raw.len()<8+a+b||raw.len()>8+a+b+MAX_GRID{return None;}let map=raw.get(8..8+a)?;let light=raw.get(8+a..8+a+b)?;if !map.starts_with(b"\x89PNG\r\n\x1a\n")||!light.starts_with(b"\x89PNG\r\n\x1a\n"){return None;}Some((map,light,&raw[8+a+b..]))}

const MAX_PREVIEWS:usize=8;
const MAX_PREVIEW_QUEUE:usize=32;
struct PreviewWork{key:RegionKey,revision:u32,next:usize,map:image::RgbaImage,light:image::GrayAlphaImage}
struct Preview{revision:u32,used:u64,map:Vec<u8>,light:Vec<u8>}
fn png_bytes(image:image::DynamicImage)->Result<Vec<u8>,String>{let mut out=Cursor::new(Vec::new());image.write_to(&mut out,image::ImageFormat::Png).map_err(err)?;Ok(out.into_inner())}
fn small_png(data:&[u8])->Option<image::DynamicImage>{
    if data.get(12..16)!=Some(b"IHDR".as_slice()){return None;}
    let size=data.get(16..24)?;if size!=[0,0,0,16,0,0,0,16] && size!=[0,0,0,64,0,0,0,64]{return None;}
    image::load_from_memory_with_format(data,image::ImageFormat::Png).ok()
}
pub struct Cache{root:PathBuf,regions:BTreeMap<RegionKey,RegionInfo>,legacy:BTreeSet<Key>,revision:u32,
    previews:BTreeMap<RegionKey,Preview>,preview_queue:VecDeque<RegionKey>,preview_work:Option<PreviewWork>,use_seq:u64,scale:u32}
impl Cache{
    pub fn open(root:&Path,world:&str,nether_y:i32)->Result<Self,String>{
        if world.len()>100{return Err("World ID too long".into());}let encoded:String=world.as_bytes().iter().map(|b|format!("{b:02x}")).collect();let root=root.join(format!("tiles-v1-n{nether_y}")).join(encoded);
        let mut cache=Self{root,regions:BTreeMap::new(),legacy:BTreeSet::new(),revision:1,previews:BTreeMap::new(),preview_queue:VecDeque::new(),preview_work:None,use_seq:0,scale:1};
        for (dim,name) in DIMENSIONS.iter().enumerate(){let dir=cache.root.join(name);fs::create_dir_all(&dir).map_err(err)?;for entry in fs::read_dir(&dir).map_err(err)?{let entry=entry.map_err(err)?;if !entry.file_type().map_err(err)?.is_file(){continue;}let name=entry.file_name();let Some(name)=name.to_str() else{continue;};
            if let Some(key)=RegionKey::from_filename(dim,name){if cache.regions.len()>=MAX_REGIONS{return Err("Region archive limit exceeded".into());}match RegionInfo::scan(&entry.path()){Ok(info)=>{cache.regions.insert(key,info);},Err(e)=>tracing::warn!("MinedMap cache scan: {e}")}continue;}
            if let Some((x,z))=name.strip_suffix(".tile").and_then(|n|n.split_once('_')){if let Some(k)=Key::new(DIMENSIONS[dim],x,z){if cache.legacy.len()>=MAX_LEGACY{return Err("Legacy cache limit exceeded".into());}cache.legacy.insert(k);}}
        }}
        let regions=&cache.regions;cache.legacy.retain(|k|!regions.get(&k.region()).is_some_and(|r|r.entries[k.slot()].offset!=0));Ok(cache)
    }
    pub fn set_scale(&mut self,scale:u32){self.scale=if scale==4{4}else{1};}
    fn path(&self,k:RegionKey)->PathBuf{self.root.join(DIMENSIONS[k.dim]).join(format!("{}_{}.mmr",k.x,k.z))}
    fn legacy_path(&self,k:Key)->PathBuf{self.root.join(DIMENSIONS[k.dim]).join(format!("{}_{}.tile",k.x,k.z))}
    fn entry(&self,k:Key)->Option<Entry>{self.regions.get(&k.region()).map(|r|r.entries[k.slot()]).filter(|e|e.offset!=0)}
    pub fn has(&self,k:Key)->bool{self.entry(k).is_some()||self.legacy.contains(&k)}
    pub fn count(&self,dim:usize)->usize{self.regions.iter().filter(|(k,_)|k.dim==dim).map(|(_,r)|r.count).sum::<usize>()+self.legacy.iter().filter(|k|k.dim==dim).count()}
    pub fn region_count(&self,dim:usize)->usize{self.regions.keys().filter(|k|k.dim==dim).count()}
    pub fn legacy_count(&self)->usize{self.legacy.len()}
    pub fn center(&self,dim:usize)->Option<(i32,i32)>{self.regions.iter().filter(|(k,_)|k.dim==dim).find_map(|(k,r)|r.entries.iter().position(|e|e.offset!=0).map(|s|{let c=k.chunk(s);(c.x,c.z)})).or_else(||self.legacy.iter().find(|k|k.dim==dim).map(|k|(k.x,k.z)))}
    fn raw(&self,k:Key)->Option<Vec<u8>>{
        if let Some(e)=self.entry(k){let mut file=fs::File::open(self.path(k.region())).ok()?;return decode(&read_record(&mut file,k.slot(),e).ok()?).ok();}
        if !self.legacy.contains(&k){return None;}let mut raw=Vec::new();fs::File::open(self.legacy_path(k)).ok()?.take((MAX_RAW+1) as u64).read_to_end(&mut raw).ok()?;if raw.len()>MAX_RAW{return None;}Some(raw)
    }
    fn compact(&mut self,key:RegionKey)->Result<(),String>{
        let path=self.path(key);let tmp=path.with_extension("compact.tmp");let old=self.regions.get(&key).ok_or("Missing region index")?;
        let result=(||->Result<RegionInfo,String>{let mut src=fs::File::open(&path).map_err(err)?;let mut dst=fs::File::create(&tmp).map_err(err)?;dst.write_all(MAGIC).map_err(err)?;let mut info=RegionInfo::empty();for (slot,e) in old.entries.iter().copied().enumerate(){if e.offset==0{continue;}let bytes=read_record(&mut src,slot,e)?;dst.write_all(&record(slot,&bytes)).map_err(err)?;info.put(slot,Entry{offset:info.end,..e});info.end+=HEADER+e.len;}dst.flush().map_err(err)?;dst.sync_all().map_err(err)?;drop(dst);fs::rename(&tmp,&path).map_err(err)?;Ok(info)})();
        match result{Ok(info)=>{self.regions.insert(key,info);Ok(())},Err(e)=>{let _=fs::remove_file(tmp);Err(e)}}
    }
    pub fn save(&mut self,k:Key,map:&[u8],light:&[u8],biomes:&[String])->Result<(),String>{
        let bytes=encode(map,light,biomes)?;let rk=k.region();let path=self.path(rk);let slot=k.slot();
        if let Some(e)=self.entry(k){if let Ok(mut f)=fs::File::open(&path){if read_record(&mut f,slot,e).is_ok_and(|v|v==bytes){return Ok(());}}}
        if !self.regions.contains_key(&rk){if self.regions.len()>=MAX_REGIONS{return Err("Region archive limit reached".into());}let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(err)?;f.write_all(MAGIC).map_err(err)?;f.flush().map_err(err)?;self.regions.insert(rk,RegionInfo::empty());}
        let info=&self.regions[&rk];let extra=HEADER+bytes.len() as u32;if info.end>info.live.saturating_mul(2).saturating_add(1024*1024)||info.end.saturating_add(extra)>MAX_ARCHIVE{self.compact(rk)?;}
        let info=self.regions.get_mut(&rk).ok_or("Missing region index")?;if info.end.saturating_add(extra)>MAX_ARCHIVE{return Err("Region archive size limit reached".into());}
        let mut file=fs::OpenOptions::new().read(true).write(true).open(&path).map_err(err)?;let len=file.metadata().map_err(err)?.len();if len<u64::from(info.end){return Err("Region cache modified outside plugin".into());}if len!=u64::from(info.end){file.set_len(u64::from(info.end)).map_err(err)?;}
        file.seek(SeekFrom::Start(u64::from(info.end))).map_err(err)?;file.write_all(&record(slot,&bytes)).map_err(err)?;file.flush().map_err(err)?;
        self.revision=self.revision.saturating_add(1);info.put(slot,Entry{offset:info.end,len:bytes.len() as u32,revision:self.revision});info.end+=extra;self.legacy.remove(&k);Ok(())
    }
    /// Move at most one old tile per call, deleting the source only after the new record is readable.
    pub fn migrate_one(&mut self){let Some(k)=self.legacy.iter().next().copied() else{return;};let result=(||->Result<(),String>{let raw=self.raw(k).ok_or("Cannot read legacy tile")?;let (map,light,grid)=split(&raw).ok_or("Invalid legacy tile")?;let biomes=if grid.is_empty(){vec![String::new();256]}else{serde_json::from_slice::<Vec<String>>(grid).map_err(err)?};self.save(k,map,light,&biomes)?;let new=self.raw(k).ok_or("Cannot verify migrated tile")?;let (a,b,_)=split(&new).ok_or("Invalid migrated tile")?;if a!=map||b!=light{return Err("Migrated tile differs".into());}fs::OpenOptions::new().write(true).open(self.path(k.region())).map_err(err)?.sync_all().map_err(err)?;fs::remove_file(self.legacy_path(k)).map_err(err)?;Ok(())})();if let Err(e)=result{self.legacy.remove(&k);tracing::warn!("MinedMap legacy cache migration {:?}: {e}; source retained",k);}}
    pub fn image(&self,k:Key,light:bool)->Option<Vec<u8>>{let raw=self.raw(k)?;let (a,b,_)=split(&raw)?;Some(if light{b}else{a}.to_vec())}
    pub fn biome(&self,k:Key,x:usize,z:usize)->Option<String>{if x>=16||z>=16{return None;}let raw=self.raw(k)?;let (_,_,grid)=split(&raw)?;let grid:Vec<String>=serde_json::from_slice(grid).ok()?;if grid.len()!=256{return None;}grid.get(z*16+x).filter(|s|!s.is_empty()).cloned()}
    pub fn viewport(&self,lo:Key,hi:Key)->serde_json::Value{
        if lo.dim!=hi.dim||hi.x<lo.x||hi.z<lo.z||hi.x-lo.x>256||hi.z-lo.z>256{return serde_json::json!({"tiles":[],"limited":true});}let mut tiles=Vec::new();let mut limited=false;let rlo=lo.region();let rhi=hi.region();
        'outer:for (rk,r) in self.regions.range(RegionKey{dim:lo.dim,x:rlo.x,z:i32::MIN}..=RegionKey{dim:hi.dim,x:rhi.x,z:i32::MAX}){if rk.z<rlo.z||rk.z>rhi.z{continue;}for (slot,e) in r.entries.iter().enumerate(){if e.offset==0{continue;}let k=rk.chunk(slot);if k.x<lo.x||k.x>hi.x||k.z<lo.z||k.z>hi.z{continue;}if tiles.len()>=2048{limited=true;break 'outer;}tiles.push((k.x,k.z,e.revision));}}
        if !limited{for k in self.legacy.range(Key{dim:lo.dim,x:lo.x,z:i32::MIN}..=Key{dim:hi.dim,x:hi.x,z:i32::MAX}){if k.z<lo.z||k.z>hi.z{continue;}if tiles.len()>=2048{limited=true;break;}tiles.push((k.x,k.z,1));}}serde_json::json!({"tiles":tiles,"limited":limited})
    }
    /// Region-scale browser index. Only completed composites are published; stale
    /// composites remain visible while a newer version is assembled incrementally.
    pub fn viewport_regions(&mut self,dim:usize,x0:i32,z0:i32,x1:i32,z1:i32)->serde_json::Value{
        let valid=|v:i32|v.unsigned_abs()<=58594;
        if dim>=3||![x0,z0,x1,z1].into_iter().all(valid)||x1<x0||z1<z0||x1-x0>32||z1-z0>32{return serde_json::json!({"tiles":[],"limited":true,"pending":0});}
        let mut keys:Vec<_>=self.regions.range(RegionKey{dim,x:x0,z:i32::MIN}..=RegionKey{dim,x:x1,z:i32::MAX}).filter(|(k,r)|k.z>=z0&&k.z<=z1&&r.count>0).map(|(k,r)|(*k,r.revision)).collect();
        let cx=(x0+x1)/2;let cz=(z0+z1)/2;keys.sort_by_key(|(k,_)|((k.x-cx).abs().max((k.z-cz).abs()),*k));let limited=keys.len()>MAX_PREVIEWS;keys.truncate(MAX_PREVIEWS);
        let mut tiles=Vec::new();let mut pending=0;self.use_seq=self.use_seq.saturating_add(1);
        for (k,revision) in keys{let ready=self.previews.get_mut(&k);let current=ready.as_ref().is_some_and(|p|p.revision==revision);if let Some(p)=ready{p.used=self.use_seq;tiles.push((k.x,k.z,p.revision));}
            if !current{pending+=1;if self.preview_work.as_ref().is_none_or(|w|w.key!=k)&&!self.preview_queue.contains(&k)&&self.preview_queue.len()<MAX_PREVIEW_QUEUE{self.preview_queue.push_back(k);}}
        }serde_json::json!({"tiles":tiles,"limited":limited,"pending":pending})
    }
    pub fn region_image(&mut self,dim:usize,x:i32,z:i32,light:bool)->Option<Vec<u8>>{if dim>=3||x.unsigned_abs()>58594||z.unsigned_abs()>58594{return None;}let p=self.previews.get_mut(&RegionKey{dim,x,z})?;self.use_seq=self.use_seq.saturating_add(1);p.used=self.use_seq;Some((if light{&p.light}else{&p.map}).clone())}
    /// Never assemble a complete region from an HTTP request. Read a bounded number
    /// of records in each scheduler invocation; absent chunks remain transparent.
    pub fn preview_step(&mut self){
        if self.preview_work.is_none(){while let Some(k)=self.preview_queue.pop_front(){let Some(r)=self.regions.get(&k)else{continue;};if self.previews.get(&k).is_some_and(|p|p.revision==r.revision){continue;}self.preview_work=Some(PreviewWork{key:k,revision:r.revision,next:0,map:image::RgbaImage::new(512*self.scale,512*self.scale),light:image::GrayAlphaImage::new(512,512)});break;}}
        let Some(mut work)=self.preview_work.take()else{return;};let Some(info)=self.regions.get(&work.key)else{return;};let Ok(mut file)=fs::File::open(self.path(work.key))else{return;};let mut reads=0;let start=std::time::Instant::now();
        for _ in 0..128{if work.next>=1024||reads>=16||reads>0&&start.elapsed()>=std::time::Duration::from_millis(4){break;}let slot=work.next;work.next+=1;let e=info.entries[slot];if e.offset==0{continue;}reads+=1;
            if let Ok(raw)=read_record(&mut file,slot,e).and_then(|b|decode(&b)){if let Some((map,light,_))=split(&raw){if let (Some(map),Some(light))=(small_png(map),small_png(light)){let x=(slot%32*16) as i64;let z=(slot/32*16) as i64;let size=16*self.scale;let rgba=map.to_rgba8();let rgba=if rgba.width()!=size{image::imageops::resize(&rgba,size,size,image::imageops::FilterType::Nearest)}else{rgba};image::imageops::overlay(&mut work.map,&rgba,x*i64::from(self.scale),z*i64::from(self.scale));image::imageops::overlay(&mut work.light,&light.to_luma_alpha8(),x,z);}}}
        }
        if work.next<1024{self.preview_work=Some(work);return;}
        // Preview is at most 2048x2048; encoding may exceed the soft tick budget.
        let key=work.key;let revision=work.revision;let result=png_bytes(image::DynamicImage::ImageRgba8(work.map)).and_then(|map|png_bytes(image::DynamicImage::ImageLumaA8(work.light)).map(|light|(map,light)));
        match result{Ok((map,light))=>{if !self.previews.contains_key(&key)&&self.previews.len()>=MAX_PREVIEWS{if let Some(old)=self.previews.iter().min_by_key(|(_,p)|p.used).map(|(k,_)|*k){self.previews.remove(&old);}}self.use_seq=self.use_seq.saturating_add(1);self.previews.insert(key,Preview{revision,used:self.use_seq,map,light});},Err(e)=>tracing::warn!("MinedMap region preview: {e}")}
    }
    /// Only delete map-cache filenames in the selected private cache directory.
    pub fn clear_dim(&mut self,dim:usize)->Result<usize,String>{if dim>=DIMENSIONS.len(){return Err("Invalid dimension".into());}self.previews.retain(|k,_|k.dim!=dim);self.preview_queue.retain(|k|k.dim!=dim);if self.preview_work.as_ref().is_some_and(|w|w.key.dim==dim){self.preview_work=None;}let dir=self.root.join(DIMENSIONS[dim]);let mut n=0;for entry in fs::read_dir(dir).map_err(err)?{let entry=entry.map_err(err)?;if !entry.file_type().map_err(err)?.is_file(){continue;}let name=entry.file_name();let Some(name)=name.to_str()else{continue;};let region=RegionKey::from_filename(dim,name);let legacy=name.strip_suffix(".tile").and_then(|s|s.split_once('_')).and_then(|(x,z)|Key::new(DIMENSIONS[dim],x,z));if region.is_some()||legacy.is_some(){match fs::remove_file(entry.path()){Ok(())=>{if let Some(k)=region{self.regions.remove(&k);}if let Some(k)=legacy{self.legacy.remove(&k);}n+=1;},Err(e) if e.kind()==io::ErrorKind::NotFound=>{},Err(e)=>return Err(e.to_string())}}}Ok(n)}
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn negative_region_coords(){let k=Key{dim:1,x:-1,z:-33};assert_eq!((k.region().x,k.region().z,k.slot()),(-1,-2,1023));assert_eq!(k.region().chunk(k.slot()),k);assert!(Key::new("../data","0","0").is_none());}
    #[test]fn packed_region_reopen_partial_tail(){let root=std::env::temp_dir().join(format!("mmr-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));let a=Key{dim:0,x:0,z:0};let b=Key{dim:0,x:31,z:31};let c=Key{dim:0,x:32,z:0};let map=b"\x89PNG\r\n\x1a\nmap";let light=b"\x89PNG\r\n\x1a\nlight";let grid=vec!["minecraft:plains".to_owned();256];let mut cache=Cache::open(&root,"test",127).unwrap();for k in [a,b,c]{cache.save(k,map,light,&grid).unwrap();}assert_eq!(cache.count(0),3);assert_eq!(cache.region_count(0),2);assert!(!cache.has(Key{dim:0,x:1,z:0}));let p=cache.path(a.region());let mut f=fs::OpenOptions::new().append(true).open(&p).unwrap();f.write_all(b"partial").unwrap();drop(f);drop(cache);let mut cache=Cache::open(&root,"test",127).unwrap();assert_eq!(cache.count(0),3);assert_eq!(cache.image(b,false).as_deref(),Some(map.as_slice()));assert_eq!(cache.biome(a,15,15).as_deref(),Some("minecraft:plains"));let updated=b"\x89PNG\r\n\x1a\nupdated";cache.save(a,updated,light,&grid).unwrap();cache.compact(a.region()).unwrap();drop(cache);let mut cache=Cache::open(&root,"test",127).unwrap();assert_eq!(cache.image(a,false).as_deref(),Some(updated.as_slice()));assert_eq!(cache.image(b,false).as_deref(),Some(map.as_slice()));assert_eq!(cache.clear_dim(0).unwrap(),2);assert_eq!(cache.count(0),0);fs::remove_dir_all(root).unwrap();}
}
