//! Embedded HTTP server and a bounded real-chunk rendering preview.
mod http;
mod snapshot;
use http::{HttpServer,Response};
use snapshot::Capture;
use minedmap::plugin_config::PluginWebConfig;
use pumpkin_plugin_api::{Context, Plugin, PluginMetadata, register_plugin, scheduler::{SchedulerExt,cancel_task}};
use std::sync::{Arc,Mutex};

struct State { http: HttpServer, capture: Capture }
fn route(capture: &Capture, path: &str) -> Response {
    match path {
        "/" => Response::new("200 OK","text/html; charset=utf-8",include_bytes!("preview.html").as_slice()),
        "/preview.js" => Response::new("200 OK","text/javascript; charset=utf-8",include_bytes!("preview.js").as_slice()),
        "/leaflet.js" => Response::new("200 OK","text/javascript; charset=utf-8",include_bytes!("../../../viewer/leaflet-1.9.4/leaflet.js").as_slice()),
        "/leaflet.css" => Response::new("200 OK","text/css; charset=utf-8",include_bytes!("../../../viewer/leaflet-1.9.4/leaflet.css").as_slice()),
        "/status.json" => Response::new("200 OK","application/json",serde_json::json!({"status":capture.status,"chunk_x":capture.x,"chunk_z":capture.z,"sampled":capture.progress,"total":capture.total(),"unknown":capture.preview.as_ref().map(|p|p.unknown)}).to_string().into_bytes()),
        "/map.png" | "/light.png" => match &capture.preview {
            Some(p) => Response::new("200 OK","image/png",if path == "/map.png" {p.map.clone()} else {p.light.clone()}),
            None => Response::text("503 Service Unavailable","Chunk preview not ready"),
        },
        _ => Response::text("404 Not Found","Not found"),
    }
}
struct MinedMapPlugin { task: Mutex<Option<u32>>, state: Arc<Mutex<Option<State>>> }
impl Plugin for MinedMapPlugin {
    fn new() -> Self { Self { task: Mutex::new(None), state: Arc::new(Mutex::new(None)) } }
    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "minedmap-pumpkin".into(), version: "0.1.1".into(),
            authors: vec!["wozt".into()], description: "MinedMap embedded HTTP and loaded chunk preview".into(),
            dependencies: vec![], permissions: vec!["network.tcp.bind".into()],
        }
    }
    fn on_load(&self, context: Context) -> pumpkin_plugin_api::Result<()> {
        let config = PluginWebConfig::from_env().map_err(|e| e.to_string())?;
        let capture = Capture::from_env()?;
        let http = HttpServer::bind(config.socket_addr()).map_err(|e| format!("MinedMap: cannot bind {}: {e}",config.socket_addr()))?;
        tracing::info!("MinedMap: HTTP listening on {}; loaded overworld chunk ({},{}), budget {}",config.socket_addr(),capture.x,capture.z,capture.budget);
        *self.state.lock().map_err(|_| "MinedMap state lock poisoned".to_owned())? = Some(State {http,capture});
        let shared = Arc::clone(&self.state);
        let id = context.schedule_repeating_task(20,1,move |server| {
            if let Ok(mut guard) = shared.try_lock() {
                if let Some(State {http,capture}) = guard.as_mut() {
                    http.poll(|path| route(capture,path));
                    capture.step(server);
                }
            }
        });
        *self.task.lock().map_err(|_| "MinedMap task lock poisoned".to_owned())? = Some(id);
        Ok(())
    }
    fn on_unload(&self, _context: Context) -> pumpkin_plugin_api::Result<()> {
        if let Some(id) = self.task.lock().map_err(|_| "MinedMap task lock poisoned".to_owned())?.take() { cancel_task(id); }
        self.state.lock().map_err(|_| "MinedMap state lock poisoned".to_owned())?.take();
        Ok(())
    }
}
register_plugin!(MinedMapPlugin);
