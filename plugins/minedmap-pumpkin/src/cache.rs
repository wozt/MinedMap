//! 0035: one persistent WebP-only pyramid; HTTP sees only the published reader.
use std::{collections::{BTreeMap,BTreeSet,VecDeque},fs,io::{Read,Write},path::{Path,PathBuf}};
use flate2::{read::ZlibDecoder,write::ZlibEncoder,Compression};
use image::{RgbaImage,ImageEncoder,ExtendedColorType,imageops::{self,FilterType}};
use xxhash_rust::xxh64::xxh64;
use serde_json::{Value,json};
pub const DIMENSIONS:[&str;3]=["overworld","the_nether","the_end"];
const SIZE:u32=512;
const MAX_LEVEL:u8=9;
const MAX_IMAGE:usize=2*1024*1024;
const MAX_META:usize=2*1024*1024;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord,Hash)]
pub struct Key{pub dim:usize,pub x:i32,pub z:i32}
impl Key{
    pub fn new(dim:&str,x:&str,z:&str)->Option<Self>{let dim=DIMENSIONS.iter().position(|v|*v==dim)?;let x=x.parse::<i32>().ok()?;let z=z.parse::<i32>().ok()?;if x.unsigned_abs()>1_875_000||z.unsigned_abs()>1_875_000{return None;}Some(Self{dim,x,z})}
    fn tile(self)->TileKey{TileKey{dim:self.dim,level:1,x:self.x.div_euclid(4),z:self.z.div_euclid(4)}}
    fn slot(self)->usize{(self.z.rem_euclid(4)*4+self.x.rem_euclid(4)) as usize}
}
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
struct TileKey{dim:usize,level:u8,x:i32,z:i32}
impl TileKey{
    fn valid(self)->bool{self.dim<3&&(1..=MAX_LEVEL).contains(&self.level)&&self.x.unsigned_abs()<=468751/(1u32<<(self.level-1))+1&&self.z.unsigned_abs()<=468751/(1u32<<(self.level-1))+1}
    fn parent(self)->Option<Self>{(self.level<MAX_LEVEL).then(||Self{dim:self.dim,level:self.level+1,x:self.x.div_euclid(2),z:self.z.div_euclid(2)})}
    fn children(self)->[Self;4]{std::array::from_fn(|i|Self{dim:self.dim,level:self.level-1,x:self.x*2+(i%2) as i32,z:self.z*2+(i/2) as i32})}
    fn stem(self)->String{format!("{}_{}",self.x,self.z)}
}
fn read_limited(path:&Path,max:usize)->Result<Vec<u8>,String>{let mut b=Vec::new();fs::File::open(path).map_err(err)?.take(max as u64+1).read_to_end(&mut b).map_err(err)?;if b.len()>max{return Err("Oversize map data".into());}Ok(b)}
fn atomic(path:&Path,bytes:&[u8])->Result<(),String>{fs::create_dir_all(path.parent().ok_or("Missing map parent")?).map_err(err)?;let mut tmp=path.as_os_str().to_os_string();tmp.push(".tmp");let tmp=PathBuf::from(tmp);let result=(||{let mut f=fs::File::create(&tmp).map_err(err)?;f.write_all(bytes).map_err(err)?;f.flush().map_err(err)?;drop(f);fs::rename(&tmp,path).map_err(err)})();if result.is_err(){let _=fs::remove_file(tmp);}result}
fn is_webp(b:&[u8])->bool{b.starts_with(b"RIFF")&&b.get(8..12)==Some(b"WEBP".as_slice())}
fn lossless(img:&RgbaImage)->Result<Vec<u8>,String>{let mut b=Vec::new();image::codecs::webp::WebPEncoder::new_lossless(&mut b).write_image(img.as_raw(),img.width(),img.height(),ExtendedColorType::Rgba8).map_err(err)?;Ok(b)}
fn load_webp(path:&Path,size:u32)->Result<RgbaImage,String>{let b=read_limited(path,MAX_IMAGE)?;if !is_webp(&b){return Err("Not a WebP image".into());}let img=image::load_from_memory_with_format(&b,image::ImageFormat::WebP).map_err(err)?.to_rgba8();if img.dimensions()!=(size,size){return Err("Invalid WebP dimensions".into());}Ok(img)}
// 0040: exact nearest-neighbor sampling, no interpolated colors.
fn reduce(img:&RgbaImage)->RgbaImage{
    imageops::resize(img,256,256,FilterType::Nearest)
}
// 0036: avoid allocating and resampling a chunk already at target size.
fn place_chunk(dst:&mut RgbaImage,src:&RgbaImage,x:i64,z:i64){
    if src.dimensions()==(128,128){imageops::replace(dst,src,x,z);}else{let scaled=imageops::resize(src,128,128,FilterType::Nearest);imageops::replace(dst,&scaled,x,z);}
}
#[derive(Clone,Copy)]
struct ParentUpdate{base_commits:u64,at:std::time::Instant,mask:u8}
fn defer_parent(last:ParentUpdate,commits:u64,elapsed:std::time::Duration,level:u8,mask:u8)->bool{
    // First publication is never deferred. Completing a 2x2 group is immediate.
    if mask==15&&last.mask!=15{return false;}
    let threshold=4u64.pow(u32::from(level.saturating_sub(1)).min(3)).min(32);
    let ms=match level{2=>1500,3=>3000,_=>6000};
    commits.saturating_sub(last.base_commits)<threshold&&elapsed<std::time::Duration::from_millis(ms)
}
fn parse_stem(name:&str)->Option<(i32,i32)>{let (x,z)=name.split_once('_')?;Some((x.parse().ok()?,z.parse().ok()?))}
fn hex(v:u64)->String{format!("{v:016x}")}
#[derive(Clone,Copy,Debug)]
struct BaseInfo{mask:u16,revision:u64}
fn meta_header(b:&[u8])->Option<BaseInfo>{if b.get(..4)?!=b"MMB5"{return None;}Some(BaseInfo{mask:u16::from_be_bytes(b.get(4..6)?.try_into().ok()?),revision:u64::from_be_bytes(b.get(6..14)?.try_into().ok()?)})}
fn read_header(path:&Path)->Result<BaseInfo,String>{let mut b=[0;14];fs::File::open(path).map_err(err)?.read_exact(&mut b).map_err(err)?;meta_header(&b).ok_or_else(||"Invalid base metadata".into())}
fn decode_grid(path:&Path)->Result<Vec<Option<Vec<String>>>,String>{let b=read_limited(path,MAX_META)?;if meta_header(&b).is_none(){return Err("Invalid base metadata".into());}let mut raw=Vec::new();ZlibDecoder::new(&b[14..]).take((MAX_META+1) as u64).read_to_end(&mut raw).map_err(err)?;if raw.len()>MAX_META{return Err("Oversize biome metadata".into());}let g:Vec<Option<Vec<String>>>=serde_json::from_slice(&raw).map_err(err)?;if g.len()!=16||g.iter().flatten().any(|v|v.len()!=256){return Err("Invalid biome grid".into());}Ok(g)}
fn encode_grid(g:&[Option<Vec<String>>])->Result<Vec<u8>,String>{let raw=serde_json::to_vec(g).map_err(err)?;if raw.len()>MAX_META{return Err("Oversize biome metadata".into());}let mut z=ZlibEncoder::new(Vec::new(),Compression::fast());z.write_all(&raw).map_err(err)?;z.finish().map_err(err)}

