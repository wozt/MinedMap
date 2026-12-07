# 0051 configurable WebP quality

The plugin creates `config.json` in its data folder. Example: `{ "webp_quality": "q95" }`. Accepted values: `lossless` (default), or canonical `q70` to `q100`. Runtime invalid edits keep the previous setting; invalid startup configuration prevents cache opening until corrected. The setting affects map images Z3–Z9 only, never compact recipes or lightmaps.

The original compressed block recipes are the only map source. Each aggregated map is reconstructed directly at its target scale, with exact iterative nearest-neighbor coordinates, in bounded resumable units. No `.sample.webp` files are written; old ones under maps-v4/work/zN are removed at cache opening. The existing queue and world checkpoint are retained. The per-tile stamp records the actual published quality and supports recovery after an interrupted rewrite or a quality change while stopped. Browser revisions include the published quality.

No world rescan or new maps-v5 tree is required. Rebuilding high levels may cost more CPU and filesystem reads than using persistent samples; benchmark on the real server before considering it validated.
