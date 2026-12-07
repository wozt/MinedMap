//! Demand-driven 256px tile pyramid over the packed chunk cache.
use super::*;
use image::{RgbaImage,DynamicImage,imageops::{self,FilterType}};
const MAX_TILES:usize=192;
// ZOOM_WEBP_0031: no disk quota; only redundant finest composites are pruned.
fn zoom_quality(level:u8)->u8{match level{0..=1=>85,2..=3=>75,_=>70}}
fn is_webp(bytes:&[u8])->bool{bytes.starts_with(b"RIFF")&&bytes.get(8..12)==Some(b"WEBP".as_slice())}
fn zoom_map(img:&RgbaImage,level:u8)->Result<Vec<u8>,String>{
    tola_webp::encode_rgba(img.as_raw(),img.width(),img.height(),zoom_quality(level))
        .map_err(|e|format!("WebP zoom encode: {e:?}"))
}
fn zoom_decode(bytes:&[u8])->Result<RgbaImage,String>{
    let format=if is_webp(bytes){image::ImageFormat::WebP}else{image::ImageFormat::Png};
    image::load_from_memory_with_format(bytes,format).map(|i|i.to_rgba8()).map_err(err)
}
fn full_level_one(cache:&Cache,k:ZoomKey)->bool{
    if k.level!=1||!k.valid(){return false;}
    let (x0,z0,x1,z1)=k.bounds();
    (z0..=z1).all(|z|(x0..=x1).all(|x|cache.entry(Key{dim:k.dim,x,z}).is_some()))
}
fn level_one_parent(k:ZoomKey)->ZoomKey{ZoomKey{dim:k.dim,level:1,x:k.x.div_euclid(2),z:k.z.div_euclid(2)}}
const MAX_DISK_TILE:usize=2*1024*1024;
const MAX_QUEUE:usize=96;
const MAX_LEVEL:u8=8;
#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
struct ZoomKey{dim:usize,level:u8,x:i32,z:i32}
impl ZoomKey{
    fn children(self)->[Self;4]{std::array::from_fn(|i|Self{dim:self.dim,level:self.level-1,x:self.x*2+(i%2) as i32,z:self.z*2+(i/2) as i32})}
    fn bounds(self)->(i32,i32,i32,i32){let n=4i32<<self.level;(self.x*n,self.z*n,self.x*n+n-1,self.z*n+n-1)}
    fn valid(self)->bool{self.dim<3&&self.level<=MAX_LEVEL&&self.x.unsigned_abs()<=468751u32/(1u32<<self.level)+1&&self.z.unsigned_abs()<=468751u32/(1u32<<self.level)+1}
}
// ZOOM_QUALITY_0033_1: lossless intermediate RGBA
struct Tile{source:u32,version:String,map:Vec<u8>,light:Vec<u8>,used:u64,rgba:Option<(RgbaImage,RgbaImage)>}
#[derive(Default)]pub(super) struct Pyramid{tiles:BTreeMap<ZoomKey,Tile>,queue:VecDeque<ZoomKey>,clock:u64, built:u64, errors:u64, last_error:Option<String>,warm_cursor:Option<(RegionKey,usize)>}
fn source(cache:&Cache,k:ZoomKey)->u32{
    if !k.valid(){return 0;}let (x0,z0,x1,z1)=k.bounds();let mut rev=0;
    if k.level<=3{for z in z0..=z1{for x in x0..=x1{if let Some(e)=cache.entry(Key{dim:k.dim,x,z}){rev=rev.max(e.revision);}}}}
    else{let lo=RegionKey{dim:k.dim,x:x0.div_euclid(32),z:i32::MIN};let hi=RegionKey{dim:k.dim,x:x1.div_euclid(32),z:i32::MAX};for (r,v) in cache.regions.range(lo..=hi){if r.z>=z0.div_euclid(32)&&r.z<=z1.div_euclid(32)&&v.count>0{rev=rev.max(v.revision);}}}rev
}
fn resize(img:&RgbaImage,n:u32)->RgbaImage{if img.width()==n&&img.height()==n{img.clone()}else{imageops::resize(img,n,n,if img.width()>n{FilterType::Lanczos3}else{FilterType::Nearest})}}
fn png(img:RgbaImage)->Result<Vec<u8>,String>{png_bytes(DynamicImage::ImageRgba8(img))}
impl Pyramid{
    fn disk_path(cache:&Cache,k:ZoomKey)->PathBuf{cache.root.join("zoom-v1").join(DIMENSIONS[k.dim]).join(k.level.to_string()).join(format!("{}_{}.bin",k.x,k.z))}
    fn load_disk(&mut self,cache:&Cache,k:ZoomKey){
        if self.tiles.contains_key(&k){return;}
        let Ok(f)=fs::File::open(Self::disk_path(cache,k))else{return;};
        let mut bytes=Vec::new();if f.take((MAX_DISK_TILE+1) as u64).read_to_end(&mut bytes).is_err()||bytes.len()<24||bytes.len()>MAX_DISK_TILE{return;}
        if &bytes[..4]!=b"MMZ1"{return;}
        let n=u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
        if n==0||n>=bytes.len()-16{return;}
        let payload=&bytes[16..];if xxh64(payload,0)!=u64::from_be_bytes(bytes[8..16].try_into().unwrap()){return;}
        let (map,light)=payload.split_at(n);if !(is_webp(map)||map.starts_with(b"\x89PNG\r\n\x1a\n"))||!light.starts_with(b"\x89PNG\r\n\x1a\n"){return;}
        let version=format!("{:016x}{:016x}",xxh64(map,0),xxh64(light,0));
        if self.tiles.len()>=MAX_TILES{if let Some(old)=self.tiles.iter().min_by_key(|(_,t)|t.used).map(|(k,_)|*k){self.tiles.remove(&old);}}
        self.clock=self.clock.saturating_add(1);self.tiles.insert(k,Tile{source:0,version,map:map.to_vec(),light:light.to_vec(),used:self.clock,rgba:None});
    }
    fn persist(cache:&Cache,k:ZoomKey,map:&[u8],light:&[u8])->Result<(),String>{
        let path=Self::disk_path(cache,k);fs::create_dir_all(path.parent().ok_or("Missing zoom directory")?).map_err(err)?;
        let mut payload=Vec::with_capacity(map.len()+light.len());payload.extend_from_slice(map);payload.extend_from_slice(light);
        if payload.len()+16>MAX_DISK_TILE{return Err("Oversize zoom tile".into());}
        let tmp=path.with_extension("tmp");let mut f=fs::File::create(&tmp).map_err(err)?;f.write_all(b"MMZ1").map_err(err)?;f.write_all(&(map.len() as u32).to_be_bytes()).map_err(err)?;f.write_all(&xxh64(&payload,0).to_be_bytes()).map_err(err)?;f.write_all(&payload).map_err(err)?;f.flush().map_err(err)?;drop(f);fs::rename(tmp,path).map_err(err)
    }
    pub(super) fn diagnostics(&self)->serde_json::Value{serde_json::json!({"queued":self.queue.len(),"resident":self.tiles.len(),"built":self.built,"errors":self.errors,"last_error":self.last_error})}
    // A full 8x8-chunk parent can replace the four derived fine files.
    // Never delete source archives, incomplete-zone files, or higher levels.
    fn prune_fine(cache:&Cache,parent:ZoomKey){
        if !full_level_one(cache,parent){return;}
        for child in parent.children(){let p=Self::disk_path(cache,child);
            if let Err(e)=fs::remove_file(p){if e.kind()!=io::ErrorKind::NotFound{tracing::warn!("MinedMap zoom prune: {e}");}}
        }
    }
    fn persist_or_aggregate(cache:&Cache,k:ZoomKey,map:&[u8],light:&[u8])->Result<(),String>{
        if k.level==0{
            let parent=level_one_parent(k);
            if full_level_one(cache,parent)&&Self::disk_path(cache,parent).is_file(){
                // The aggregate exists; source MMR remains the detailed fallback.
                return Ok(());
            }
        }
        Self::persist(cache,k,map,light)?;
        if k.level==1{Self::prune_fine(cache,k);}
        Ok(())
    }
    fn touch(&mut self,k:ZoomKey){self.clock=self.clock.saturating_add(1);if let Some(t)=self.tiles.get_mut(&k){t.used=self.clock;}}
    fn enqueue(&mut self,k:ZoomKey){if !self.queue.contains(&k)&&self.queue.len()<MAX_QUEUE{self.queue.push_back(k);}}
    pub(super) fn clear(&mut self,dim:usize){self.tiles.retain(|k,_|k.dim!=dim);self.queue.retain(|k|k.dim!=dim);}
    pub(super) fn index(&mut self,cache:&Cache,dim:usize,level:u8,x0:i32,z0:i32,x1:i32,z1:i32)->serde_json::Value{
        let valid=|x,z|ZoomKey{dim,level,x,z}.valid();if !valid(x0,z0)||!valid(x1,z1)||x1<x0||z1<z0||i64::from(x1-x0+1)*i64::from(z1-z0+1)>256{return serde_json::json!({"tiles":[],"pending":0,"limited":true});}
        let mut keys=Vec::new();for z in z0..=z1{for x in x0..=x1{keys.push(ZoomKey{dim,level,x,z});}}
        let cx=(x0+x1)/2;let cz=(z0+z1)/2;keys.sort_by_key(|k|(k.x-cx).abs().max((k.z-cz).abs()));
        let mut tiles=Vec::new();let mut absent=Vec::new();let mut pending=0;for k in keys{let s=source(cache,k);if s==0{absent.push([k.x,k.z]);continue;}self.load_disk(cache,k);self.touch(k);let stale=self.tiles.get(&k).is_none_or(|t|t.source!=s);if let Some(t)=self.tiles.get(&k){tiles.push(serde_json::json!([k.x,k.z,t.version]));}if stale{pending+=1;self.enqueue(k);}}
        serde_json::json!({"tiles":tiles,"absent":absent,"pending":pending,"limited":false})
    }
    pub(super) fn image(&mut self,cache:&Cache,dim:usize,level:u8,x:i32,z:i32,light:bool)->Option<Vec<u8>>{let k=ZoomKey{dim,level,x,z};if !k.valid()||source(cache,k)==0{return None;}self.load_disk(cache,k);self.touch(k);if self.tiles.get(&k).is_none_or(|t|t.source!=source(cache,k)){self.enqueue(k);}let t=self.tiles.get(&k)?;Some(if light{&t.light}else{&t.map}.clone())}
    // Descend one dirty branch at a time; missing children are transparent.
    fn next(&mut self,cache:&Cache,k:ZoomKey,pinned:&mut BTreeSet<ZoomKey>)->Option<(ZoomKey,u32)>{let rev=source(cache,k);if rev==0{return None;}self.touch(k);if self.tiles.contains_key(&k){pinned.insert(k);}if self.tiles.get(&k).is_some_and(|t|t.source==rev&&t.rgba.is_some()){return None;}if k.level>0{for c in k.children(){if self.tiles.contains_key(&c){pinned.insert(c);}}for c in k.children(){if let Some(v)=self.next(cache,c,pinned){return Some(v);}}}Some((k,rev))}
    fn build(&mut self,cache:&Cache,k:ZoomKey,rev:u32,pinned:&BTreeSet<ZoomKey>)->Result<(),String>{
        let mut map=RgbaImage::new(256,256);let mut light=RgbaImage::new(256,256);
        if k.level==0{let (x0,z0,_,_)=k.bounds();for dz in 0..4{for dx in 0..4{let c=Key{dim:k.dim,x:x0+dx,z:z0+dz};let Some(raw)=cache.raw(c)else{continue;};let Some((a,b,_))=split(&raw)else{continue;};if let Some(a)=small_png(a){imageops::replace(&mut map,&resize(&a.to_rgba8(),64),i64::from(dx*64),i64::from(dz*64));}if let Some(b)=small_png(b){imageops::replace(&mut light,&resize(&b.to_rgba8(),64),i64::from(dx*64),i64::from(dz*64));}}}}
        else{for (i,c) in k.children().into_iter().enumerate(){if source(cache,c)==0{continue;}self.touch(c);let t=self.tiles.get(&c).ok_or("Missing pyramid child")?;let (a,b)=t.rgba.as_ref().ok_or("Missing lossless pyramid child")?;imageops::replace(&mut map,&resize(a,128),(i%2*128) as i64,(i/2*128) as i64);imageops::replace(&mut light,&resize(b,128),(i%2*128) as i64,(i/2*128) as i64);}}
        let map_bytes=zoom_map(&map,k.level)?;let light_bytes=png(light.clone())?;let rgba=Some((map,light));let map=map_bytes;let light=light_bytes;let version=format!("{:016x}{:016x}",xxh64(&map,0),xxh64(&light,0));self.clock=self.clock.saturating_add(1);
        if !self.tiles.contains_key(&k)&&self.tiles.len()>=MAX_TILES{if let Some(old)=self.tiles.iter().filter(|(k,_)|!pinned.contains(*k)).min_by_key(|(_,t)|t.used).map(|(k,_)|*k){self.tiles.remove(&old);}}
        if let Err(e)=Self::persist_or_aggregate(cache,k,&map,&light){tracing::warn!("MinedMap zoom disk: {e}");}self.tiles.insert(k,Tile{source:rev,version,map,light,used:self.clock,rgba});Ok(())
    }
    fn warm_one(&mut self,cache:&Cache){
        use std::ops::Bound::{Excluded,Unbounded};
        let (r,i)=match self.warm_cursor{Some((r,i)) if i<21=>(r,i),Some((r,_))=>match cache.regions.range((Excluded(r),Unbounded)).next(){Some((&r,_))=>(r,0),None=>{self.warm_cursor=None;return;}},None=>match cache.regions.keys().next(){Some(&r)=>(r,0),None=>return}};
        self.warm_cursor=Some((r,i+1));
        let (level,n,j)=if i<16{(1,4,i)}else if i<20{(2,2,i-16)}else{(3,1,0)};
        let k=ZoomKey{dim:r.dim,level,x:r.x*n+j as i32%n,z:r.z*n+j as i32/n};
        if source(cache,k)!=0&&!Self::disk_path(cache,k).is_file()&&!self.tiles.contains_key(&k){self.enqueue(k);}
    }
    pub(super) fn step(&mut self,cache:&Cache){if self.queue.is_empty(){self.warm_one(cache);}let Some(root)=self.queue.pop_front()else{return;};let mut pinned=BTreeSet::new();if let Some((k,rev))=self.next(cache,root,&mut pinned){match self.build(cache,k,rev,&pinned){Ok(())=>{self.built=self.built.saturating_add(1);if k!=root{self.queue.push_front(root);}},Err(e)=>{self.errors=self.errors.saturating_add(1);self.last_error=Some(e.clone());tracing::warn!("MinedMap pyramid: {e}");}}}}
}
#[cfg(test)]mod tests{use super::*;#[test]fn negative_children(){let k=ZoomKey{dim:0,level:2,x:-1,z:-1};assert_eq!(k.bounds(),(-16,-16,-1,-1));assert_eq!(k.children()[3].bounds(),(-8,-8,-1,-1));}#[test]fn partial_tile(){let root=std::env::temp_dir().join(format!("mm-pyramid-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));let mut cache=Cache::open(&root,"test",127).unwrap();let m=png(RgbaImage::from_pixel(16,16,image::Rgba([255,0,0,255]))).unwrap();let l=png(RgbaImage::new(16,16)).unwrap();cache.save(Key{dim:0,x:-1,z:-1},&m,&l,&vec![String::new();256]).unwrap();let mut p=Pyramid::default();let k=ZoomKey{dim:0,level:1,x:-1,z:-1};p.enqueue(k);for _ in 0..4{p.step(&cache);}let t=p.tiles.get(&k).unwrap();let img=image::load_from_memory(&t.map).unwrap().to_rgba8();assert_eq!(img.dimensions(),(256,256));let red=img.get_pixel(255,255).0;assert!(red[0]>220&&red[1]<40&&red[2]<40);assert_eq!(red[3],255);assert_eq!(img.get_pixel(0,0).0[3],0);fs::remove_dir_all(root).unwrap();}}