/// The HTTP layer receives only this immutable, read-only view. No renderer or queue access.
pub struct Published{root:PathBuf,versions:BTreeMap<TileKey,u64>,bases:BTreeMap<TileKey,BaseInfo>}
impl Published{
    fn dir(&self,k:TileKey)->PathBuf{self.root.join(DIMENSIONS[k.dim]).join(format!("z{}",k.level))}
    fn work(&self,k:TileKey)->PathBuf{self.root.join(DIMENSIONS[k.dim]).join("work").join(format!("z{}",k.level))}
    fn meta(&self,k:TileKey)->PathBuf{self.work(k).join(format!("{}.meta",k.stem()))}
    fn base_image(&self,k:TileKey,rev:u64,light:bool)->PathBuf{self.work(k).join(format!("{}.{}.{}.webp",k.stem(),hex(rev),if light{"light"}else{"map"}))}
    fn public_image(&self,k:TileKey,light:bool)->PathBuf{self.dir(k).join(format!("{}{}.webp",k.stem(),if light{".light"}else{""}))}
    // 0045: Z1 is published directly from its durable, revisioned base.
    fn published_image(&self,k:TileKey,rev:u64,light:bool)->PathBuf{if k.level==1{self.base_image(k,rev,light)}else{self.public_image(k,light)}}
    fn stamp(&self,k:TileKey)->PathBuf{self.work(k).join(format!("{}.stamp",k.stem()))}
    fn dirty(&self,k:TileKey)->PathBuf{self.work(k).join(format!("{}.dirty",k.stem()))}
    fn has_files(&self,k:TileKey,rev:u64)->bool{self.published_image(k,rev,false).is_file()&&self.published_image(k,rev,true).is_file()}
    pub fn image(&self,dim:usize,level:u8,x:i32,z:i32,light:bool)->Option<Vec<u8>>{let k=TileKey{dim,level,x,z};if !k.valid(){return None;}let rev=*self.versions.get(&k)?;let b=read_limited(&self.published_image(k,rev,light),MAX_IMAGE).ok()?;is_webp(&b).then_some(b)}
    pub fn index(&self,dim:usize,level:u8,x0:i32,z0:i32,x1:i32,z1:i32)->Value{
        let lo=TileKey{dim,level,x:x0,z:z0};let hi=TileKey{dim,level,x:x1,z:z1};if !lo.valid()||!hi.valid()||x0>x1||z0>z1||i64::from(x1-x0+1)*i64::from(z1-z0+1)>1024{return json!({"tiles":[],"pending":0,"limited":true});}
        let mut tiles=Vec::new();let mut absent=Vec::new();for z in z0..=z1{for x in x0..=x1{let k=TileKey{dim,level,x,z};if let Some(v)=self.versions.get(&k){tiles.push(json!([x,z,hex(*v)]));}else{absent.push([x,z]);}}}json!({"tiles":tiles,"absent":absent,"pending":0,"limited":false})
    }
    pub fn biome(&self,k:Key,x:usize,z:usize)->Option<String>{if x>=16||z>=16{return None;}let t=k.tile();let info=self.bases.get(&t)?;if info.mask&(1<<k.slot())==0{return None;}let g=decode_grid(&self.meta(t)).ok()?;g.get(k.slot())?.as_ref()?.get(z*16+x).filter(|s|!s.is_empty()).cloned()}
}
struct Pending{key:TileKey,map:RgbaImage,light:RgbaImage,mask:u16,grid:Vec<Option<Vec<String>>>,dirty:bool}
impl Pending{
    fn load(p:&Published,key:TileKey)->Result<Self,String>{if let Some(info)=p.bases.get(&key){Ok(Self{key,map:load_webp(&p.base_image(key,info.revision,false),SIZE)?,light:load_webp(&p.base_image(key,info.revision,true),SIZE)?,mask:info.mask,grid:decode_grid(&p.meta(key))?,dirty:false})}else{Ok(Self{key,map:RgbaImage::new(SIZE,SIZE),light:RgbaImage::new(SIZE,SIZE),mask:0,grid:vec![None;16],dirty:false})}}
}
pub struct Cache{published:Published,pending:Option<Pending>,dirty:BTreeSet<TileKey>,queue:VecDeque<TileKey>,regions:[BTreeMap<(i32,i32),usize>;3],counts:[usize;3],built:u64,errors:u64,last_error:Option<String>,base_commits:u64,parent_updates:BTreeMap<TileKey,ParentUpdate>,coalesced:u64}
impl Cache{
    pub fn open(root:&Path,world:&str,_nether_y:i32)->Result<Self,String>{
        if world.is_empty()||world.len()>100||world=="."||world==".."||world.contains('/')||world.contains('\\')||world.contains('\0'){return Err("Invalid world ID".into());}
        let root=root.join("maps-v2").join(world);let mut c=Self{published:Published{root,versions:BTreeMap::new(),bases:BTreeMap::new()},pending:None,dirty:BTreeSet::new(),queue:VecDeque::new(),regions:std::array::from_fn(|_|BTreeMap::new()),counts:[0;3],built:0,errors:0,last_error:None,base_commits:0,parent_updates:BTreeMap::new(),coalesced:0};
        for dim in 0..3{for level in 1..=MAX_LEVEL{let sample=TileKey{dim,level,x:0,z:0};let dir=c.published.work(sample);fs::create_dir_all(&dir).map_err(err)?;fs::create_dir_all(c.published.dir(sample)).map_err(err)?;
            for e in fs::read_dir(&dir).map_err(err)?{let e=e.map_err(err)?;if !e.file_type().map_err(err)?.is_file(){continue;}let name=e.file_name();let Some(name)=name.to_str()else{continue;};let Some((stem,ext))=name.rsplit_once('.')else{continue;};let Some((x,z))=parse_stem(stem)else{continue;};let k=TileKey{dim,level,x,z};if !k.valid(){continue;}
                match ext{
                    "meta" if level==1=>{let info=read_header(&e.path())?;if !c.published.base_image(k,info.revision,false).is_file()||!c.published.base_image(k,info.revision,true).is_file(){return Err(format!("Missing lossless base {}",e.path().display()));}c.published.bases.insert(k,info);let n=info.mask.count_ones() as usize;c.counts[dim]+=n;*c.regions[dim].entry((x.div_euclid(8),z.div_euclid(8))).or_default()+=n;},
                    "stamp"=>{let b=read_limited(&e.path(),8)?;if let Ok(a)=<[u8;8]>::try_from(b){let rev=u64::from_be_bytes(a);if c.published.has_files(k,rev){c.published.versions.insert(k,rev);}}},
                    "dirty"=>{c.dirty.insert(k);},_=>{}
                }
            }
        }}
        // Recover interrupted publications bottom-up, without rebuilding valid tiles.
        let bases:Vec<_>=c.published.bases.keys().copied().collect();for k in bases{if c.published.versions.get(&k).copied()!=c.published.bases.get(&k).map(|v|v.revision){c.dirty.insert(k);}let mut p=k;while let Some(parent)=p.parent(){if !c.published.versions.contains_key(&parent){c.dirty.insert(parent);}p=parent;}}
        let parents:Vec<_>=c.published.versions.keys().copied().filter(|k|k.level>1).collect();for k in parents{let mut sig=Vec::with_capacity(36);for child in k.children(){if let Some(rev)=c.published.versions.get(&child){sig.push(1);sig.extend_from_slice(&rev.to_be_bytes());}else{sig.push(0);sig.extend_from_slice(&0u64.to_be_bytes());}}if c.published.versions.get(&k)!=Some(&xxh64(&sig,u64::from(k.level))){c.dirty.insert(k);}}
        let interrupted:Vec<_>=c.dirty.iter().copied().collect();for k in interrupted{let mut p=k;while let Some(parent)=p.parent(){c.dirty.insert(parent);p=parent;}}
        let mut all:Vec<_>=c.dirty.iter().copied().collect();all.sort_by_key(|k|(k.level,k.dim,k.x,k.z));c.queue.extend(all);Ok(c)
    }
    pub fn published(&self)->&Published{&self.published}
    pub fn has(&self,k:Key)->bool{let bit=1u16<<k.slot();self.pending.as_ref().is_some_and(|p|p.key==k.tile()&&p.mask&bit!=0)||self.published.bases.get(&k.tile()).is_some_and(|v|v.mask&bit!=0)}
    pub fn count(&self,dim:usize)->usize{self.counts[dim]}
    pub fn region_count(&self,dim:usize)->usize{self.regions[dim].len()}
    pub fn center(&self,dim:usize)->Option<(i32,i32)>{self.published.bases.keys().find(|k|k.dim==dim).map(|k|(k.x*4+2,k.z*4+2))}
    pub fn legacy_count(&self)->usize{0}
    fn mark_dirty(&mut self,k:TileKey)->Result<(),String>{if self.dirty.contains(&k){return Ok(());}atomic(&self.published.dirty(k),b"1")?;self.dirty.insert(k);self.queue.push_back(k);Ok(())}
    fn mark_chain(&mut self,k:TileKey)->Result<(),String>{let mut next=Some(k);while let Some(v)=next{self.mark_dirty(v)?;next=v.parent();}Ok(())}
    /// All input is RGBA, not PNG or a lossy WebP. Chunk images never become public files.
    pub fn save(&mut self,k:Key,map:&RgbaImage,light:&RgbaImage,biomes:&[String])->Result<(),String>{
        if k.dim>=3||biomes.len()!=256{return Err("Invalid chunk input".into());}let t=k.tile();if !t.valid(){return Err("Invalid tile coordinate".into());}
        if self.pending.as_ref().is_some_and(|p|p.key!=t){self.flush_pending()?;self.pending=None;}
        if self.pending.is_none(){self.pending=Some(Pending::load(&self.published,t)?);}
        let p=self.pending.as_mut().expect("pending base");let was_full=p.mask==u16::MAX;let slot=k.slot();let x=(slot%4*128) as i64;let z=(slot/4*128) as i64;
        place_chunk(&mut p.map,map,x,z);place_chunk(&mut p.light,light,x,z);p.mask|=1u16<<slot;p.grid[slot]=Some(biomes.to_vec());p.dirty=true;
        if p.mask==u16::MAX&&!was_full{self.flush_pending()?;self.pending=None;}Ok(())
    }
    /// Commit complete or sparse base tiles. Old committed data survives an interrupted write.
    pub fn flush_pending(&mut self)->Result<(),String>{
        let Some(mut p)=self.pending.take()else{return Ok(());};if !p.dirty{self.pending=Some(p);return Ok(());}
        let result=(||->Result<(),String>{let k=p.key;let a=lossless(&p.map)?;let b=lossless(&p.light)?;let grid=encode_grid(&p.grid)?;let rev=xxh64(&grid,xxh64(&b,xxh64(&a,u64::from(p.mask))));let old=self.published.bases.get(&k).copied();
            if old.is_some_and(|v|v.revision==rev){return Ok(());}
            // Durable dirty chain is written before the base commit, not by HTTP.
            self.mark_chain(k)?;
            atomic(&self.published.base_image(k,rev,false),&a)?;atomic(&self.published.base_image(k,rev,true),&b)?;
            let mut meta=b"MMB5".to_vec();meta.extend_from_slice(&p.mask.to_be_bytes());meta.extend_from_slice(&rev.to_be_bytes());meta.extend_from_slice(&grid);atomic(&self.published.meta(k),&meta)?;
            self.published.bases.insert(k,BaseInfo{mask:p.mask,revision:rev});let n=p.mask.count_ones() as usize-old.map_or(0,|v|v.mask.count_ones() as usize);self.counts[k.dim]+=n;*self.regions[k.dim].entry((k.x.div_euclid(8),k.z.div_euclid(8))).or_default()+=n;
            self.base_commits=self.base_commits.saturating_add(1);
            self.publish_base(k,rev)?;
            if let Some(old)=old{if old.revision!=rev{for light in [false,true]{let _=fs::remove_file(self.published.base_image(k,old.revision,light));}}}
            self.finish_dirty(k)?;Ok(())})();
        if result.is_ok(){p.dirty=false;}self.pending=Some(p);result
    }
    fn publish_base(&mut self,k:TileKey,rev:u64)->Result<(),String>{
        if !self.published.has_files(k,rev){return Err("Missing committed Z1 data".into());}
        atomic(&self.published.stamp(k),&rev.to_be_bytes())?;
        self.published.versions.insert(k,rev);self.built+=1;Ok(())
    }
    fn publish_parent(&mut self,k:TileKey,rev:u64,map:&RgbaImage,light:&RgbaImage)->Result<(),String>{
        let a=lossless(map)?;let b=lossless(light)?;
        atomic(&self.published.public_image(k,false),&a)?;atomic(&self.published.public_image(k,true),&b)?;
        atomic(&self.published.stamp(k),&rev.to_be_bytes())?;
        self.published.versions.insert(k,rev);self.built+=1;Ok(())
    }
    fn build(&mut self,k:TileKey)->Result<bool,String>{
        if k.level==1{let Some(info)=self.published.bases.get(&k).copied()else{return Ok(true);};if self.published.versions.get(&k)==Some(&info.revision)&&self.published.has_files(k,info.revision){return Ok(true);}self.publish_base(k,info.revision)?;return Ok(true);}
        let children=k.children();if children.iter().any(|c|self.dirty.contains(c)){return Ok(false);}
        let mut sig=Vec::with_capacity(36);let mut any=false;for c in children{if let Some(rev)=self.published.versions.get(&c){sig.push(1);sig.extend_from_slice(&rev.to_be_bytes());any=true;}else{sig.push(0);sig.extend_from_slice(&0u64.to_be_bytes());}}
        if !any{return Ok(true);}let rev=xxh64(&sig,u64::from(k.level));if self.published.versions.get(&k)==Some(&rev)&&self.published.has_files(k,rev){return Ok(true);}
        let mut a=RgbaImage::new(SIZE,SIZE);let mut b=RgbaImage::new(SIZE,SIZE);for (i,c) in children.into_iter().enumerate(){let Some(child_rev)=self.published.versions.get(&c).copied()else{continue;};let x=(i%2*256) as i64;let z=(i/2*256) as i64;imageops::replace(&mut a,&reduce(&load_webp(&self.published.published_image(c,child_rev,false),SIZE)?),x,z);imageops::replace(&mut b,&reduce(&load_webp(&self.published.published_image(c,child_rev,true),SIZE)?),x,z);}self.publish_parent(k,rev,&a,&b)?;
        self.parent_updates.insert(k,ParentUpdate{base_commits:self.base_commits,at:std::time::Instant::now(),mask:self.child_mask(k)});Ok(true)
    }
    fn finish_dirty(&mut self,k:TileKey)->Result<(),String>{match fs::remove_file(self.published.dirty(k)){Ok(())=>{},Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},Err(e)=>return Err(err(e))}self.dirty.remove(&k);Ok(())}
    fn child_mask(&self,k:TileKey)->u8{let mut mask=0;for (i,c) in k.children().into_iter().enumerate(){if self.published.versions.contains_key(&c){mask|=1u8<<i;}}mask}
    fn should_defer(&self,k:TileKey)->bool{if k.level<=1||!self.published.versions.contains_key(&k){return false;}self.parent_updates.get(&k).is_some_and(|last|defer_parent(*last,self.base_commits,last.at.elapsed(),k.level,self.child_mask(k)))}
    /// One bounded unit of bottom-up work. Only the renderer can enqueue.
    #[cfg(test)]pub fn zoom_step(&mut self){self.zoom_step_policy(false);}
    pub fn zoom_step_policy(&mut self,rendering:bool){for _ in 0..self.queue.len().min(64){let Some(k)=self.queue.pop_front()else{return;};if !self.dirty.contains(&k){continue;}if rendering&&self.should_defer(k){self.coalesced=self.coalesced.saturating_add(1);self.queue.push_back(k);continue;}match self.build(k){Ok(true)=>{if let Err(e)=self.finish_dirty(k){self.errors+=1;self.last_error=Some(e);self.queue.push_back(k);}return;},Ok(false)=>self.queue.push_back(k),Err(e)=>{self.errors+=1;self.last_error=Some(e.clone());tracing::warn!("MinedMap WebP {}: {e}",k.stem());self.queue.push_back(k);return;}}}}
    pub fn zoom_diagnostics(&self)->Value{let mut counts=[[0usize;9];3];let mut pending=[[0usize;9];3];for k in self.published.versions.keys(){counts[k.dim][usize::from(k.level-1)]+=1;}for k in &self.dirty{pending[k.dim][usize::from(k.level-1)]+=1;}let dimensions:Vec<_>=(0..3).map(|d|{let levels:Vec<_>=(1..=MAX_LEVEL).map(|l|json!({"level":l,"published":counts[d][usize::from(l-1)],"pending":pending[d][usize::from(l-1)]})).collect();json!({"id":DIMENSIONS[d],"levels":levels})}).collect();json!({"built":self.built,"errors":self.errors,"last_error":self.last_error,"queued":self.dirty.len(),"coalesced_checks":self.coalesced,"base_commits":self.base_commits,"dimensions":dimensions})}
    pub fn clear_dim(&mut self,dim:usize)->Result<usize,String>{if dim>=3{return Err("Invalid dimension".into());}if self.pending.as_ref().is_some_and(|p|p.key.dim==dim){self.pending=None;}let n=self.published.versions.keys().filter(|k|k.dim==dim).count();let dir=self.published.root.join(DIMENSIONS[dim]);if dir.exists(){fs::remove_dir_all(&dir).map_err(err)?;}self.published.versions.retain(|k,_|k.dim!=dim);self.published.bases.retain(|k,_|k.dim!=dim);self.dirty.retain(|k|k.dim!=dim);self.queue.retain(|k|k.dim!=dim);self.parent_updates.retain(|k,_|k.dim!=dim);self.regions[dim].clear();self.counts[dim]=0;Ok(n)}
}
#[cfg(test)]mod tests{
    use super::*;
    fn temp()->PathBuf{std::env::temp_dir().join(format!("mm0035-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()))}
    #[test]fn coalescing_and_uniform_0036(){
        let last=ParentUpdate{base_commits:10,at:std::time::Instant::now(),mask:1};
        assert!(defer_parent(last,11,std::time::Duration::ZERO,2,3));
        assert!(!defer_parent(last,11,std::time::Duration::ZERO,2,15));
        assert!(!defer_parent(last,14,std::time::Duration::ZERO,2,3));
        assert!(!defer_parent(last,11,std::time::Duration::from_secs(2),2,3));
        let a=RgbaImage::from_pixel(512,512,image::Rgba([10,20,30,255]));assert_eq!(reduce(&a),RgbaImage::from_pixel(256,256,image::Rgba([10,20,30,255])));
        let a=RgbaImage::from_pixel(512,512,image::Rgba([0,0,0,0]));assert_eq!(reduce(&a),RgbaImage::new(256,256));
    }
    #[test]fn lossless_nearest_0040(){
        let a=RgbaImage::from_fn(512,512,|x,y|image::Rgba([(x%256) as u8,(y%256) as u8,((x+y)%256) as u8,255]));
        let bytes=lossless(&a).unwrap();assert_eq!(image::load_from_memory(&bytes).unwrap().to_rgba8(),a);
        let reduced=reduce(&a);assert_eq!(reduced.dimensions(),(256,256));
        for (x,y,p) in reduced.enumerate_pixels(){assert!((0..2).any(|dy|(0..2).any(|dx|a.get_pixel(x*2+dx,y*2+dy)==p)));}
        let root=temp();let mut c=Cache::open(&root,"test",127).unwrap();let key=Key{dim:0,x:0,z:0};
        let map=RgbaImage::from_fn(128,128,|x,y|image::Rgba([x as u8,y as u8,((x+y)%256) as u8,255]));
        let light=RgbaImage::from_pixel(128,128,image::Rgba([12,34,56,255]));let grid=vec!["minecraft:plains".to_owned();256];
        c.save(key,&map,&light,&grid).unwrap();c.flush_pending().unwrap();for _ in 0..30{c.zoom_step();}assert!(c.dirty.is_empty());
        let mut expected_map=RgbaImage::new(512,512);let mut expected_light=RgbaImage::new(512,512);
        imageops::replace(&mut expected_map,&map,0,0);imageops::replace(&mut expected_light,&light,0,0);
        for level in 1..=9{
            for (lit,expected) in [(false,&expected_map),(true,&expected_light)]{let bytes=c.published().image(0,level,0,0,lit).unwrap();assert_eq!(&image::load_from_memory(&bytes).unwrap().to_rgba8(),expected);}
            let mut next_map=RgbaImage::new(512,512);let mut next_light=RgbaImage::new(512,512);
            imageops::replace(&mut next_map,&reduce(&expected_map),0,0);imageops::replace(&mut next_light,&reduce(&expected_light),0,0);expected_map=next_map;expected_light=next_light;
        }
        drop(c);fs::remove_dir_all(root).unwrap();
    }
    #[test]fn compact_cache_0045_restart_and_legacy_duplicates(){
        let root=temp();let key=Key{dim:0,x:0,z:0};let k=key.tile();
        let map=RgbaImage::from_fn(128,128,|x,y|image::Rgba([x as u8,y as u8,17,255]));
        let light=RgbaImage::new(16,16);let grid=vec!["minecraft:plains".to_owned();256];
        let mut c=Cache::open(&root,"test",127).unwrap();c.save(key,&map,&light,&grid).unwrap();c.flush_pending().unwrap();
        for _ in 0..30{c.zoom_step();}assert!(c.dirty.is_empty());
        let expected:Vec<_>=(1..=9).map(|l|c.published().image(0,l,0,0,false).unwrap()).collect();
        // Simulate old redundant public Z1 and reduced images; neither is authoritative.
        atomic(&c.published.public_image(k,false),&expected[0]).unwrap();
        let stale=c.published.work(k).join("0_0.reduced.map.webp");atomic(&stale,b"obsolete").unwrap();
        drop(c);let mut c=Cache::open(&root,"test",127).unwrap();assert!(c.dirty.is_empty());assert_eq!(c.count(0),1);
        fs::remove_file(c.published.public_image(k,false)).unwrap();fs::remove_file(stale).unwrap();
        for l in 1..=9{assert_eq!(c.published().image(0,l,0,0,false).unwrap(),expected[(l-1) as usize]);}
        // Recover a missing parent using only full-size lossless children.
        let parent=k.parent().unwrap();fs::remove_file(c.published.public_image(parent,false)).unwrap();drop(c);
        let mut c=Cache::open(&root,"test",127).unwrap();for _ in 0..30{c.zoom_step();}assert!(c.dirty.is_empty());
        for l in 1..=9{assert_eq!(c.published().image(0,l,0,0,false).unwrap(),expected[(l-1) as usize]);}
        drop(c);fs::remove_dir_all(root).unwrap();
    }
    #[test]fn negative_and_levels(){let k=Key{dim:0,x:-1,z:-5};assert_eq!((k.tile().x,k.tile().z,k.slot()),(-1,-2,15));let mut t=k.tile();for level in 1..=9{assert_eq!(t.level,level);assert!(t.valid());if level<9{t=t.parent().unwrap();}}assert!(t.parent().is_none());}
    #[test]fn partial_progress_restart_read_only(){let root=temp();let mut c=Cache::open(&root,"test",127).unwrap();let key=Key{dim:0,x:-1,z:-1};let a=RgbaImage::from_pixel(128,128,image::Rgba([90,120,40,255]));let b=RgbaImage::new(16,16);let g=vec!["minecraft:plains".to_owned();256];c.save(key,&a,&b,&g).unwrap();c.flush_pending().unwrap();let before=c.dirty.len();assert!(c.published().image(0,1,-1,-1,false).is_some());assert!(c.published().image(0,9,-1,-1,false).is_none());let _=c.published().index(0,1,-1,-1,-1,-1);assert_eq!(c.dirty.len(),before);for _ in 0..30{c.zoom_step();}assert!(c.dirty.is_empty());for level in 1..=9{let bytes=c.published().image(0,level,-1,-1,false).unwrap();assert!(is_webp(&bytes));assert_eq!(image::load_from_memory(&bytes).unwrap().to_rgba8().dimensions(),(512,512));}let t=key.tile();assert_eq!(fs::read(c.published.base_image(t,c.published.bases[&t].revision,true)).unwrap(),c.published().image(0,1,-1,-1,true).unwrap());let raw=load_webp(&c.published.base_image(t,c.published.bases[&t].revision,false),512).unwrap();assert_eq!(raw,image::load_from_memory(&c.published().image(0,1,-1,-1,false).unwrap()).unwrap().to_rgba8());assert!(!c.published.public_image(t,false).exists());assert!(!c.published.public_image(t,true).exists());assert_eq!(c.published().biome(key,0,0).as_deref(),Some("minecraft:plains"));drop(c);let mut c=Cache::open(&root,"test",127).unwrap();assert_eq!(c.count(0),1);assert!(c.dirty.is_empty());assert!(c.published().image(0,9,-1,-1,false).is_some());let changed=RgbaImage::from_pixel(128,128,image::Rgba([1,2,3,255]));c.save(key,&changed,&b,&g).unwrap();c.flush_pending().unwrap();assert_eq!(c.count(0),1);assert_eq!(c.dirty.len(),8);drop(c);let mut c=Cache::open(&root,"test",127).unwrap();assert_eq!(c.dirty.len(),8);for _ in 0..30{c.zoom_step();}assert!(c.dirty.is_empty());assert_eq!(c.clear_dim(0).unwrap(),9);assert_eq!(c.count(0),0);fs::remove_dir_all(root).unwrap();}
}
