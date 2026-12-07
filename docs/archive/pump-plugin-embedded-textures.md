# 0029 — Embedded textures

Public WASM builds fetch Pixel Perfection CE at `28e38cab7c1f03f86364ef704f705bebcc13cb3d` and embed its derived 4x4 atlas. Install `python3-pil` before running the build script. The atlas and upstream attribution/license are shipped separately alongside the WASM for CC BY-SA 4.0 compliance. Code license is unchanged. The pack targets Minecraft 1.16.2; newer or unmatched blocks retain colour-based rendering. No official Minecraft assets are distributed. Local custom atlases remain private.

`MINEDMAP_TEXTURE_MODE`: `auto` (default, custom file if present, embedded otherwise), `embedded`, `custom` (requires textures.json), `classic`. Restart after changing mode. `status.json` exposes `texture_source` and `texture_count`. Each atlas gets its own cache directory; existing caches remain intact but are not reused. Fullrender is optional. Native builds without generated WASM resources use classic colours unless a custom atlas is supplied.

The CI smoke checks the embedded atlas on a fresh world. It does not benchmark production or validate all block mappings visually.

# 0042 — Pixel Perfection Legacy embedded atlas

The default WASM build fetches the pinned Pixel Perfection Legacy commit
`3ce5c701f2d167652f071f21144b2b0f46494608` from
https://github.com/NovaWostra/Pixel-Perfection-Chorus-Eddit.
Original artist XSSheep, maintained by Nova_Wostra; additional credits from
upstream pack.txt. The Modrinth listing declares CC BY 4.0 and identifies the
original Pixel Perfection artwork as CC BY-SA 4.0. The derived atlas is shipped
under CC BY-SA 4.0 with attribution and both license notices. The MinedMap code
license is unchanged. No Mojang client assets are fetched or bundled.

The existing build.sh calls tools/fetch_embedded_textures.sh, generating the
8x8 RGBA nearest-neighbor atlas, verifying modern block coverage, and embedding
it in the WASM. The existing CI publishes the atlas, notice, license, credits and
checksums. Source revision is pinned; updates require review and a new pin.

MINEDMAP_TEXTURE_MODE defaults to embedded as of 0042. An existing private
textures.json is ignored unless mode is explicitly auto or custom. Those modes
retain their 0041 behavior. Classic mode is unchanged. After switching atlases,
stop the server and remove maps-v2, render-job-v2.json and render-result-v2.json
from the MinedMap plugin data directory before restarting and running fullrender.
Do not remove the Minecraft world or render-settings.json. Unmatched blocks
continue to use the renderer's base colors.
