# 0043 — Repository atlas

The build embeds the root `textures.json` (8x8 RGBA, 256 integers per block).
The 0042 remote pack fetch is replaced with local validation and copying.
The runtime default remains `embedded`; custom/auto/classic modes still work.
CI builds and publishes the exact atlas from the checked-out commit and its notices.
No JAR or original PNG archive is required by CI. Do not commit the client JAR.

Before building, provide accurate `texture-notices/LICENSE-textures.md`,
`texture-notices/UPSTREAM-README.md` and `texture-notices/TEXTURE-NOTICE.txt`.
Do not claim a Creative Commons license for Mojang artwork or other assets
without permission. Only distribute an atlas and WASM when authorized.
The JSON preserves pixel values; changing format does not remove copyright.

Run `python3 tools/validate_repository_atlas.py textures.json`, then
`bash plugins/minedmap-pumpkin/build.sh`. Reset maps-v2 and render-job-v2.json
with the server stopped when changing the atlas. No rendering, scheduler,
compression, or cache format code is modified by this patch.