#[cfg(test)]
mod persistence_tests {
    use super::*;
    #[test]
    fn reopen_zoom_without_players(){
        let root=std::env::temp_dir().join(format!("mm-zoom-restart-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let key=Key{dim:0,x:-1,z:-1};
        let m=png(RgbaImage::from_pixel(64,64,image::Rgba([1,2,3,255]))).unwrap();
        let l=png(RgbaImage::new(64,64)).unwrap();
        let mut c=Cache::open(&root,"test",127).unwrap();c.save(key,&m,&l,&vec![String::new();256]).unwrap();
        let _=c.zoom_index(0,2,-1,-1,-1,-1);for _ in 0..8{c.zoom_step();}
        let before=c.zoom_image(0,2,-1,-1,false).unwrap();drop(c);
        let mut c=Cache::open(&root,"test",127).unwrap();assert_eq!(c.count(0),1);assert_eq!(c.image(key,false),Some(m));assert_eq!(c.zoom_image(0,2,-1,-1,false),Some(before));
        c.clear_dim(0).unwrap();assert!(c.zoom_image(0,2,-1,-1,false).is_none());drop(c);fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod webp_0031_tests {
    use super::*;
    fn temp()->PathBuf{std::env::temp_dir().join(format!("mm-webp-0031-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()))}
    #[test]
    fn webp_quality_and_alpha_0031(){
        assert_eq!([0,1,2,3,4,8].map(zoom_quality),[85,85,75,75,70,70]);
        let img=RgbaImage::from_fn(256,256,|x,y|image::Rgba([120,80,40,if x<128{0}else{(y%256) as u8}]));
        for level in [0,2,4]{let bytes=zoom_map(&img,level).unwrap();assert!(is_webp(&bytes));let decoded=zoom_decode(&bytes).unwrap();assert_eq!(decoded.dimensions(),img.dimensions());for (a,b) in img.pixels().zip(decoded.pixels()){assert_eq!(a[3],b[3]);}}
    }
    #[test]
    fn dynamic_aggregate_0031(){
        let root=temp();let mut c=Cache::open(&root,"test",127).unwrap();
        let m=png(RgbaImage::from_pixel(64,64,image::Rgba([100,160,40,255]))).unwrap();let l=png(RgbaImage::new(64,64)).unwrap();let grid=vec![String::new();256];
        let parent=ZoomKey{dim:0,level:1,x:-1,z:-1};let child=parent.children()[0];
        c.save(Key{dim:0,x:-8,z:-8},&m,&l,&grid).unwrap();
        let _=c.zoom_index(0,0,child.x,child.z,child.x,child.z);for _ in 0..4{c.zoom_step();}
        assert!(Pyramid::disk_path(&c,child).is_file());
        let _=c.zoom_index(0,1,-1,-1,-1,-1);for _ in 0..8{c.zoom_step();}
        assert!(Pyramid::disk_path(&c,child).is_file()); // incomplete parent retains fine cache
        for z in -8..0{for x in -8..0{c.save(Key{dim:0,x,z},&m,&l,&grid).unwrap();}}
        let _=c.zoom_index(0,1,-1,-1,-1,-1);for _ in 0..16{c.zoom_step();}
        assert!(Pyramid::disk_path(&c,parent).is_file());
        assert!(!Pyramid::disk_path(&c,child).exists());
        assert_eq!(c.count(0),64);let parent_bytes=c.zoom_image(0,1,-1,-1,false).unwrap();assert!(is_webp(&parent_bytes));drop(c);
        let mut c=Cache::open(&root,"test",127).unwrap();assert_eq!(c.zoom_image(0,1,-1,-1,false),Some(parent_bytes));
        let _=c.zoom_index(0,0,child.x,child.z,child.x,child.z);for _ in 0..16{c.zoom_step();}
        assert!(is_webp(&c.zoom_image(0,0,child.x,child.z,false).unwrap()));assert!(!Pyramid::disk_path(&c,child).exists());
        assert_eq!(c.image(Key{dim:0,x:-8,z:-8},false),Some(m));drop(c);fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod zoom_quality_0033_tests {
    use super::*;
    #[test]
    fn parent_uses_lossless_intermediate_not_webp_0033(){
        let root=std::env::temp_dir().join(format!("mm-0033-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let mut cache=Cache::open(&root,"test",127).unwrap();
        let m=png(RgbaImage::from_fn(64,64,|x,y|image::Rgba([if x%2==0{255}else{0},if y%2==0{255}else{0},80,255]))).unwrap();
        let l=png(RgbaImage::new(64,64)).unwrap();
        cache.save(Key{dim:0,x:0,z:0},&m,&l,&vec![String::new();256]).unwrap();
        let mut p=Pyramid::default();
        let parent=ZoomKey{dim:0,level:1,x:0,z:0};let child=parent.children()[0];
        p.enqueue(child);p.step(&cache);
        let t=p.tiles.get_mut(&child).unwrap();
        let expected=resize(&t.rgba.as_ref().unwrap().0,128);
        t.map.clear();t.light.clear(); // invalid encoded data must never be read by parent
        p.enqueue(parent);p.step(&cache);
        let t=p.tiles.get(&parent).unwrap();
        assert_eq!(imageops::crop_imm(&t.rgba.as_ref().unwrap().0,0,0,128,128).to_image(),expected);
        assert!(is_webp(&t.map));
        fs::remove_dir_all(root).unwrap();
    }
}
