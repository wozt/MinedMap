//! Embedded HTTP server and incremental three-dimension live map.
mod http;
mod snapshot;
mod cache;
mod offline;
mod admin;
mod texture;
mod players;
use http::{HttpServer,Response};
use snapshot::Capture;
use cache::Key;
use minedmap::plugin_config::PluginWebConfig;
use pumpkin_plugin_api::{Context, Plugin, PluginMetadata, register_plugin, scheduler::{SchedulerExt,cancel_task}};
use std::{path::PathBuf,sync::{Arc,Mutex}};
struct State { http:HttpServer,capture:Capture }
fn json(value:serde_json::Value)->Response{Response::new("200 OK","application/json",value.to_string().into_bytes())}
fn route(capture:&mut Capture,path:&str)->Response{
    match path {
        "/"=>Response::new("200 OK","text/html; charset=utf-8",include_bytes!("preview.html").as_slice()),
        "/preview-0014.js"=>Response::new("200 OK","text/javascript; charset=utf-8",include_bytes!("preview.js").as_slice()),
        "/leaflet.js"=>Response::new("200 OK","text/javascript; charset=utf-8",include_bytes!("../../../viewer/leaflet-1.9.4/leaflet.js").as_slice()),
        "/leaflet.css"=>Response::new("200 OK","text/css; charset=utf-8",include_bytes!("../../../viewer/leaflet-1.9.4/leaflet.css").as_slice()),
        "/status.json"=>json(capture.status_json()),
        _=>{
            let parts:Vec<_>=path.split('/').collect();
            if let ["","zoom-index",dim,level,x0,z0,x1,z1]=parts.as_slice(){
                if let (Ok(level),Some(z1))=(level.parse::<u8>(),z1.strip_suffix(".json")){if let (Some(lo),Some(hi))=(Key::new(dim,x0,z0),Key::new(dim,x1,z1)){return json(capture.cache.as_mut().map_or_else(||serde_json::json!({"tiles":[],"pending":0}),|c|c.zoom_index(lo.dim,level,lo.x,lo.z,hi.x,hi.z)));}}
                return Response::text("400 Bad Request","Invalid zoom viewport");
            }
            if let ["","zoom-tile",dim,level,x,z,kind]=parts.as_slice(){
                if let (Ok(level),Some(k))=(level.parse::<u8>(),Key::new(dim,x,z)){if matches!(*kind,"map.png"|"light.png"){if let Some(png)=capture.cache.as_mut().and_then(|c|c.zoom_image(k.dim,level,k.x,k.z,*kind=="light.png")){return Response::new("200 OK","image/png",png);}}}
                return Response::text("404 Not Found","Zoom tile not ready");
            }
            if let ["","biome",dim,x,z]=parts.as_slice(){
                if let (Ok(x),Some(z))=(x.parse::<i32>(),z.strip_suffix(".json").and_then(|v|v.parse::<i32>().ok())){
                    if let Some(k)=Key::new(dim,&x.div_euclid(16).to_string(),&z.div_euclid(16).to_string()){
                        let biome=capture.cache.as_ref().and_then(|c|c.biome(k,x.rem_euclid(16) as usize,z.rem_euclid(16) as usize));
                        return json(serde_json::json!({"biome":biome,"x":x,"z":z}));
                    }
                }
                return Response::text("400 Bad Request","Invalid biome coordinates");
            }
            if let ["","regions",dim,x0,z0,x1,z1]=parts.as_slice(){
                if let Some(z1)=z1.strip_suffix(".json"){
                    if let (Some(lo),Some(hi))=(Key::new(dim,x0,z0),Key::new(dim,x1,z1)){
                        return json(capture.cache.as_mut().map_or_else(||serde_json::json!({"tiles":[],"limited":false,"pending":0}),|c|c.viewport_regions(lo.dim,lo.x,lo.z,hi.x,hi.z)));
                    }
                }return Response::text("400 Bad Request","Invalid region viewport");
            }
            if let ["","region",dim,x,z,kind]=parts.as_slice(){
                if let Some(k)=Key::new(dim,x,z){if matches!(*kind,"map.png"|"light.png"){
                    if let Some(png)=capture.cache.as_mut().and_then(|c|c.region_image(k.dim,k.x,k.z,*kind=="light.png")){return Response::new("200 OK","image/png",png);}
                }}return Response::text("404 Not Found","Region preview not ready");
            }
            if let ["","index",dim,x0,z0,x1,z1]=parts.as_slice(){
                if let Some(z1)=z1.strip_suffix(".json"){
                    if let (Some(lo),Some(hi))=(Key::new(dim,x0,z0),Key::new(dim,x1,z1)){
                        return json(capture.cache.as_ref().map_or_else(||serde_json::json!({"tiles":[],"limited":false}),|c|c.viewport(lo,hi)));
                    }
                }
                return Response::text("400 Bad Request","Invalid viewport");
            }
            if let ["","tile",dim,x,z,kind]=parts.as_slice(){
                if let Some(k)=Key::new(dim,x,z){
                    if matches!(*kind,"map.png"|"light.png"){
                        if let Some(png)=capture.cache.as_ref().and_then(|c|c.image(k,*kind=="light.png")){return Response::new("200 OK","image/png",png);}
                    }
                }
            }
            Response::text("404 Not Found","Not found")
        }
    }
}
struct MinedMapPlugin{task:Mutex<Option<u32>>,state:Arc<Mutex<Option<State>>>}
impl Plugin for MinedMapPlugin{
    fn new()->Self{Self{task:Mutex::new(None),state:Arc::new(Mutex::new(None))}}
    fn metadata(&self)->PluginMetadata{PluginMetadata{name:"minedmap-pumpkin".into(),version:"0.1.6".into(),authors:vec!["wozt".into()],description:"MinedMap progressive multidimension live map".into(),dependencies:vec![],permissions:vec!["network.tcp.bind".into(),"fs.read.data".into(),"fs.write.data".into()]}}
    fn on_load(&self,context:Context)->pumpkin_plugin_api::Result<()>{
        let config=PluginWebConfig::from_env().map_err(|e|e.to_string())?;
        let capture=Capture::from_env(&PathBuf::from(context.get_data_folder()))?;
        let http=HttpServer::bind(config.socket_addr()).map_err(|e|format!("MinedMap: cannot bind {}: {e}",config.socket_addr()))?;
        tracing::info!("MinedMap: HTTP listening on {}; progressive loaded chunks, budget {}",config.socket_addr(),capture.budget);
        admin::register(&context,Arc::clone(&self.state))?;
        *self.state.lock().map_err(|_|"MinedMap state lock poisoned".to_owned())?=Some(State{http,capture});
        let shared=Arc::clone(&self.state);let id=context.schedule_repeating_task(20,1,move|server|{if let Ok(mut guard)=shared.try_lock(){if let Some(State{http,capture})=guard.as_mut(){http.poll(|path|route(capture,path));capture.step(server);}}});
        *self.task.lock().map_err(|_|"MinedMap task lock poisoned".to_owned())?=Some(id);Ok(())
    }
    fn on_unload(&self,_context:Context)->pumpkin_plugin_api::Result<()>{if let Some(id)=self.task.lock().map_err(|_|"MinedMap task lock poisoned".to_owned())?.take(){cancel_task(id);}self.state.lock().map_err(|_|"MinedMap state lock poisoned".to_owned())?.take();Ok(())}
}
register_plugin!(MinedMapPlugin);
