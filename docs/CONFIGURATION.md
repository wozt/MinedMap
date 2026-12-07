# Configuration

`plugins/data/minedmap-pumpkin/config.ini` is generated automatically. Existing valid files are completed with missing defaults, preserving existing values and comments. A valid legacy `config.json` quality is migrated when INI does not yet exist. INI is authoritative thereafter. Invalid startup settings can prevent plugin loading; invalid runtime edits retain the last valid settings. Save edits atomically where possible.

```ini
[render]
webp_quality = lossless
nether_height = 75

[map_center]
overworld_x = 0
overworld_z = 0
overworld_zoom = 4
overworld_spawn = 0
nether_x = 0
nether_z = 0
nether_zoom = 4
nether_spawn = 0
end_x = 0
end_z = 0
end_zoom = 4
end_spawn = 0

[dimensions]
show_overworld = true
show_nether = true
show_end = true

[interface]
show_stats = true
show_coordinates = true
show_biome = true
show_prediction_debug = false
parallel_loads = 32
panel_opacity = 75

[http]
max_clients = 128
accept_per_cycle = 32

[overlay]
text_color = #FF00AA
text_size = 18
```

All 27 INI keys above are supported. Boolean values: `true/false`, `yes/no`, `1/0`. Coordinates are block coordinates in ±30,000,000; initial zoom is integer Z0–Z9. Spawn override uses the dimension spawn reported by Pumpkin, falling back to fixed coordinates when unavailable. Reload the page or use Center to apply the initial view; switching back to a visited dimension retains that session's view.

| Setting | Range / behavior |
|---|---|
| webp_quality | lossless or q70–q100; affects Z3–Z9 map images |
| nether_height | 16–127; default 75; changing it rebuilds only Nether when idle and unpaused |
| parallel_loads | 1–128 browser requests |
| max_clients | 1–512 server clients |
| accept_per_cycle | 1–128 |
| panel_opacity | 50–100 |
| text_size | 10–36 |
| text_color | #RRGGBB |

Settings are polled at runtime. Changing browser settings does not require fullrender. Changing quality regenerates derived images, not terrain. Dimension visibility does not delete data.

## Startup environment

| Variable | Default | Range / meaning |
|---|---|---|
| MINEDMAP_BIND | 127.0.0.1 | IP address |
| MINEDMAP_PORT | 8080 | 1–65535 |
| MINEDMAP_WORLD | automatic | world ID; otherwise select overworld ID |
| MINEDMAP_SCAN_BUDGET | 64 | 1–128 block positions per live step |
| MINEDMAP_RADIUS | 2 | 0–4 chunks |
| MINEDMAP_REFRESH_TICKS | 1200 | 200–72000 |
| MINEDMAP_CHUNK_X / Z | 0 / 0 | fallback chunk coordinates, ±1,875,000 |
| MINEDMAP_OFFLINE_CHUNKS_PER_TICK | 8 | 1–64 |
| MINEDMAP_OFFLINE_MS_PER_TICK | 8 | 1–30 ms, soft limit |
| MINEDMAP_ZOOM_INTERVAL | 1 | 1–20 |
| MINEDMAP_TEXTURE_MODE | embedded | embedded, custom, auto, classic |

Environment changes require restart. The operator tuning commands persist overrides in `render-settings.json`, loaded at startup, and can supersede the corresponding environment budgets. Do not confuse these with INI settings. The default minimum TPS is 18.

World borders are controlled by Pumpkin, not this INI. On the custom AMP template, Force World Border On Startup applies configured diameter and center on restart; otherwise the saved per-dimension values are restored. Diameter is not radius.
