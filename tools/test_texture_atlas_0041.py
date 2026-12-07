#!/usr/bin/env python3
"""Exercise the real atlas generator on a synthetic 16x16 PNG."""
import io, json, subprocess, sys, tempfile, zipfile
from pathlib import Path
from PIL import Image
ROOT=Path(__file__).resolve().parents[1]
with tempfile.TemporaryDirectory() as d:
    d=Path(d)
    im=Image.new("RGBA",(16,16))
    for y in range(16):
        for x in range(16):
            im.putpixel((x,y),(x*17,y*17,255 if (x+y)%2 else 0,255))
    buf=io.BytesIO(); im.save(buf,format="PNG")
    with zipfile.ZipFile(d/"pack.zip","w") as z:
        z.writestr("assets/minecraft/textures/block/grass_block_top.png",buf.getvalue())
    subprocess.run([sys.executable,str(ROOT/"tools/generate_texture_atlas.py"),str(d/"pack.zip"),str(d/"textures.json")],check=True)
    atlas=json.loads((d/"textures.json").read_text())
    expected=list(im.resize((8,8),Image.Resampling.NEAREST).tobytes())
    assert len(expected)==256 and atlas["grass_block_top"]==expected
    assert atlas["grass_block"]==expected
    assert expected!=list(im.resize((8,8),Image.Resampling.BOX).tobytes())
print("0041: 8x8 nearest atlas and aliases passed")
