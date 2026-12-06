//! Private, bounded tile cache; only validated keys can be used as filenames.
use std::{collections::BTreeMap, fs, io::{Read, Write}, path::{Path,PathBuf}};
pub const DIMENSIONS:[&str;3]=["overworld","the_nether","the_end"];
const MAX_TILES:usize=65536;
const MAX_PNG:usize=65536;
const MAX_BIOMES:usize=32768;
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord,Hash)]
pub struct Key {pub dim:usize,pub x:i32,pub z:i32}
impl Key {pub fn new(dim:&str,x:&str,z:&str)->Option<Self>{let dim=DIMENSIONS.iter().position(|v|*v==dim)?;let x=x.parse::<i32>().ok()?;let z=z.parse::<i32>().ok()?;if x.unsigned_abs()>1_875_000||z.unsigned_abs()>1_875_000{return None;}Some(Self{dim,x,z})}}
pub struct Cache {root:PathBuf,index:BTreeMap<Key,u64>,revision:u64}
impl Cache {
    pub fn open(root:&Path,world:&str,nether_y:i32)->Result<Self,String>{
        if world.len()>100{return Err("World ID too long".into());}
        let encoded:String=world.as_bytes().iter().map(|b|format!("{b:02x}")).collect();
        let root=root.join(format!("tiles-v1-n{nether_y}")).join(encoded);
        let mut index=BTreeMap::new();
        for (dim,name) in DIMENSIONS.iter().enumerate(){
            let dir=root.join(name);fs::create_dir_all(&dir).map_err(|e|e.to_string())?;
            for entry in fs::read_dir(&dir).map_err(|e|e.to_string())? {
                let entry=entry.map_err(|e|e.to_string())?;if !entry.file_type().map_err(|e|e.to_string())?.is_file(){continue;}
                let name=entry.file_name();let Some(name)=name.to_str().and_then(|n|n.strip_suffix(".tile")) else{continue;};let Some((x,z))=name.split_once('_')else{continue;};
                if let Some(key)=Key::new(DIMENSIONS[dim],x,z){if index.len()>=MAX_TILES{return Err("Cache tile limit exceeded".into());}index.insert(key,1);}
            }
        }
        Ok(Self{root,index,revision:1})
    }
    fn path(&self,k:Key)->PathBuf{self.root.join(DIMENSIONS[k.dim]).join(format!("{}_{}.tile",k.x,k.z))}
    pub fn has(&self,k:Key)->bool{self.index.contains_key(&k)}
    pub fn count(&self,dim:usize)->usize{self.index.keys().filter(|k|k.dim==dim).count()}
    pub fn center(&self,dim:usize)->Option<(i32,i32)>{self.index.keys().find(|k|k.dim==dim).map(|k|(k.x,k.z))}
    pub fn save(&mut self,k:Key,map:&[u8],light:&[u8],biomes:&[String])->Result<(),String>{
        if map.len()>MAX_PNG||light.len()>MAX_PNG{return Err("Oversize PNG".into());}
        if !self.has(k)&&self.index.len()>=MAX_TILES{return Err("Cache tile limit reached".into());}
        if biomes.len()!=256{return Err("Invalid biome grid".into());}
        let grid=serde_json::to_vec(biomes).map_err(|e|e.to_string())?;if grid.len()>MAX_BIOMES{return Err("Oversize biome grid".into());}
        let path=self.path(k);let tmp=path.with_extension("tmp");
        let mut bytes=Vec::with_capacity(8+map.len()+light.len());bytes.extend_from_slice(&(map.len() as u32).to_be_bytes());bytes.extend_from_slice(&(light.len() as u32).to_be_bytes());bytes.extend_from_slice(map);bytes.extend_from_slice(light);bytes.extend_from_slice(&grid);
        if let Ok(f)=fs::File::open(&path){let mut old=Vec::new();if f.take((8+2*MAX_PNG+MAX_BIOMES+1) as u64).read_to_end(&mut old).is_ok()&&old==bytes{return Ok(());}}
        let result=(||->std::io::Result<()>{let mut f=fs::File::create(&tmp)?;f.write_all(&bytes)?;f.flush()?;drop(f);fs::rename(&tmp,&path)})();
        if let Err(e)=result{let _=fs::remove_file(tmp);return Err(e.to_string());}
        self.revision=self.revision.saturating_add(1);self.index.insert(k,self.revision);Ok(())
    }
    pub fn image(&self,k:Key,light:bool)->Option<Vec<u8>>{
        if !self.has(k){return None;}let f=fs::File::open(self.path(k)).ok()?;let mut data=Vec::new();f.take((8+2*MAX_PNG+MAX_BIOMES+1) as u64).read_to_end(&mut data).ok()?;
        let a=u32::from_be_bytes(data.get(0..4)?.try_into().ok()?) as usize;let b=u32::from_be_bytes(data.get(4..8)?.try_into().ok()?) as usize;
        if a>MAX_PNG||b>MAX_PNG||data.len()<8+a+b||data.len()>8+a+b+MAX_BIOMES{return None;}
        let png=if light{&data[8+a..8+a+b]}else{&data[8..8+a]};if !png.starts_with(b"\x89PNG\r\n\x1a\n"){return None;}Some(png.to_vec())
    }
    pub fn biome(&self,k:Key,x:usize,z:usize)->Option<String>{
        if !self.has(k)||x>=16||z>=16{return None;}
        let mut data=Vec::new();fs::File::open(self.path(k)).ok()?.take((8+2*MAX_PNG+MAX_BIOMES+1) as u64).read_to_end(&mut data).ok()?;
        let a=u32::from_be_bytes(data.get(0..4)?.try_into().ok()?) as usize;let b=u32::from_be_bytes(data.get(4..8)?.try_into().ok()?) as usize;
        if a>MAX_PNG||b>MAX_PNG||data.len()>8+a+b+MAX_BIOMES{return None;}
        let grid:Vec<String>=serde_json::from_slice(data.get(8+a+b..)?).ok()?;
        if grid.len()!=256{return None;}grid.get(z*16+x).filter(|s|!s.is_empty()).cloned()
    }
    pub fn viewport(&self,lo:Key,hi:Key)->serde_json::Value{
        if lo.dim!=hi.dim||hi.x<lo.x||hi.z<lo.z||hi.x-lo.x>256||hi.z-lo.z>256{return serde_json::json!({"tiles":[],"limited":true});}
        let mut tiles=Vec::new();let mut limited=false;
        for (k,v) in self.index.range(Key{dim:lo.dim,x:lo.x,z:i32::MIN}..=Key{dim:hi.dim,x:hi.x,z:i32::MAX}){
            if k.z<lo.z||k.z>hi.z{continue;}if tiles.len()>=2048{limited=true;break;}tiles.push((k.x,k.z,*v));
        }
        serde_json::json!({"tiles":tiles,"limited":limited})
    }
}
#[cfg(test)]mod tests{use super::*;#[test]fn keys(){assert!(Key::new("the_nether","-1","0").is_some());assert!(Key::new("../data","0","0").is_none());assert!(Key::new("overworld","../0","0").is_none());assert!(Key::new("overworld","2000000","0").is_none());}}

