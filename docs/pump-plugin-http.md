# Pumpkin embedded HTTP preview (0009)

The plugin now binds its own HTTP listener. It uses no external server, no world-file access and no forced chunk loads. HTTP is nonblocking, with eight concurrent clients, bounded headers, connection lifetime and per-tick writes. Routes are fixed; no arbitrary file access. Only the `network.tcp.bind` permission is requested. The listener and connections are dropped on unload. The initial browser UI uses bundled Leaflet assets, not a CDN.

This is deliberately a **single-chunk, one-shot diagnostic preview**, not the full map viewer. The chosen chunk must already be loaded in the vanilla overworld. The host implementation inspected on upstream master looks up `loaded_chunks`; verify behavior on the installed build. The capture reads the entire vanilla height range -64..319 in batches (64 block positions per tick by default, up to 128), including block-state names, biomes and block light. It does not read block entities or neighboring chunks, so signs and edge biome smoothing are not complete. The snapshot is not transactional if a player modifies terrain during capture. If the chunk disappears between batches, progress resets. No player tracking, persistence or full-world generation yet. No custom-height dimensions.

```toml
[plugins.overrides.minedmap-pumpkin]
allowed_permissions = ["network.tcp.bind"]

[plugins.overrides.minedmap-pumpkin.environment]
MINEDMAP_PORT = "8100"
MINEDMAP_BIND = "0.0.0.0"
MINEDMAP_CHUNK_X = "0"
MINEDMAP_CHUNK_Z = "0"
MINEDMAP_SCAN_BUDGET = "64"
```

Defaults: loopback:8080, chunk (0,0), 64 positions per tick. The HTTP service is unauthenticated; keep it private initially. On a container, verify listening inside its network namespace before exposing a port. Use a private tunnel or reverse proxy for testing; do not expose the port to the public internet automatically. If WASI socket support or permissions are rejected, preserve the old component and collect the exact error. `curl /status.json` shows progress; when ready `/map.png` and `/light.png` return the actual 16x16 preview. The full viewer and multiregion cache come later. Use an already loaded chunk, or enter its location in game normally. Restart to choose another chunk. Build uses the existing nested SDK lock; direct dependencies update its metadata and should be committed.
