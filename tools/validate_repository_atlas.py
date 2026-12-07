#!/usr/bin/env python3
import json, sys
from pathlib import Path

def validate(path):
    p = Path(path)
    if p.stat().st_size > 16 * 1024 * 1024:
        raise ValueError("Atlas exceeds runtime 16 MiB limit")
    x = json.loads(p.read_text(encoding="utf-8"))
    if not isinstance(x, dict) or not 1 <= len(x) <= 10000:
        raise ValueError("Invalid atlas entry count")
    for k, v in x.items():
        if not k or len(k.encode("utf-8")) > 200 or not isinstance(v, list) or len(v) != 256 or any(type(n) is not int or not 0 <= n <= 255 for n in v):
            raise ValueError(f"Invalid 8x8 RGBA entry: {k}")
    required = {"stone", "dirt", "grass_block", "oak_planks", "water", "deepslate", "cherry_planks", "pale_oak_planks", "copper_block"}
    if required - x.keys():
        raise ValueError(f"Missing textures: {sorted(required - x.keys())}")
    print(f"Validated {len(x)} textures, 8x8 RGBA")

if __name__ == "__main__":
    validate(sys.argv[1])
