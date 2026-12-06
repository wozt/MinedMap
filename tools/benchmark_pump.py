#!/usr/bin/env python3
"""Benchmark fresh Pump renders and enforce pixel equivalence with a known build."""
import argparse
import json
from pathlib import Path
import re
import statistics
import subprocess
import tempfile
import time


def compare(a, b):
    from PIL import Image, ImageChops
    total = 0
    for layer in ('map', 'light'):
        files_a = {p.relative_to(a) for p in (a / layer).rglob('*.png')}
        files_b = {p.relative_to(b) for p in (b / layer).rglob('*.png')}
        if not files_a or files_a != files_b:
            raise RuntimeError(f'{layer}: tile sets differ (or empty): only baseline={sorted(files_a-files_b)}, only candidate={sorted(files_b-files_a)}')
        for name in sorted(files_a):
            with Image.open(a/name) as left, Image.open(b/name) as right:
                left = left.convert('RGBA'); right = right.convert('RGBA')
                if left.size != right.size:
                    raise RuntimeError(f'{name}: image sizes differ')
                if left.tobytes() != right.tobytes():
                    channels = ImageChops.difference(left, right).split()
                    mask = channels[0]
                    for channel in channels[1:]: mask = ImageChops.lighter(mask, channel)
                    changed = left.width * left.height - mask.histogram()[0]
                    raise RuntimeError(f'{name}: {changed} differing pixels')
            total += 1
    for name in ('info.json', 'entities.json'):
        if json.loads((a/name).read_text()) != json.loads((b/name).read_text()):
            raise RuntimeError(f'{name}: metadata differs')
    return total


def run(binary, world, registry, output, jobs):
    start = time.perf_counter()
    result = subprocess.run([str(binary), '--jobs', str(jobs), '--image-format', 'png', '--pump-registry', str(registry), str(world), str(output)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    elapsed = time.perf_counter() - start
    match = re.search(r'Processed region files \((\d+) processed, (\d+) unchanged, (\d+) errors\)', result.stdout)
    if result.returncode or not match or int(match[1]) <= 0 or int(match[2]) != 0 or int(match[3]) != 0:
        print(result.stdout)
        raise RuntimeError(f'Incomplete render: {binary}')
    return elapsed, int(match[1])


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--baseline', required=True, type=Path)
    p.add_argument('--candidate', required=True, type=Path)
    p.add_argument('--world', required=True, type=Path)
    p.add_argument('--registry', required=True, type=Path)
    p.add_argument('--jobs', type=int, default=4)
    p.add_argument('--repeat', type=int, default=3)
    args = p.parse_args()
    try:
        import PIL  # noqa: F401
    except ImportError:
        p.error('Install Pillow: sudo apt install python3-pil')
    if args.repeat < 1 or args.jobs < 1: p.error('repeat and jobs must be positive')
    binaries = {'baseline': args.baseline.resolve(), 'candidate': args.candidate.resolve()}
    world, registry = args.world.resolve(), args.registry.resolve()
    if not world.is_dir() or not registry.is_file(): p.error('World or registry does not exist')
    if binaries['baseline'] == binaries['candidate']: p.error('Use two distinct executable files')
    times = {key: [] for key in binaries}
    for i in range(args.repeat):
        with tempfile.TemporaryDirectory(prefix='minedmap-pump-bench-') as tmp:
            root = Path(tmp)
            outputs = {key: root/key for key in binaries}
            order = list(binaries) if i % 2 == 0 else list(reversed(binaries))
            counts = {}
            for key in order:
                seconds, count = run(binaries[key], world, registry, outputs[key], args.jobs)
                times[key].append(seconds); counts[key] = count
                print(f'run {i+1}/{args.repeat} {key}: {seconds:.3f}s regions={count}', flush=True)
            if counts['baseline'] != counts['candidate']:
                raise RuntimeError('Region counts differ')
            tiles = compare(outputs['baseline'], outputs['candidate'])
            print(f'run {i+1}: {tiles} PNG tiles pixel-identical; metadata identical', flush=True)
    old = statistics.median(times['baseline']); new = statistics.median(times['candidate'])
    print(f'baseline median={old:.3f}s candidate median={new:.3f}s speedup={old/new:.2f}x time_saved={(1-new/old)*100:.1f}%')
    print('PASS: identical map/light pixels and metadata in every fresh render')


if __name__ == '__main__':
    main()
