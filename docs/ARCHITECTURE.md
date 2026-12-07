# Architecture

The native MinedMap CLI and static viewer remain separate from the Pumpkin WASM plugin. The plugin is a nested Rust workspace, using the native renderer library and pinned Pumpkin saved-world SDK.

| Module | Responsibility |
|---|---|
| lib.rs | Lifecycle, scheduler, HTTP routing |
| http.rs | Bounded nonblocking HTTP GET/HEAD |
| snapshot.rs | Live capture, settings, job orchestration and status |
| offline.rs | Saved-world inventory, NBT rendering, checkpoints |
| cache.rs | Block recipes, lightmaps, persisted tiles and aggregation |
| border.rs | World Border intersection and masking |
| texture.rs | Embedded/custom atlas and recipe reconstruction |
| admin.rs | Operator command registration |
| live_events.rs | Terrain change notifications |
| players.rs | Player overlay data |
| preview.html / preview.js / z1-worker.js | Embedded web UI and browser composition |

The scheduler bounds work per callback; time budgets are soft. Offline and live capture are separate paths. Offline calls read the saved-world extension rather than mounting world files or creating chunk tickets. Live capture uses loaded terrain. The browser, not the server, manages visible-first request prioritization and retained transition pixels.

The private plugin data directory contains `config.ini`, optional `textures.json`, `render-settings.json`, `render-job-v4.json`, `render-result-v4.json` and `maps-v4/<world>/<atlas fingerprint>/`. Do not edit cache files while running. Keep existing caches and checkpoints during upgrades. Changing the atlas can select a different cache namespace.

See [rendering](RENDERING.md), [web interface](WEB_INTERFACE.md) and [development](DEVELOPMENT.md).
