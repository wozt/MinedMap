# Pumpkin plugin: portable renderer (0007)

This supersedes the earlier standalone packaging proposal. No daemon, package,
web server or plugin is installed by this patch. The existing native CLI remains
available and uses the same colour algorithm as the portable library.

## Build and regression tests

```sh
cargo test --locked --workspace
cargo build --locked --release
cargo run --locked --release --example render_probe
MINEDMAP_PORT=8100 MINEDMAP_BIND=0.0.0.0 cargo run --locked --release --example render_probe
rustup target add wasm32-wasip2
cargo build --locked --release --target wasm32-wasip2 --no-default-features -p minedmap --example render_probe
```

The WASI probe is a standalone WASI command component, **not** a Pumpkin plugin.
If a compatible wasmtime CLI is installed, it can also be executed locally.
It constructs a test chunk, processes terrain, renders and encodes a PNG in
memory. It prints a configured socket address but deliberately does not bind it.

Use the existing `tools/benchmark_pump.py` against a copy of the pre-patch CLI
binary to verify identical map and light pixels and metadata. Use separate output
paths; never use the source world as an output directory.

## API boundary

`minedmap::render::RegionBuilder` receives decoded `world::de::Chunk` values,
without reading any source-world files. `finish()` returns the intermediate
terrain, illumination, and sign data. `render_map()` uses the exact shared
MinedMap terrain algorithm, with optional neighbouring regions for biome
blending. The CLI continues to decode Anvil and Pump using its native adapters.
Native-only dependencies (including the zstd disk reader, filesystem watcher,
Rayon, Tokio and jemalloc) are excluded for wasm32 targets. The portable core
uses the same resource registries, block/light and image rendering logic.

## Listener configuration contract

- `MINEDMAP_PORT`: defaults to 8080, valid range 1..65535.
- `MINEDMAP_BIND`: defaults to 127.0.0.1; accepts explicit IPv4/IPv6 addresses.
- Example deployment override: `MINEDMAP_PORT=8100`, `MINEDMAP_BIND=0.0.0.0`.
- Invalid values are errors rather than silently falling back.

The next plugin stage must consume `PluginWebConfig::from_env()` (or its explicit
value parser) and bind the resulting address. No HTTP listener is implemented
here. The following is a prospective Pumpkin configuration, not active yet:

```toml
[plugins.overrides.minedmap-pumpkin.environment]
MINEDMAP_PORT = "8100"
MINEDMAP_BIND = "0.0.0.0"
```

Confirm the exact Pumpkin SDK and permission names for the installed server
before enabling TCP bind. In a container the chosen port may also need to be
published through AMP/Docker; binding a socket does not publish a host port.

## Remaining integration gates

- Compile and load a minimal plugin using the server's actual API version.
- Verify how to retrieve terrain from the world API without forced chunk loads
  or blocking the game tick. The upstream file permissions are scoped to plugin
  data; they are not proof that arbitrary world files are accessible in WASI.
- Define a bounded, incremental snapshot/render schedule; determine whether
  complete saved-world coverage can be obtained from the installed API or
  requires an explicitly supported Pumpkin host extension.
- Implement the HTTP listener, viewer, cache, player markers, update events and
  safe unload. Verify actual port binding and lifecycle inside Pumpkin.
