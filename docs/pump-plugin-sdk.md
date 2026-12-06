# Pumpkin plugin SDK smoke test (0008)

Build using `bash plugins/minedmap-pumpkin/build.sh`. The nested workspace isolates
SDK dependencies from the native CLI. Commit its Cargo.lock after building.
SDK pinned to 0.2.1+26.3-26.51, matching the previously working tweaks plugin.
The component runs a synthetic in-memory terrain render on load, then logs world
metadata once from a scheduled callback. It neither requests terrain nor opens
files or sockets. The scheduler callback becomes a no-op until unload cancels it.

Optional Pumpkin configuration (import changes in AMP if necessary):

```toml
[plugins.overrides.minedmap-pumpkin.environment]
MINEDMAP_PORT = "8100"
MINEDMAP_BIND = "0.0.0.0"
```

Defaults: 127.0.0.1:8080. No permission grants needed for this probe.
This is not yet a web map: future work must validate chunk access (especially
unloaded chunks), permissions, bounded scheduling and HTTP lifecycle. Do not
assume that plugin data-directory permissions allow access to world saves.
