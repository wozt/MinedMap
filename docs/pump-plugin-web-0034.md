# 0034 — Web distribution

The integrated HTTP listener remains supported. Existing MMZ1 and MMR files are unchanged.
The browser requests one composite per visible cell immediately, then refreshes only changed versions.
Chunk-by-chunk HTTP fallback is disabled; cached canvas imagery remains visible during zoom transitions.
Background preparation visits levels 1–3 of indexed regions when the demand queue is idle.
The native optional gateway reads the existing MMZ1 container directly (no duplicate tile tree, no encoding),
returns ETags and serves both PNG and WebP. Missing tiles are requested from Pumpkin. Only the exact tile
route is exposed. It does not expose world files, status, or arbitrary paths. It relies on the plugin's
atomic MMZ1 publication; the native reader validates format and bounds but does not recompute XXH64.

## Optional gateway

Run as a user with read access to the cache, using a private interface reachable from Nginx Proxy Manager:

```sh
python3 tools/minedmap_tile_gateway.py --root /path/to/tiles-v1-n127/HEX_WORLD/zoom-v1 --upstream http://172.20.0.15:8100 --bind 127.0.0.1 --port 8102
```

If NPM is containerized, loopback is not shared: use a host bridge IP reachable by NPM instead, and firewall
port 8102 from public access. Add a custom location `/zoom-tile/` forwarding to that address and port,
with the original URI preserved. Keep all other routes pointed at Pumpkin. Verify with curl that the
public tile response has an ETag. Do not expose the plugin data directory via an unrestricted alias.
Existing images can be retrieved through the gateway with Pumpkin stopped; the main UI and live status
still require Pumpkin. The gateway is optional and not automatically installed.

The fullrender remains unchanged. Background zoom preparation is opportunistic, not a guarantee that
all distant zooms are precomputed. No change to WebP quality, Lanczos3, RGBA intermediates or aggregation.
