# 0031 — WebP dynamic zoom

0031 — lossy WebP and dynamic aggregation
- Terrain composites: WebP 85 (levels 0–1), 75 (2–3), 65 (4–8).
- Lightmaps remain lossless PNG to preserve exact overlay/alpha.
- MMZ1 container stays compatible with old PNG/PNG and new WebP/PNG pairs.
- Existing PNG terrain composites remain readable and are converted on rebuild.
- Aggregate only the finest four level-0 composites into a full level-1
  (8x8 chunks) parent. Delete redundant level-0 disk copies only after a
  successful parent write and full 64-chunk source coverage. Fine zoom can
  always be reconstructed from original MMR archives; RAM LRU is unchanged.
- No disk quota. No MMR changes. No fullrender required.
- The Rust-only encoder is pinned; regenerate/update Cargo.lock before CI.

Update the plugin lockfile with `cargo metadata --manifest-path plugins/minedmap-pumpkin/Cargo.toml --format-version 1 >/dev/null` before committing.
