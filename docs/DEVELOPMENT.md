# Development

Use the `feature/pump-support` branch for the Pumpkin plugin. Keep the upstream native CLI and its workflow intact. Rust edition 2024; use a current stable toolchain with `wasm32-wasip2`. Node.js runs browser regression tests and Python 3 (with Pillow for atlas tests) supports tooling.

```sh
python3 tools/validate_repository_atlas.py textures.json
python3 tools/test_texture_atlas_0041.py
cargo test --locked --manifest-path plugins/minedmap-pumpkin/Cargo.toml
node --check plugins/minedmap-pumpkin/src/preview.js
bash plugins/minedmap-pumpkin/build.sh
```

Run all active browser regressions listed in `.github/workflows/pumpkin-wasm-release.yml` (not obsolete tests in the archive). Run `python3 tools/ci_pumpkin_wasm_smoke.py /path/to/tested/pumpkin dist/minedmap-pumpkin.wasm` for the disposable-server smoke test. It checks startup and HTTP on an empty world; it is not a full production map test.

The build embeds the repository atlas, and uses the committed nested Cargo.lock. CI builds the component, fetches and verifies the tested Pumpkin release, smoke-tests and publishes checksums plus source/host metadata. Do not commit generated WASM or client JAR files. Respect upstream and texture asset licenses; only distribute assets for which distribution is authorized. Preserve existing credits and license notices.

Use rustfmt (edition 2024) on plugin Rust sources. Keep JavaScript regression extraction anchors intact unless their tests are updated deliberately. A documentation-only cleanup should not change UI/cache protocol versions or runtime algorithms.

Historical documents and obsolete test examples are archived under `docs/archive/`; they are not current operational instructions.
