# 0046 — lossy pyramid (quality 90)

This patch keeps the durable Z1 cache exact and revisioned, but stores
aggregated zoom levels Z2..Z9 as WebP lossy quality 90.

## Behaviour

- Z1 remains lossless and exact.
- Z2..Z9 are encoded as WebP lossy quality 90.
- Nearest-neighbour reduction is unchanged.
- Pyramid construction still reads exact child data; no cumulative lossy re-encoding is introduced.
- Live rendering, queueing, pause/resume and player refresh logic are unchanged.

## Expected effect

This is intended to shrink `maps-v2` significantly, especially for Z2 and Z3,
with almost no visible impact at normal browsing distances.

## After applying

Refresh Cargo.lock and rerun tests:

```sh
cargo test --offline --manifest-path plugins/minedmap-pumpkin/Cargo.toml
cargo test --locked  --manifest-path plugins/minedmap-pumpkin/Cargo.toml
```

Then rebuild/redeploy the WASM and reset the generated cache before restarting:

```sh
rm -rf /home/debian/amp/.ampdata/instances/WoztPumpkinFork01/pumpkin/plugins/data/minedmap-pumpkin/maps-v2
rm -f  /home/debian/amp/.ampdata/instances/WoztPumpkinFork01/pumpkin/plugins/data/minedmap-pumpkin/render-job-v2.json
rm -f  /home/debian/amp/.ampdata/instances/WoztPumpkinFork01/pumpkin/plugins/data/minedmap-pumpkin/render-result-v2.json
```
