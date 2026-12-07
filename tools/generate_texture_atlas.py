#!/usr/bin/env python3
"""Extract a compact top-face texture atlas from your own Minecraft client JAR/resource ZIP."""
import argparse, io, json, zipfile
from pathlib import Path
from PIL import Image

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("archive",type=Path);p.add_argument("output",type=Path);a=p.parse_args()
    prefix="assets/minecraft/textures/block/"
    with zipfile.ZipFile(a.archive) as z:
        names={n[len(prefix):-4]:n for n in z.namelist() if n.startswith(prefix) and n.endswith(".png") and "/" not in n[len(prefix):]}
        if not names: p.error("No Minecraft block textures in archive")
        tiles={}
        for name,path in sorted(names.items()):
            if z.getinfo(path).file_size>8*1024*1024:continue
            with Image.open(io.BytesIO(z.read(path))) as im:
                if im.width<1 or im.height<im.width or im.width>1024:continue
                # Animated textures: use the first square frame.
                im=im.convert("RGBA").crop((0,0,im.width,im.width)).resize((8,8),Image.Resampling.NEAREST)
                tiles[name]=list(im.tobytes())
        for name in sorted(list(tiles)):
            if name.endswith("_top"):tiles[name[:-4]]=tiles[name]
        for block,tex in {"grass_block":"grass_block_top","water":"water_still","lava":"lava_still","snow_block":"snow","farmland":"farmland","grass_path":"dirt_path_top"}.items():
            if tex in tiles:tiles[block]=tiles[tex]
        for name in list(tiles):
            if name.endswith("_planks"):
                for suffix in ("_slab","_stairs","_fence","_fence_gate"):
                    tiles.setdefault(name[:-7]+suffix,tiles[name])
    a.output.parent.mkdir(parents=True,exist_ok=True)
    tmp=a.output.with_suffix(a.output.suffix+".tmp");tmp.write_text(json.dumps(tiles,separators=(",",":")),encoding="utf-8");tmp.replace(a.output)
    print(f"{len(tiles)} texture entries; {a.output.stat().st_size} bytes")
if __name__=="__main__":main()
