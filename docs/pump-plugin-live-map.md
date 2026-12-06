# MinedMap Pumpkin 0.1.2 — live map

The web server remains inside Pumpkin. No external daemon is used. The existing
nonblocking HTTP implementation is retained. The renderer follows players (up to
16, with a square neighbourhood of configurable radius) and never requests the
generation of missing chunks. The host implementation of `World::get_chunk`
examined during development reads `loaded_chunks`; actual behaviour must be
validated against the deployed SDK/host.

## Configuration

Keep the current `[plugins.overrides.minedmap-pumpkin]` table and its
`environment` table. Example:

```toml
[plugins.overrides.minedmap-pumpkin]
allowed_permissions = ["network.tcp.bind", "fs.read.data", "fs.write.data"]

[plugins.overrides.minedmap-pumpkin.environment]
MINEDMAP_PORT = "8100"
MINEDMAP_BIND = "0.0.0.0"
MINEDMAP_WORLD = "world2023"
MINEDMAP_RADIUS = "2"
MINEDMAP_SCAN_BUDGET = "64"
MINEDMAP_REFRESH_TICKS = "1200"
MINEDMAP_NETHER_CEILING = "127"
```

Defaults: port 8080, bind 127.0.0.1, auto-select the first overworld, radius 2
(0–4), 64 sampled block positions per scheduler callback (1–128), refresh
1200 callbacks (200–72000), Nether ceiling 127 (16–127). At 20 TPS the default
refresh interval is about a minute. It is a minimum before reconsidering a cached
chunk, not a promise to re-render every chunk within a minute. The previous
`MINEDMAP_CHUNK_X/Z` settings are now only a fallback when no player is present.
Do not duplicate TOML tables; keep any existing allowed permissions as needed.

## Rendering

Overworld and End: start near the chunk's world-surface heightmap and descend,
selecting the first opaque block according to MinedMap's block resource table.
Continue through water to the first non-water opaque block for depth. Vanilla
height limits are used. Nether: start at Y=127 and ignore the roof until air is
encountered, then find the visible surface below it. Inspired by Dynmap's
`IsoHDPerspective` roof-skipping rule; this is a vertical MinedMap view, not an
isometric or pixel-identical Dynmap renderer. Unknown names can produce holes.
Terrain colours and within-chunk biome blending reuse MinedMap; cross-chunk
blending, signs and atomic chunk snapshots are not yet implemented.

A single chunk is sampled across scheduler calls. Reads are bounded by a block
position budget, not by a guaranteed time limit. If a chunk becomes unavailable,
its incomplete capture is discarded and the previous cached tile is retained.
Cache writes occur after capture finishes. No world writes are performed.

## Web API and storage

- `/status.json`: active capture, queue length, world and per-dimension counts.
- `/index/<dimension>/<minX>/<minZ>/<maxX>/<maxZ>.json`: visible cached chunks.
- `/tile/<dimension>/<X>/<Z>/map.png` or `light.png`: read-only tile routes.
- `/`: Leaflet viewer with right-hand dimension selector, coordinate display,
  lightmap, and center-on-active-area button. Refreshes every two seconds.

Coordinates in URLs are **chunk** coordinates. Dimensions: `overworld`,
`the_nether`, `the_end`. The private plugin data folder contains the versioned
cache `tiles-v1-n127/<hexadecimal world ID>/<dimension>/X_Z.tile`. Each tile file
contains both PNGs and length fields, written via temporary file and rename.
The cache index is rebuilt on restart. A changed ceiling setting selects a new
cache namespace. The cache currently has a hard limit of 65,536 chunks across
all dimensions, no automatic eviction, and a bounded viewport API (2,048 tiles,
256 chunks maximum extent per axis). Very large worlds require a future region
cache and offline bootstrap/full-world input API. Large cache enumeration may
increase startup time. The existing optimized on-disk CLI is unchanged.

Only already-loaded chunks near players are mapped: existing offline `.pump`
regions are not automatically imported. Pumpkin's current WASI preopen grants
access to the plugin's private data, not the live world's files. Neither the
world's permissions nor the sandbox should be weakened to bypass this.

## Deploy and validate

Build with `bash plugins/minedmap-pumpkin/build.sh`; restart Pumpkin via AMP
after replacing the WASM. Keep NPM's upstream at port 8100. Connect to Minecraft
and wait in a loaded area. Check `/status.json` until the relevant dimension
count rises; visit Nether and End to validate the other dimensions. Reload the
page (hard refresh if necessary), select each dimension, and use Center on
active area. Restart the server and verify cached tiles are still visible. Check
TPS/MSPT and logs while rendering. If necessary reduce radius or scan budget.
The web UI exposes rendered terrain and a coarse active-area center; use NPM
access controls if the map should remain private.

No local Rust/WASM compilation or real-server test was performed by the patch
author. Build and runtime verification on the deployed version is required.
