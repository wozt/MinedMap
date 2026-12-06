# 0029 — Embedded textures

Public WASM builds fetch Pixel Perfection CE at `28e38cab7c1f03f86364ef704f705bebcc13cb3d` and embed its derived 4x4 atlas. Install `python3-pil` before running the build script. The atlas and upstream attribution/license are shipped separately alongside the WASM for CC BY-SA 4.0 compliance. Code license is unchanged. The pack targets Minecraft 1.16.2; newer or unmatched blocks retain colour-based rendering. No official Minecraft assets are distributed. Local custom atlases remain private.

`MINEDMAP_TEXTURE_MODE`: `auto` (default, custom file if present, embedded otherwise), `embedded`, `custom` (requires textures.json), `classic`. Restart after changing mode. `status.json` exposes `texture_source` and `texture_count`. Each atlas gets its own cache directory; existing caches remain intact but are not reused. Fullrender is optional. Native builds without generated WASM resources use classic colours unless a custom atlas is supplied.

The CI smoke checks the embedded atlas on a fresh world. It does not benchmark production or validate all block mappings visually.
