//! Demand-driven 256px tile pyramid over the packed chunk cache.
use super::*;
use image::{RgbaImage,DynamicImage,imageops::{self,FilterType}};
const MAX_TILES:usize=192;
const MAX_QUEUE:usize=96;
const MAX_LEVEL:u8=8;
#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
struct ZoomKey{dim:usize,level:u8,x:i32,z:i32}
impl ZoomKey{
    fn children(self)->[Self;4]{std::array::from_fn(|i|Self{dim:self.dim,level:self.level-1,x:self.x*2+(i%2) as i32,z:self.z*2+(i/2) as i32})}
    fn bounds(self)->(i32,i32,i32,i32){let n=4i32<<self.level;(self.x*n,self.z*n,self.x*n+n-1,self.z*n+n-1)}
    fn valid(self)->bool{self.dim<3&&self.level<=MAX_LEVEL&&self.x.unsigned_abs()<=468751u32/(1u32<<self.level)+1&&self.z.unsigned_abs()<=468751u32/(1u32<<self.level)+1}
}
struct Tile{source:u32,version:String,map:Vec<u8>,light:Vec<u8>,used:u64}
#[derive(Default)]pub(super) struct Pyramid{tiles:BTreeMap<ZoomKey,Tile>,queue:VecDeque<ZoomKey>,clock:u64}
fn source(cache:&Cache,k:ZoomKey)->u32{
    if !k.valid(){return 0;}let (x0,z0,x1,z1)=k.bounds();let mut rev=0;
    if k.level<=3{for z in z0..=z1{for x in x0..=x1{if let Some(e)=cache.entry(Key{dim:k.dim,x,z}){rev=rev.max(e.revision);}}}}
    else{let lo=RegionKey{dim:k.dim,x:x0.div_euclid(32),z:i32::MIN};let hi=RegionKey{dim:k.dim,x:x1.div_euclid(32),z:i32::MAX};for (r,v) in cache.regions.range(lo..=hi){if r.z>=z0.div_euclid(32)&&r.z<=z1.div_euclid(32)&&v.count>0{rev=rev.max(v.revision);}}}rev
}
fn resize(img:&RgbaImage,n:u32)->RgbaImage{if img.width()==n&&img.height()==n{img.clone()}else{imageops::resize(img,n,n,if img.width()>n{FilterType::Triangle}else{FilterType::Nearest})}}
fn png(img:RgbaImage)->Result<Vec<u8>,String>{png_bytes(DynamicImage::ImageRgba8(img))}
impl Pyramid{
    fn touch(&mut self,k:ZoomKey){self.clock=self.clock.saturating_add(1);if let Some(t)=self.tiles.get_mut(&k){t.used=self.clock;}}
    fn enqueue(&mut self,k:ZoomKey){if !self.queue.contains(&k)&&self.queue.len()<MAX_QUEUE{self.queue.push_back(k);}}
    pub(super) fn clear(&mut self,dim:usize){self.tiles.retain(|k,_|k.dim!=dim);self.queue.retain(|k|k.dim!=dim);}
    pub(super) fn index(&mut self,cache:&Cache,dim:usize,level:u8,x0:i32,z0:i32,x1:i32,z1:i32)->serde_json::Value{
        let valid=|x,z|ZoomKey{dim,level,x,z}.valid();if !valid(x0,z0)||!valid(x1,z1)||x1<x0||z1<z0||i64::from(x1-x0+1)*i64::from(z1-z0+1)>256{return serde_json::json!({"tiles":[],"pending":0,"limited":true});}
        let mut keys=Vec::new();for z in z0..=z1{for x in x0..=x1{keys.push(ZoomKey{dim,level,x,z});}}
        let cx=(x0+x1)/2;let cz=(z0+z1)/2;keys.sort_by_key(|k|(k.x-cx).abs().max((k.z-cz).abs()));
        let mut tiles=Vec::new();let mut absent=Vec::new();let mut pending=0;for k in keys{let s=source(cache,k);if s==0{absent.push([k.x,k.z]);continue;}self.touch(k);let stale=self.tiles.get(&k).is_none_or(|t|t.source!=s);if let Some(t)=self.tiles.get(&k){tiles.push(serde_json::json!([k.x,k.z,t.version]));}if stale{pending+=1;self.enqueue(k);}}
        serde_json::json!({"tiles":tiles,"absent":absent,"pending":pending,"limited":false})
    }
    pub(super) fn image(&mut self,dim:usize,level:u8,x:i32,z:i32,light:bool)->Option<Vec<u8>>{let k=ZoomKey{dim,level,x,z};if !k.valid(){return None;}self.touch(k);let t=self.tiles.get(&k)?;Some(if light{&t.light}else{&t.map}.clone())}
    // Descend one dirty branch at a time; missing children are transparent.
    fn next(&mut self,cache:&Cache,k:ZoomKey,pinned:&mut BTreeSet<ZoomKey>)->Option<(ZoomKey,u32)>{let rev=source(cache,k);if rev==0{return None;}self.touch(k);if self.tiles.contains_key(&k){pinned.insert(k);}if self.tiles.get(&k).is_some_and(|t|t.source==rev){return None;}if k.level>0{for c in k.children(){if self.tiles.contains_key(&c){pinned.insert(c);}}for c in k.children(){if let Some(v)=self.next(cache,c,pinned){return Some(v);}}}Some((k,rev))}
    fn build(&mut self,cache:&Cache,k:ZoomKey,rev:u32,pinned:&BTreeSet<ZoomKey>)->Result<(),String>{
        let mut map=RgbaImage::new(256,256);let mut light=RgbaImage::new(256,256);
        if k.level==0{let (x0,z0,_,_)=k.bounds();for dz in 0..4{for dx in 0..4{let c=Key{dim:k.dim,x:x0+dx,z:z0+dz};let Some(raw)=cache.raw(c)else{continue;};let Some((a,b,_))=split(&raw)else{continue;};if let Some(a)=small_png(a){imageops::replace(&mut map,&resize(&a.to_rgba8(),64),i64::from(dx*64),i64::from(dz*64));}if let Some(b)=small_png(b){imageops::replace(&mut light,&resize(&b.to_rgba8(),64),i64::from(dx*64),i64::from(dz*64));}}}}
        else{for (i,c) in k.children().into_iter().enumerate(){if source(cache,c)==0{continue;}self.touch(c);let t=self.tiles.get(&c).ok_or("Missing pyramid child")?;let a=image::load_from_memory_with_format(&t.map,image::ImageFormat::Png).map_err(err)?.to_rgba8();let b=image::load_from_memory_with_format(&t.light,image::ImageFormat::Png).map_err(err)?.to_rgba8();imageops::replace(&mut map,&resize(&a,128),(i%2*128) as i64,(i/2*128) as i64);imageops::replace(&mut light,&resize(&b,128),(i%2*128) as i64,(i/2*128) as i64);}}
        let map=png(map)?;let light=png(light)?;let version=format!("{:016x}{:016x}",xxh64(&map,0),xxh64(&light,0));self.clock=self.clock.saturating_add(1);
        if !self.tiles.contains_key(&k)&&self.tiles.len()>=MAX_TILES{if let Some(old)=self.tiles.iter().filter(|(k,_)|!pinned.contains(*k)).min_by_key(|(_,t)|t.used).map(|(k,_)|*k){self.tiles.remove(&old);}}
        self.tiles.insert(k,Tile{source:rev,version,map,light,used:self.clock});Ok(())
    }
    pub(super) fn step(&mut self,cache:&Cache){let Some(root)=self.queue.pop_front()else{return;};let mut pinned=BTreeSet::new();if let Some((k,rev))=self.next(cache,root,&mut pinned){match self.build(cache,k,rev,&pinned){Ok(())=>{if k!=root{self.queue.push_front(root);}},Err(e)=>tracing::warn!("MinedMap pyramid: {e}")}}}
}
#[cfg(test)]mod tests{use super::*;#[test]fn negative_children(){let k=ZoomKey{dim:0,level:2,x:-1,z:-1};assert_eq!(k.bounds(),(-16,-16,-1,-1));assert_eq!(k.children()[3].bounds(),(-8,-8,-1,-1));}#[test]fn partial_tile(){let root=std::env::temp_dir().join(format!("mm-pyramid-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));let mut cache=Cache::open(&root,"test",127).unwrap();let m=png(RgbaImage::from_pixel(16,16,image::Rgba([255,0,0,255]))).unwrap();let l=png(RgbaImage::new(16,16)).unwrap();cache.save(Key{dim:0,x:-1,z:-1},&m,&l,&vec![String::new();256]).unwrap();let mut p=Pyramid::default();let k=ZoomKey{dim:0,level:1,x:-1,z:-1};p.enqueue(k);for _ in 0..4{p.step(&cache);}let t=p.tiles.get(&k).unwrap();let img=image::load_from_memory(&t.map).unwrap().to_rgba8();assert_eq!(img.dimensions(),(256,256));assert_eq!(img.get_pixel(255,255).0,[255,0,0,255]);assert_eq!(img.get_pixel(0,0).0,[0,0,0,0]);fs::remove_dir_all(root).unwrap();}}
