# 0041 — Native 8x8 pixel textures

Generate a NEW custom atlas from the original private client JAR or pack:

```sh
python3 tools/generate_texture_atlas.py CLIENT.jar textures.json
```

Each texture contains 256 RGBA bytes (8x8). Old 64-byte entries are rejected.
Do not upscale the old atlas: the BOX filter has already destroyed details.
Keep private game textures out of Git. The public embedded atlas is regenerated
from the same pinned CC BY-SA pack by the build script. If desired, move the
custom textures.json aside to select the embedded pack in auto mode.

Stop Pumpkin before replacing the custom atlas or deleting maps-v2,
render-job-v2.json and render-result-v2.json in the plugin data folder only.
Then start the new WASM and run minedmap fullrender. Keep render-settings.json.
Z1 tiles remain 512x512, with 8 pixels per block and 128 pixels per chunk.
The 0040 lossless nearest pyramid, 0038 live queue and 0039 host isolation are unchanged.
Opaque non-biome textures use their actual RGB, retaining existing relief shading.
Biome tint and transparency compositing remain in place. Low zooms necessarily
lose spatial detail by nearest sampling. The status exposes texture_patch and
texture_pixels_per_block. CI verifies the actual generator and embedded startup.
