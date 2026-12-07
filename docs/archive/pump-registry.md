# Pump registry (DataVersion 5023)

Generate from a clean Pumpkin checkout corresponding to the server build:

```sh
python3 tools/generate_pump_registry.py /path/to/Pumpkin registry/pump-5023.tsv
cargo run --release -p minedmap-nbt --example pumpregistrycheck -- registry/pump-5023.tsv /path/to/r.0.0.pump
```

The TSV contains a source commit, block state names and properties, and biome names.
Block state properties use mixed radix order with the last property varying fastest;
biomes follow sorted filenames, as in Pumpkin's code generator.
Coverage verifies numeric IDs, not semantic equivalence with the exact server build.
The server build's registry revision must be confirmed before production rendering.
No Pumpkin source code or assets are copied by this installer. Generated data should
be reviewed for provenance and license before redistribution. The registry is not yet
wired into rendering.
