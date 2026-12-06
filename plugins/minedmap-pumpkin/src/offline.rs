//! Offline fullrender from explicitly staged, read-only-in-practice Pump snapshots.
//! No chunk tickets, world writes, generation, or sandbox escapes.
use std::{collections::VecDeque, fs, io::Cursor, num::NonZeroU16, path::{Path,PathBuf}};
use minedmap::{pump_adapter::PumpRegistry, render::{ProcessedChunk,ProcessedRegion,render_map_chunk,render_chunk_lightmap},resource::{BlockTypes,BiomeTypes,BlockFlag,Biome},types::*,world::{self,de,layer::{LayerData,BlockHeight}}};
use minedmap_nbt::region::pump::PumpRegion;
use image::{DynamicImage,ImageFormat};
use crate::cache::{Cache,Key,DIMENSIONS};
use crate::texture::Atlas;
const MAX_INPUTS:usize=65536;
#[derive(Clone,Copy)]pub struct Radius{pub dim:usize,pub x:i32,pub z:i32,pub blocks:i32}
impl Radius{
    fn contains(self,k:Key)->bool{if k.dim!=self.dim{return false;}let nearest=|c:i32,p:i32|{let a=i64::from(c)*16;let b=a+15;let p=i64::from(p);p-p.clamp(a,b)};let dx=nearest(k.x,self.x);let dz=nearest(k.z,self.z);dx*dx+dz*dz<=i64::from(self.blocks).pow(2)}
    fn intersects_region(self,x:i32,z:i32)->bool{let nearest=|c:i32,p:i32|{let a=i64::from(c)*512;let b=a+511;let p=i64::from(p);p-p.clamp(a,b)};let dx=nearest(x,self.x);let dz=nearest(z,self.z);dx*dx+dz*dz<=i64::from(self.blocks).pow(2)}
}
#[derive(Clone,Copy,PartialEq,Eq)]struct Stamp{len:u64,modified:std::time::SystemTime}
fn stamp(path:&Path)->Result<Stamp,String>{let m=fs::metadata(path).map_err(fail)?;Ok(Stamp{len:m.len(),modified:m.modified().map_err(fail)?})}
pub fn inventory(root:&Path)->[usize;3]{std::array::from_fn(|i|fs::read_dir(root.join("offline").join(DIMENSIONS[i]).join("region")).ok().into_iter().flatten().filter_map(Result::ok).filter(|e|e.file_type().is_ok_and(|t|t.is_file())&&filename(&e.path()).is_some()).count())}
struct Input{dim:usize,x:i32,z:i32,path:PathBuf,attempt:u8}
struct Current{input:Input,reader:PumpRegion<fs::File>,indices:VecDeque<usize>,stamp:Stamp}
pub struct Job{files:VecDeque<Input>,current:Option<Current>,registry:PumpRegistry,radius:Option<Radius>,pub scanned:u64,pub rendered:u64,pub errors:u64,pub regions_done:u64,pub regions_total:usize,pub last_error:Option<String>,pub retries:u64,skip_cached:bool, skipped:u64, selected_dim:Option<usize>}
fn fail(e:impl std::fmt::Display)->String{e.to_string()}
fn filename(path:&Path)->Option<(i32,i32)>{let s=path.file_name()?.to_str()?.strip_prefix("r.")?.strip_suffix(".pump")?;let (x,z)=s.split_once('.')?;let(x,z)=(x.parse::<i32>().ok()?,z.parse::<i32>().ok()?);if x.unsigned_abs()>58594||z.unsigned_abs()>58594{return None;}Some((x,z))}
impl Job{
    pub fn new(root:&Path,world:&str,dim:Option<usize>,radius:Option<Radius>)->Result<Self,String>{
        let root=root.join("offline");let marker=fs::read_to_string(root.join("world.txt")).map_err(|e|format!("Offline snapshot missing (data/offline/world.txt): {e}. Stop Pumpkin and run tools/stage_pump_snapshot.py on the host first; see docs/pump-plugin-offline.md."))?;
        if marker.trim()!=world{return Err("Offline snapshot world.txt does not match configured world".into());}
        let registry=PumpRegistry::load(&root.join("pump-5023.tsv")).map_err(fail)?;let mut files=Vec::new();
        for (i,d) in DIMENSIONS.iter().enumerate(){if dim.is_some_and(|v|v!=i)||radius.is_some_and(|r|r.dim!=i){continue;}let dir=root.join(d).join("region");let entries=match fs::read_dir(&dir){Ok(v)=>v,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>continue,Err(e)=>return Err(fail(e))};
            for entry in entries{let entry=entry.map_err(fail)?;if !entry.file_type().map_err(fail)?.is_file(){continue;}let path=entry.path();let Some((x,z))=filename(&path)else{continue;};if radius.is_some_and(|r|!r.intersects_region(x,z)){continue;}if files.len()>=MAX_INPUTS{return Err("Too many staged region files".into());}files.push(Input{dim:i,x,z,path,attempt:0});}
        }
        if files.is_empty(){return Err("No staged .pump terrain regions match this render. See docs/pump-plugin-offline.md".into());}
        files.sort_by_key(|v|(v.dim,v.x,v.z));let total=files.len();Ok(Self{files:files.into(),current:None,registry,radius,scanned:0,rendered:0,errors:0,regions_done:0,regions_total:total,last_error:None,retries:0,skip_cached:false,skipped:0,selected_dim:dim})
    }
    pub fn skip_existing(&mut self){self.skip_cached=true;}
    pub fn prioritize(&mut self,centers:[Option<(i32,i32)>;3]){
        self.files.make_contiguous().sort_by_key(|v|{let (x,z)=centers[v.dim].unwrap_or((0,0));let dx=i64::from(v.x)-i64::from(x.div_euclid(32));let dz=i64::from(v.z)-i64::from(z.div_euclid(32));(v.dim,dx*dx+dz*dz,v.x,v.z)});
    }
    pub fn checkpoint(&self,world:&str,paused:bool)->serde_json::Value{
        let pending:Vec<_>=self.current.iter().map(|c|&c.input).chain(self.files.iter()).map(|i|[i.dim as i64,i.x as i64,i.z as i64]).collect();
        serde_json::json!({"version":1,"world":world,"dimension":self.selected_dim,"radius":self.radius.map(|r|[r.dim as i64,r.x as i64,r.z as i64,r.blocks as i64]),"pending":pending,"regions_total":self.regions_total,"regions_done":self.regions_done,"rendered":self.rendered,"scanned":self.scanned,"skipped":self.skipped,"errors":self.errors,"retries":self.retries,"last_error":self.last_error,"skip_cached":self.skip_cached,"paused":paused})
    }
    pub fn restore(root:&Path,world:&str,v:&serde_json::Value)->Result<Self,String>{
        if v["version"].as_u64()!=Some(1)||v["world"].as_str()!=Some(world){return Err("Checkpoint version/world mismatch".into());}
        let dim=v["dimension"].as_u64().map(|d|d as usize);if dim.is_some_and(|d|d>=3){return Err("Invalid checkpoint dimension".into());}
        let radius=if v["radius"].is_null(){None}else{let a=v["radius"].as_array().ok_or("Invalid checkpoint radius")?;if a.len()!=4{return Err("Invalid checkpoint radius".into());}let get=|i:usize|a[i].as_i64().and_then(|n|i32::try_from(n).ok()).ok_or("Invalid checkpoint radius");let d=get(0)?;let blocks=get(3)?;if !(0..3).contains(&d)||!(1..=10000).contains(&blocks){return Err("Invalid checkpoint radius".into());}Some(Radius{dim:d as usize,x:get(1)?,z:get(2)?,blocks})};
        let mut job=Self::new(root,world,dim,radius)?;
        let pending=v["pending"].as_array().ok_or("Invalid checkpoint pending list")?;if pending.len()>MAX_INPUTS{return Err("Checkpoint too large".into());}
        let mut available:std::collections::BTreeMap<_,_>=job.files.drain(..).map(|i|((i.dim as i64,i.x as i64,i.z as i64),i)).collect();
        for row in pending{let a=row.as_array().ok_or("Invalid checkpoint region")?;if a.len()!=3{return Err("Invalid checkpoint region".into());}let k=(a[0].as_i64().ok_or("Invalid region")?,a[1].as_i64().ok_or("Invalid region")?,a[2].as_i64().ok_or("Invalid region")?);job.files.push_back(available.remove(&k).ok_or("Checkpoint source region missing; verify world mounts")?);}
        job.regions_total=v["regions_total"].as_u64().ok_or("Missing checkpoint total")? as usize;job.regions_done=v["regions_done"].as_u64().unwrap_or(0);
        if job.regions_total>MAX_INPUTS||job.regions_done+job.files.len() as u64!=job.regions_total as u64{return Err("Inconsistent checkpoint region count".into());}
        job.rendered=v["rendered"].as_u64().unwrap_or(0);job.scanned=v["scanned"].as_u64().unwrap_or(0);job.skipped=v["skipped"].as_u64().unwrap_or(0);job.errors=v["errors"].as_u64().unwrap_or(0);job.retries=v["retries"].as_u64().unwrap_or(0);job.last_error=v["last_error"].as_str().map(str::to_owned);job.skip_cached=v["skip_cached"].as_bool().unwrap_or(false);Ok(job)
    }
    fn error(&mut self,message:String){self.errors=self.errors.saturating_add(1);tracing::warn!("MinedMap offline: {message}");self.last_error=Some(message);}
    fn retry(&mut self,mut input:Input,message:String){if input.attempt<2{input.attempt+=1;self.retries+=1;tracing::warn!("MinedMap source retry {}: {message}",input.path.display());self.files.push_back(input);}else{self.error(format!("{}: {message}",input.path.display()));self.regions_done+=1;}}
    pub fn status(&self)->serde_json::Value{serde_json::json!({"regions_done":self.regions_done,"regions_total":self.regions_total,"scanned":self.scanned,"rendered":self.rendered,"errors":self.errors,"retries":self.retries,"skipped":self.skipped,"last_error":self.last_error,"current_region":self.current.as_ref().map(|c|serde_json::json!({"dimension":DIMENSIONS[c.input.dim],"x":c.input.x,"z":c.input.z,"remaining":c.indices.len()}))})}
    /// A single region open or a single verified chunk per invocation.
    /// Returns true only after all matching staged region files are exhausted.
    pub fn step(&mut self,cache:&mut Cache,blocks:&BlockTypes,biomes:&BiomeTypes,nether_y:i32,atlas:&Atlas)->bool{
        if self.current.is_none(){
            let Some(input)=self.files.pop_front()else{return true;};
            let opened=(||->Result<(PumpRegion<fs::File>,Stamp),String>{let before=stamp(&input.path)?;let reader=PumpRegion::new(fs::File::open(&input.path).map_err(fail)?).map_err(fail)?;if stamp(&input.path)?!=before{return Err("Region changed while opening".into());}if (reader.x,reader.z)!=(input.x,input.z){return Err("Region header coordinates disagree".into());}Ok((reader,before))})();
            match opened{Ok((reader,stamp))=>{let indices=reader.chunk_indices().collect::<VecDeque<_>>();self.current=Some(Current{input,reader,indices,stamp});},Err(e)=>self.retry(input,e)}return false;
        }
        let Some(mut current)=self.current.take()else{return false;};
        if stamp(&current.input.path).ok()!=Some(current.stamp){self.retry(current.input,"Region changed during render".into());return false;}
        let Some(slot)=current.indices.pop_front()else{self.regions_done+=1;return false;};
        let key=Key{dim:current.input.dim,x:current.input.x*32+(slot%32) as i32,z:current.input.z*32+(slot/32) as i32};
        if self.radius.is_none_or(|r|r.contains(key)){
            if self.skip_cached && cache.has(key){self.skipped+=1;self.current=Some(current);return false;}
            let raw=current.reader.read_raw_chunk(slot).map_err(fail).and_then(|v|v.ok_or_else(||"Missing terrain chunk record".into()));
            if stamp(&current.input.path).ok()!=Some(current.stamp){self.retry(current.input,"Region changed while reading a chunk".into());return false;}
            self.scanned+=1;
            let result=(||->Result<(),String>{
                let raw=raw?;
                let data=if raw.starts_with(b"PCHK"){self.registry.decode(&raw,key.x,key.z).map_err(fail)?}else if raw.first()==Some(&10){fastnbt::from_bytes::<de::Chunk>(&raw).map_err(fail)?}else{return Err("Unsupported staged chunk payload".into());};
                let (map,light,grid)=render(&data,key,blocks,biomes,nether_y,atlas)?;cache.save(key,&map,&light,&grid)
            })();
            match result{Ok(())=>self.rendered+=1,Err(e)=>self.error(format!("{} chunk ({},{}): {e}",DIMENSIONS[key.dim],key.x,key.z))}
        }
        self.current=Some(current);false
    }
}
fn png(image:DynamicImage)->Result<Vec<u8>,String>{let mut out=Cursor::new(Vec::new());image.write_to(&mut out,ImageFormat::Png).map_err(fail)?;Ok(out.into_inner())}
// Names for the cursor footer come from the original modern biome palette,
// never by guessing a biome from its colour. Legacy chunks keep an empty name.
fn biome_name(data:&de::Chunk,y:i32,x:usize,z:usize)->Option<String>{
    let de::ChunkVariant::V1_18{sections,..}=&data.chunk else{return None;};let section=sections.iter().find(|s|s.y==y.div_euclid(16))?;let de::SectionV1_18Variant::V1_18{biomes,..}=&section.section else{return None;};
    if biomes.palette.len()==1{return biomes.palette.first().cloned();}let n=biomes.palette.len();if !(2..=64).contains(&n){return None;}let bits=(usize::BITS-(n-1).leading_zeros()) as usize;let per=64/bits;let i=(y.rem_euclid(16) as usize/4)*16+(z/4)*4+x/4;let packed=biomes.data.as_ref()?;let word=*packed.get(i/per)? as u64;let index=(word>>((i%per)*bits))&((1u64<<bits)-1);biomes.palette.get(index as usize).cloned()
}
// Exact modern palette entry at the selected surface; legacy data falls back to flat colours.
fn block_name(data:&de::Chunk,y:i32,x:usize,z:usize)->Option<String>{
    let de::ChunkVariant::V1_18{sections,..}=&data.chunk else{return None;};
    let section=sections.iter().find(|s|s.y==y.div_euclid(16))?;
    let de::SectionV1_18Variant::V1_18{block_states,..}=&section.section else{return None;};
    let n=block_states.palette.len();if !(1..=4096).contains(&n){return None;}
    let idx=if n==1{0}else{let bits=((usize::BITS-(n-1).leading_zeros()) as usize).max(4);let per=64/bits;let i=y.rem_euclid(16) as usize*256+z*16+x;let word=*block_states.data.as_ref()?.get(i/per)? as u64;((word>>((i%per)*bits))&((1u64<<bits)-1)) as usize};
    Some(block_states.palette.get(idx)?.as_ref().to_owned())
}
fn render(data:&de::Chunk,key:Key,blocks:&BlockTypes,biomes:&BiomeTypes,nether_y:i32,atlas:&Atlas)->Result<(Vec<u8>,Vec<u8>,Vec<String>),String>{
    let (chunk,_unknown)=world::chunk::Chunk::new(data,blocks,biomes).map_err(fail)?;
    let mut layer=LayerData::default();let mut list:Vec<Biome>=Vec::new();let mut names=vec![String::new();256];let mut surface_names=vec![String::new();256];let mut gap=[key.dim!=1;256];let mut complete=[false;256];let mut previous_y=if key.dim==1{Some(nether_y.div_euclid(16)+1)}else{None};
    let air=[blocks.get("minecraft:air"),blocks.get("minecraft:cave_air"),blocks.get("minecraft:void_air")];
    for section in chunk.sections().rev(){
        let sy=section.y.0;if key.dim==1&&sy>nether_y.div_euclid(16){continue;}if key.dim==1&&previous_y.is_some_and(|p|p>sy+1){gap.fill(true);}previous_y=Some(sy);
        for y in BlockY::iter().rev(){let height=BlockHeight::new(section.y,y).map_err(fail)?;if key.dim==1&&height.0>nether_y{continue;}
            for z in BlockZ::iter(){for x in BlockX::iter(){let xz=LayerBlockCoords{x,z};let i=xz.offset();if complete[i]{continue;}let coords=SectionBlockCoords{xz,y};let block=section.section.block_at(coords).map_err(fail)?;
                if !gap[i]{if block.is_some_and(|b|air.iter().flatten().any(|a|std::ptr::eq(b,*a))){gap[i]=true;}else{continue;}}
                if let Some(b)=block.filter(|b|b.block_color.is(BlockFlag::Opaque)){
                    if layer.blocks[xz].is_none(){layer.blocks[xz]=Some(b.block_color);let biome=*section.biomes.biome_at(section.y,coords).map_err(fail)?;let idx=if let Some(i)=list.iter().position(|v|*v==biome){i}else{list.push(biome);list.len()-1};layer.biomes[xz]=NonZeroU16::new((idx+1) as u16);names[i]=biome_name(data,height.0,x.0 as usize,z.0 as usize).unwrap_or_default();if atlas.scale()>1{surface_names[i]=block_name(data,height.0,x.0 as usize,z.0 as usize).unwrap_or_default();}}
                    if !b.block_color.is(BlockFlag::Water){layer.depths[xz]=Some(height);complete[i]=true;}
                }else if layer.blocks[xz].is_none(){layer.block_light[xz]=section.block_light.block_light_at(coords);}
            }}
        }
        if complete.iter().all(|v|*v){break;}
    }
    let coords=ChunkCoords{x:ChunkX::new(key.x.rem_euclid(32)),z:ChunkZ::new(key.z.rem_euclid(32))};let mut region=ProcessedRegion::default();region.biome_list=list;region.chunks[coords]=Some(Box::new(ProcessedChunk{blocks:layer.blocks,biomes:layer.biomes,depths:layer.depths}));
    let map=render_map_chunk(&region,coords);let map=atlas.apply(map,&region.chunks[coords].as_ref().expect("inserted chunk"),&surface_names);let light=render_chunk_lightmap(layer.block_light);Ok((png(DynamicImage::ImageRgba8(map))?,png(DynamicImage::ImageLumaA8(light))?,names))
}
#[cfg(test)]mod tests{use super::*;#[test]fn radius_boundaries(){let r=Radius{dim:0,x:0,z:0,blocks:16};assert!(r.contains(Key{dim:0,x:-1,z:0}));assert!(r.contains(Key{dim:0,x:1,z:0}));assert!(!r.contains(Key{dim:0,x:1,z:1}));assert!(!r.contains(Key{dim:1,x:0,z:0}));assert!(r.intersects_region(-1,0));assert!(!r.intersects_region(1,0));}}