#[cfg(all(test,not(target_arch="wasm32")))]
mod persistence_tests {
    use super::*;
    #[test]
    fn save_reopen_and_validate() {
        let root=std::env::temp_dir().join(format!("minedmap-cache-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let key=Key{dim:1,x:-2,z:5};
        let map=b"\x89PNG\r\n\x1a\nmap";let light=b"\x89PNG\r\n\x1a\nlight";
        let mut c=Cache::open(&root,"test",127).unwrap();
        let grid=vec!["minecraft:plains".to_owned();256];c.save(key,map,light,&grid).unwrap();let rev=c.revision;c.save(key,map,light,&grid).unwrap();assert_eq!(rev,c.revision);
        assert_eq!(c.image(key,false).as_deref(),Some(map.as_slice()));assert_eq!(c.image(key,true).as_deref(),Some(light.as_slice()));
        let view=c.viewport(Key{dim:1,x:-3,z:4},Key{dim:1,x:-1,z:6});assert_eq!(view["tiles"].as_array().unwrap().len(),1);
        let c=Cache::open(&root,"test",127).unwrap();assert_eq!(c.count(1),1);assert_eq!(c.biome(key,15,15).as_deref(),Some("minecraft:plains"));assert_eq!(c.image(key,false).as_deref(),Some(map.as_slice()));
        fs::write(c.path(key),b"broken").unwrap();assert!(c.image(key,false).is_none());
        fs::remove_dir_all(root).unwrap();
    }
}
