#!/usr/bin/env python3
"""Compare existing fresh Anvil and Pump renders, including alpha and metadata."""
import argparse
import json
from pathlib import Path
from PIL import Image, ImageChops


def compare(a, b, diff):
    changed = total = errors = 0
    for layer in ('map', 'light'):
        aa = {p.relative_to(a) for p in (a/layer).rglob('*.png')}
        bb = {p.relative_to(b) for p in (b/layer).rglob('*.png')}
        if not aa or aa != bb:
            print(f'{layer}: missing from Pump={sorted(aa-bb)} missing from Anvil={sorted(bb-aa)}')
            errors += 1
        layer_changed = layer_total = 0
        for name in sorted(aa & bb):
            with Image.open(a/name) as x, Image.open(b/name) as y:
                x, y = x.convert('RGBA'), y.convert('RGBA')
                if x.size != y.size:
                    print(f'{name}: size mismatch'); errors += 1; continue
                channels = ImageChops.difference(x, y).split()
                mask = channels[0]
                for c in channels[1:]: mask = ImageChops.lighter(mask, c)
                count = x.width*x.height - mask.histogram()[0]
                layer_total += x.width*x.height
                layer_changed += count
                if count:
                    print(f'{name}: {count} differing pixels')
                    out = diff/name
                    out.parent.mkdir(parents=True, exist_ok=True)
                    mask.point(lambda p: 255 if p else 0).save(out)
        changed += layer_changed; total += layer_total
        print(f'{layer}: {layer_changed}/{layer_total} differing pixels')
    for name in ('info.json', 'entities.json'):
        if json.loads((a/name).read_text()) != json.loads((b/name).read_text()):
            print(f'{name}: differs'); errors += 1
        else: print(f'{name}: identical')
    print(f'total: {changed}/{total} differing pixels, structural_errors={errors}')
    return int(bool(changed or errors or not total))


if __name__ == '__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('anvil', type=Path); p.add_argument('pump', type=Path)
    p.add_argument('--diff', required=True, type=Path)
    args=p.parse_args()
    if args.diff.exists(): p.error('Choose a new diff directory to avoid stale images')
    args.diff.mkdir(parents=True)
    raise SystemExit(compare(args.anvil, args.pump, args.diff))
