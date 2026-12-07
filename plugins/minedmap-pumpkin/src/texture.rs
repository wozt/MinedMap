//! Embedded libre 8x8 atlas with optional local override.
use std::{collections::HashMap,fs,io::Read,path::Path};
use image::{Rgba,RgbaImage};
use minedmap::{render::ProcessedChunk,resource::{BlockFlag,needs_biome},types::{LayerBlockCoords,BlockX,BlockZ}};
const SIZE:u32=8;
const PIXELS:usize=(SIZE*SIZE) as usize;
const RGBA_BYTES:usize=PIXELS*4;
#[cfg(target_arch="wasm32")]
const EMBEDDED:&[u8]=include_bytes!("../generated/textures.json");
#[cfg(not(target_arch="wasm32"))]
const EMBEDDED:&[u8]=b"{}";
struct PreparedTile { rgba:Vec<u8>, alpha:[f32;PIXELS], tint:[f32;PIXELS] }
impl PreparedTile {
    fn new(rgba:Vec<u8>)->Self{
        let mean=(rgba.chunks_exact(4).map(|p|(p[0] as f32+p[1] as f32+p[2] as f32)/3.0).sum::<f32>()/PIXELS as f32).max(1.0);
        let alpha=std::array::from_fn(|i|rgba[i*4+3] as f32/255.0);
        let tint=std::array::from_fn(|i|{let p=&rgba[i*4..i*4+4];let lum=(p[0] as f32+p[1] as f32+p[2] as f32)/3.0;(lum/mean).clamp(0.45,1.65)});
        Self{rgba,alpha,tint}
    }
}
pub struct Atlas { tiles:HashMap<String,PreparedTile>, source:&'static str }
impl Atlas {
    pub fn load(path:&Path)->Result<Self,String>{
        let mode=std::env::var("MINEDMAP_TEXTURE_MODE").unwrap_or_else(|_|"embedded".into());
        let (bytes,source)=match mode.as_str(){
            "classic"=>(b"{}".to_vec(),"classic"),
            "embedded"=>(EMBEDDED.to_vec(),"embedded"),
            "auto"|"custom"=>match fs::File::open(path){
                Ok(f)=>{let mut b=Vec::new();f.take(16*1024*1024+1).read_to_end(&mut b).map_err(|e|e.to_string())?;(b,"custom")},
                Err(e) if e.kind()==std::io::ErrorKind::NotFound && mode=="auto"=>(EMBEDDED.to_vec(),"embedded"),
                Err(e)=>return Err(e.to_string()),
            },
            _=>return Err("Invalid MINEDMAP_TEXTURE_MODE (auto, embedded, custom, classic)".into()),
        };
        if bytes.len()>16*1024*1024{return Err("Texture atlas exceeds 16 MiB".into());}
        let tiles:HashMap<String,Vec<u8>>=serde_json::from_slice(&bytes).map_err(|e|format!("Invalid texture atlas: {e}"))?;
        if tiles.len()>10000||tiles.iter().any(|(k,v)|k.len()>200||v.len()!=RGBA_BYTES){return Err("Invalid 8x8 texture atlas entries; regenerate textures.json from the original JAR/resource pack with tools/generate_texture_atlas.py (0041), or use embedded mode".into());}
        let tiles:HashMap<_,_>=tiles.into_iter().map(|(k,v)|(k,PreparedTile::new(v))).collect();
        let source=if tiles.is_empty(){"classic"}else{source};
        tracing::info!("MinedMap: {} block textures loaded (8x8), source {}",tiles.len(),source);Ok(Self{tiles,source})
    }
    pub fn source(&self)->&str{self.source}
    pub fn len(&self)->usize{self.tiles.len()}
    pub fn scale(&self)->u32{if self.tiles.is_empty(){1}else{SIZE}}
    pub fn apply(&self,base:RgbaImage,chunk:&ProcessedChunk,names:&[String])->RgbaImage{
        if self.tiles.is_empty(){return base;}
        let mut out=RgbaImage::new(16*SIZE,16*SIZE);
        for z in 0..16u32{for x in 0..16u32{
            let p=base.get_pixel(x,z).0; if p[3]==0{continue;}
            let coord=|x,z|LayerBlockCoords{x:BlockX::new(x),z:BlockZ::new(z)};
            let c=coord(x,z);let color=chunk.blocks[c];
            let h=chunk.depths[c].map(|v|v.0);let n=chunk.depths[coord(x,z.saturating_sub(1))].map(|v|v.0);let w=chunk.depths[coord(x.saturating_sub(1),z)].map(|v|v.0);
            let shade=match (h,n,w){(Some(h),Some(n),Some(w))=> (1.0+((h-n) as f32+(h-w) as f32)*0.035).clamp(0.75,1.22),_=>1.0};
            let tile=names.get((z*16+x) as usize).and_then(|n|self.tiles.get(n.strip_prefix("minecraft:").unwrap_or(n)));
            let tint=color.is_some_and(|c|needs_biome(c)||c.is(BlockFlag::Water));
            for ty in 0..SIZE{for tx in 0..SIZE{let mut rgb=[0u8;4];rgb[3]=p[3];
                for ch in 0..3{let base=p[ch] as f32;let v=if let Some(t)=tile{let i=(ty*SIZE+tx) as usize;let alpha=t.alpha[i];let tex=if tint{base*t.tint[i]}else{t.rgba[i*4+ch] as f32};base*(1.0-alpha)+tex*alpha}else{base};rgb[ch]=(v*shade).clamp(0.0,255.0) as u8;}
                out.put_pixel(x*SIZE+tx,z*SIZE+ty,Rgba(rgb));
            }}
        }}out
    }
}

#[cfg(test)]
mod cpu_0032_tests {
    use super::*;
    #[test]
    fn native_8x8_pixels_0041(){
        assert_eq!(SIZE,8);
        assert_eq!(RGBA_BYTES,256);
        let rgba:Vec<u8>=(0..PIXELS).flat_map(|i|[i as u8, (255-i) as u8, 77,255]).collect();
        let tile=PreparedTile::new(rgba);
        assert_eq!(tile.alpha[63],1.0);
        assert_eq!(&tile.rgba[63*4..64*4], &[63,192,77,255]);
        assert_eq!(16*SIZE,128);
    }
    #[test]
    fn prepared_texture_matches_original_math(){
        let bytes:Vec<u8>=(0..RGBA_BYTES).map(|i|(i*37%256) as u8).collect();
        let tile=PreparedTile::new(bytes.clone());
        let mean=(bytes.chunks_exact(4).map(|p|(p[0] as f32+p[1] as f32+p[2] as f32)/3.0).sum::<f32>()/PIXELS as f32).max(1.0);
        for i in 0..PIXELS{let p=&bytes[i*4..i*4+4];let lum=(p[0] as f32+p[1] as f32+p[2] as f32)/3.0;assert_eq!(tile.alpha[i],p[3] as f32/255.0);assert_eq!(tile.tint[i],(lum/mean).clamp(0.45,1.65));}
    }
}
