# Installation — Pumpkin WASM

Use the [tested Pumpkin fork](https://github.com/wozt/Pumpkin-chunk-api/releases) and the [MinedMap WASM release](https://github.com/wozt/MinedMap/releases). The release includes `pumpkin-release.txt` identifying the tested host, `minedmap-source.txt`, and checksums. The plugin requires the saved-world extension; an ordinary upstream host is not sufficient.

Stop Pumpkin cleanly, back up the existing WASM, verify the downloaded checksum, and install `minedmap-pumpkin.wasm` in `plugins/`. Preserve `plugins/data/minedmap-pumpkin/` and the Minecraft world. Restart Pumpkin and check the log for `MinedMap: HTTP listening`.

Example `pumpkin.toml` (merge with existing sections rather than duplicating them):

```toml
[plugins.overrides.minedmap-pumpkin]
allowed_permissions = ["network.tcp.bind", "fs.read.data", "fs.write.data", "world.saved.read"]
[plugins.overrides.minedmap-pumpkin.environment]
MINEDMAP_PORT = "8100"
MINEDMAP_BIND = "127.0.0.1"
```

The default listener is `127.0.0.1:8080`. In Docker, bind to `0.0.0.0` only when needed for the private container network. The HTTP service has no authentication; put it behind an appropriately configured reverse proxy with TLS and access restrictions as needed. Player positions and terrain may be sensitive. Configure trust for unsigned plugins according to your host policy; do not globally weaken it unnecessarily.

Check `curl -fsS http://127.0.0.1:8100/status.json` from the appropriate network namespace. The browser is served at `/`.

For AMP, use the [custom template](https://github.com/wozt/pumpkin-amp-template). Updating Pumpkin and updating AMP's instance configuration are separate operations. If new fields are missing, inspect the downloaded template and the instance's `configmanifest.json`; back up before editing. Do not recreate the instance just to add settings.

See [configuration](CONFIGURATION.md) and [commands](COMMANDS.md).
