# Pump compact-palette optimization

The render path now keeps homogeneous and indexed block sections compact, and
only repacks indices into the existing Java-style intermediate representation.
Dense palettes use FxHashMap and skip repeated lookups in runs of identical IDs.
The old dense `PumpChunk::decode` API remains available for diagnostics.
Unused indexed palette slots are discarded without expanding the full section.
Registry coverage checks visit compact IDs and report progress every 32 regions.
All original checksum, version, coordinate and palette-index checks remain.

## Benchmark

Keep a copy of the pre-optimization release executable before building:

```sh
cp target/release/minedmap /tmp/minedmap-0004
cargo test --workspace
cargo build --release
python3 tools/benchmark_pump.py --baseline /tmp/minedmap-0004 \
  --candidate target/release/minedmap --world /path/to/maptest-pump \
  --registry registry/pump-5023.tsv --jobs 4 --repeat 3
```

The benchmark requires Pillow (`python3-pil` on Debian). It renders into fresh
private temporary directories, alternates the order, reports median wall time,
checks all map and light PNG pixels including alpha, and compares metadata.
It does not modify the source world or reuse rendered-tile caches. OS filesystem
caches are not cleared, so this is a warm-cache benchmark, not a cold disk test.
This verifies equivalence to the previous Pump implementation, not equivalence to
original Anvil terrain or the exact server's numeric registry.
