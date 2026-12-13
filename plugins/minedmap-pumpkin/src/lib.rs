#![recursion_limit = "256"]
//! Embedded HTTP server and incremental three-dimension live map.
mod admin;
mod border;
mod cache;
mod chat;
mod http;
mod identity;
mod live_events;
mod offline;
mod players;
mod snapshot;
mod texture;
use cache::Key;
use http::{HttpServer, Response};
use minedmap::plugin_config::PluginWebConfig;
use pumpkin_plugin_api::{
	Context, Plugin, PluginMetadata, register_plugin,
	scheduler::{self, cancel_task},
	text::TextComponent,
};
use snapshot::Capture;
use std::{
	path::PathBuf,
	sync::{Arc, Mutex},
};
struct State {
	capture: Capture,
	identity: identity::Identity,
	chat: chat::Chat,
}
fn json(value: serde_json::Value) -> Response {
	Response::new("200 OK", "application/json", value.to_string().into_bytes())
}
fn filter_border_rows(
	mut v: serde_json::Value,
	field: &str,
	b: Option<border::Border>,
	level: Option<u8>,
) -> serde_json::Value {
	if let (Some(b), Some(rows)) = (b, v[field].as_array_mut()) {
		rows.retain(|row| {
			let (l, i) = match level {
				Some(l) => (Some(l), 0),
				None => (row[0].as_u64().and_then(|v| u8::try_from(v).ok()), 1),
			};
			match (
				l,
				row[i].as_i64().and_then(|v| i32::try_from(v).ok()),
				row[i + 1].as_i64().and_then(|v| i32::try_from(v).ok()),
			) {
				(Some(l), Some(x), Some(z)) => b.tile(l, x, z),
				_ => false,
			}
		});
	}
	v
}
fn route(capture: &Capture, path: &str) -> Response {
	match path {
		"/" => Response::new(
			"200 OK",
			"text/html; charset=utf-8",
			include_bytes!("preview.html").as_slice(),
		),
		"/preview-0072.js" => Response::new(
			"200 OK",
			"text/javascript; charset=utf-8",
			include_bytes!("preview.js").as_slice(),
		),
		"/z1-atlas.bin" => match capture.cache.as_ref() {
			Some(c) => Response::new(
				"200 OK",
				"application/octet-stream",
				c.published().atlas_bytes(),
			),
			None => Response::text("503 Service Unavailable", "Cache not ready"),
		},
		"/z1-worker.js" => Response::new(
			"200 OK",
			"text/javascript; charset=utf-8",
			include_bytes!("z1-worker.js").as_slice(),
		),
		"/leaflet.js" => Response::new(
			"200 OK",
			"text/javascript; charset=utf-8",
			include_bytes!("../../../viewer/leaflet-1.9.4/leaflet.js").as_slice(),
		),
		"/leaflet.css" => Response::new(
			"200 OK",
			"text/css; charset=utf-8",
			include_bytes!("../../../viewer/leaflet-1.9.4/leaflet.css").as_slice(),
		),
		"/status.json" => json(capture.status_json()),
		_ => {
			let parts: Vec<_> = path.split('/').collect();
			if let ["", "zoom-fallback", dim, level, x, z, "children.json"] = parts.as_slice() {
				if let (Ok(level), Some(k)) = (level.parse::<u8>(), Key::new(dim, x, z)) {
					return json(filter_border_rows(
						capture.cache.as_ref().map_or_else(
							|| serde_json::json!({"children":[]}),
							|c| c.published().children_index(k.dim, level, k.x, k.z),
						),
						"children",
						capture.borders[k.dim],
						None,
					));
				}
				return Response::text("400 Bad Request", "Invalid fallback tile");
			}
			if let ["", "zoom-fallback", dim, level, x, z] = parts.as_slice() {
				if let (Ok(level), Some(z)) = (level.parse::<u8>(), z.strip_suffix(".json")) {
					if let Some(k) = Key::new(dim, x, z) {
						return json(filter_border_rows(
							capture.cache.as_ref().map_or_else(
								|| serde_json::json!({"tiles":[],"limited":false}),
								|c| c.published().fallback(k.dim, level, k.x, k.z),
							),
							"tiles",
							capture.borders[k.dim],
							None,
						));
					}
				}
				return Response::text("400 Bad Request", "Invalid fallback tile");
			}
			if let ["", "zoom-index", dim, level, x0, z0, x1, z1] = parts.as_slice() {
				if let (Ok(level), Some(z1)) = (level.parse::<u8>(), z1.strip_suffix(".json")) {
					if let (Some(lo), Some(hi)) = (Key::new(dim, x0, z0), Key::new(dim, x1, z1)) {
						let v = capture.cache.as_ref().map_or_else(
							|| serde_json::json!({"tiles":[],"pending":0}),
							|c| c.published().index(lo.dim, level, lo.x, lo.z, hi.x, hi.z),
						);
						let b = capture.borders[lo.dim];
						return json(filter_border_rows(
							filter_border_rows(v, "coverage", b, Some(level)),
							"tiles",
							b,
							Some(level),
						));
					}
				}
				return Response::text("400 Bad Request", "Invalid zoom viewport");
			}
			if let ["", "zoom-tile", dim, level, x, z, kind] = parts.as_slice() {
				if let (Ok(level), Some(k)) = (level.parse::<u8>(), Key::new(dim, x, z)) {
					if capture.borders[k.dim].is_some_and(|b| !b.tile(level, k.x, k.z)) {
						return Response::text("404 Not Found", "Outside world border");
					}
					if level == 1 && *kind == "blocks.bin" {
						if let Some(raw) = capture
							.cache
							.as_ref()
							.and_then(|c| c.published().blocks(k.dim, k.x, k.z))
						{
							return Response::new("200 OK", "application/octet-stream", raw);
						}
					}
					if matches!(*kind, "map.webp" | "light.webp") {
						if let Some(webp) = capture.cache.as_ref().and_then(|c| {
							c.published()
								.image(k.dim, level, k.x, k.z, *kind == "light.webp")
						}) {
							return Response::new("200 OK", "image/webp", webp);
						}
					}
				}
				return Response::text("404 Not Found", "Zoom tile not ready");
			}
			if let ["", "biome", dim, x, z] = parts.as_slice() {
				if let (Ok(x), Some(z)) = (
					x.parse::<i32>(),
					z.strip_suffix(".json").and_then(|v| v.parse::<i32>().ok()),
				) {
					if let Some(k) = Key::new(
						dim,
						&x.div_euclid(16).to_string(),
						&z.div_euclid(16).to_string(),
					) {
						let biome = if capture.borders[k.dim].is_some_and(|b| !b.block(x, z)) {
							None
						} else {
							capture.cache.as_ref().and_then(|c| {
								c.published().biome(
									k,
									x.rem_euclid(16) as usize,
									z.rem_euclid(16) as usize,
								)
							})
						};
						return json(serde_json::json!({"biome":biome,"x":x,"z":z}));
					}
				}
				return Response::text("400 Bad Request", "Invalid biome coordinates");
			}
			Response::text("404 Not Found", "Not found")
		}
	}
}
struct MinedMapPlugin {
	tasks: Mutex<Vec<u32>>,
	state: Arc<Mutex<Option<State>>>,
	http: Arc<Mutex<Option<HttpServer>>>,
}
impl Plugin for MinedMapPlugin {
	fn new() -> Self {
		Self {
			tasks: Mutex::new(Vec::new()),
			state: Arc::new(Mutex::new(None)),
			http: Arc::new(Mutex::new(None)),
		}
	}
	fn metadata(&self) -> PluginMetadata {
		PluginMetadata {
			name: "minedmap-pumpkin".into(),
			version: "0.1.9".into(),
			authors: vec!["wozt".into()],
			description: "MinedMap progressive multidimension live map".into(),
			dependencies: vec![],
			permissions: vec![
				"network.tcp.bind".into(),
				"fs.read.data".into(),
				"fs.write.data".into(),
				pumpkin_plugin_api::permissions::WORLD_SAVED_READ.into(),
			],
		}
	}
	async fn on_load(&self, context: Context) -> pumpkin_plugin_api::Result<()> {
		let config = PluginWebConfig::from_env().map_err(|e| e.to_string())?;
		let root = PathBuf::from(context.get_data_folder());
		let capture = Capture::from_env(&root)?;
		let identity = identity::Identity::new(&root);
		identity.register(&context)?;
		let chat = chat::Chat::new();
		chat.register(&context, Arc::clone(&self.state)).await?;
		admin::register(&context, Arc::clone(&self.state)).await?;
		let budget = capture.budget;
		let http = HttpServer::bind(config.socket_addr())
			.map_err(|e| format!("MinedMap: cannot bind {}: {e}", config.socket_addr()))?;
		tracing::info!(
			"MinedMap: HTTP listening on {}; progressive loaded chunks, budget {}",
			config.socket_addr(),
			budget
		);
		*self
			.state
			.lock()
			.map_err(|_| "MinedMap state lock poisoned".to_owned())? = Some(State {
			capture,
			identity,
			chat,
		});
		*self
			.http
			.lock()
			.map_err(|_| "MinedMap HTTP lock poisoned".to_owned())? = Some(http);
		let inbox = live_events::Inbox::default();
		live_events::register(&context, inbox.clone())?;
		let shared = Arc::clone(&self.state);
		let http = Arc::clone(&self.http);
		let id = scheduler::schedule_repeating_task(20, 1, move |server| {
			let shared = Arc::clone(&shared);
			let http = Arc::clone(&http);
			let inbox = inbox.clone();
			async move {
				let (max_clients, accept_per_cycle, outbound) = if let Ok(mut guard) =
					shared.try_lock()
					&& let Some(State {
						capture,
						identity,
						chat,
					}) = guard.as_mut()
				{
					identity.step(&server);
					chat.step();
					capture.accept_changes(&inbox);
					capture.step(&server);
					let (max_clients, accept_per_cycle) = capture.http_limits();
					(max_clients, accept_per_cycle, chat.take_outbound())
				} else {
					(1, 1, Vec::new())
				};
				if let Ok(mut http) = http.lock()
					&& let Some(http) = http.as_mut()
				{
					http.poll_limits(max_clients, accept_per_cycle, Arc::clone(&shared));
				}
				for message in outbound {
					server
						.broadcast_message(
							TextComponent::text(&message),
							TextComponent::text("Server"),
						)
						.await;
				}
			}
		});
		*self
			.tasks
			.lock()
			.map_err(|_| "MinedMap task lock poisoned".to_owned())? = vec![id];
		Ok(())
	}
	async fn on_unload(&self, _context: Context) -> pumpkin_plugin_api::Result<()> {
		for id in self
			.tasks
			.lock()
			.map_err(|_| "MinedMap task lock poisoned".to_owned())?
			.drain(..)
		{
			cancel_task(id);
		}
		self.http
			.lock()
			.map_err(|_| "MinedMap HTTP lock poisoned".to_owned())?
			.take();
		if let Some(mut state) = self
			.state
			.lock()
			.map_err(|_| "MinedMap state lock poisoned".to_owned())?
			.take()
		{
			state.identity.flush();
			state.capture.shutdown();
		}
		Ok(())
	}
}
register_plugin!(MinedMapPlugin);
