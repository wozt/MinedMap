# Patch 0012: region archives, offline rendering and administration

The cache uses one `rx_rz.mmr` archive per 32×32 chunks and dimension. A record is
independently zlib-compressed and checksummed (XXH64). Updates append records;
compaction rewrites the latest record for each slot and renames a temporary file.
Partial tails are ignored on reopen. A read validates the record checksum. This
is regenerable map data, not a transactional world database. Do not edit archive
files while the plugin is running. Existing `.tile` files migrate one per tick;
a source is removed only after the new image record is readable and synced.
A damaged legacy source is retained. The plugin never deletes Minecraft terrain.

The browser requests 512×512 RGBA region composites, with missing chunks
transparent. Composites are assembled from at most 16 chunk records and 128
slots per scheduler call, with a soft 4 ms limit, cached in memory (24 regions),
and previous versions remain visible during regeneration. PNG encoding itself is
not preemptible. A wide viewport is capped to 24 regions pending mipmap support.
The old chunk HTTP endpoints remain available for debugging. Biome names are
stored per surface block. Legacy NBT chunks may not have a resolvable biome name;
no invented biome is displayed.

## Offline snapshot access

Pumpkin's current WASI API grants filesystem access to the private plugin data
folder, not the live world directory. `get_chunk` only returns loaded chunks.
This patch uses the existing checked PUMP/PCHK reader inside WASM, with a pure
Rust Zstandard decoder. It accepts both native PCHK and preserved NBT records
from `.pump` terrain regions, does not create chunk tickets and never generates
new terrain. `.mca` terrain and entity/POI files are not offline inputs here.

Stage an **immutable, consistent snapshot** into the private plugin data folder:

```
plugins/data/minedmap-pumpkin/offline/
  world.txt                         # exact world ID, e.g. world2023
  pump-5023.tsv                     # existing generated matching registry
  overworld/region/r.-1.0.pump
  the_nether/region/r.0.0.pump
  the_end/region/r.0.0.pump
```

Only include terrain region files from the chosen world and dimensions. Copy
while the server is stopped, or use an existing consistent backup. Do not use
symlinks, live writable region files, or a different world's registry. The
registry used for DataVersion 5023 must match the server's block state IDs;
DataVersion alone is not proof of registry equivalence. Start with one region.
Check disk space before staging the whole world. On space-limited systems stage
in batches, complete each job, then remove only that batch's staged inputs.
Existing map archives persist. No permanent external renderer is required.
Fullrender processes staged inputs, not inaccessible live files. It can replace
an existing tile with the staged (possibly older) version; normal live updates
resume after the job. The source remains untouched. Direct read-only mounts of
live worlds and host API changes are outside this patch and require separate
validation.

## Commands

`/minedmap` (alias `/mm`) requires `minedmap:admin`, default operator level 4.

- `fullrender` or `fullrender overworld|nether|end`: queue staged regions.
- `radiusrender <1..10000>`: player-centered radius in blocks, current dimension;
  includes every existing chunk intersecting the circle. Requires a staged
  snapshot and an in-game player. Does not generate terrain.
- `pause` / `resume`: suspend/resume rendering; HTTP remains available.
- `cancel`: cancel the manual job and current work; map remains intact.
- `clearworld overworld|nether|end|all`: explicitly clear generated map files in
  the private cache only; cancels active work and pauses until resume/fullrender.
- `status`, `help`: diagnostics and usage.

`MINEDMAP_OFFLINE_CHUNKS_PER_TICK` defaults to 8, range 1..64;
`MINEDMAP_OFFLINE_MS_PER_TICK` defaults to 8, range 1..30. The time limit is soft,
checked between chunks. For the first server test use 2 chunks and 4 ms. Actual
TPS, memory, full-world speed, and WASI filesystem behavior must be measured.
`MINEDMAP_PORT`, `MINEDMAP_BIND` and other previous configuration remain valid.
No additional host permissions beyond existing data read/write and TCP bind.
Changing environment configuration requires restart; no live reload in this patch.

Fullrender maintains region and chunk counts, reports errors per chunk and
finishes as complete_with_errors when applicable. Jobs are not persisted across
server restart; existing cache is retained. The Nether uses the same interior
roof-skipping policy as live capture (ceiling default Y=127, skip until air).
The renderer still uses block colours, not the proposed texture atlas. It does
not yet reproduce cross-chunk biome blending for these plugin tiles. Texture
quality modes, relief, mipmaps, and richer shading are separate future changes.
