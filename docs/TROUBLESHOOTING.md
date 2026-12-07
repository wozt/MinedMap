# Troubleshooting

Start with the server log and `curl -fsS http://127.0.0.1:8100/status.json | jq .` (adjust host/port). Inspect `settings_error`, `source_error`, `offline_sources`, `dimensions`, `zoom`, `offline`, `last_offline`, `nether_requested`, `nether_ceiling`, and `spawn_positions`.

| Symptom | Check |
|---|---|
| Plugin fails to load | Tested host release, permissions, bind address, valid INI, atlas |
| Browser blank in one dimension | Compare saved region counts, cached chunks and published zoom counts; center at known terrain (e.g. 0,0) |
| Nether looks wrong | Effective height and ceiling fallback; avoid rebuilding Overworld |
| Red border absent | Actual border diameter/center in status; a default huge border may be outside viewport |
| AMP field missing | Template cache versus instance manifest; back up manifest before changing |
| Render stops | TPS threshold, paused state, pending checkpoint, source errors |
| Missing tiles after expansion | Run missingrender for affected dimension |
| UI version mismatch / proxy error | Verify deployed WASM, direct HTTP vs reverse proxy, hard refresh browser |

A successful global fullrender report does not break down every dimension. Inspect per-dimension cache and zoom counts instead. `waiting_for_loaded_chunks` refers to live capture and does not by itself mean offline rendering failed.

Do not delete `maps-v4` or the checkpoint to troubleshoot display issues. If a render or quality rebuild is interrupted, preserve the plugin data and restart cleanly. `clearworld` is a deliberate destructive cache operation, not a routine troubleshooting step.
