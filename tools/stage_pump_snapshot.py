#!/usr/bin/env python3
"""Stage existing PUMP terrain into the MinedMap plugin's private data folder.
Run against a stopped server or a consistent backup. Never modifies the source.
"""
import argparse
import os
import re
import shutil
import struct
import tempfile
from pathlib import Path

DIMS = {'overworld': 'region', 'the_nether': 'DIM-1/region', 'the_end': 'DIM1/region'}
MAGIC = b'PUMP\x00\x00\x00\x01'
REGION = re.compile(r'r\.(-?\d+)\.(-?\d+)\.pump\Z')


def real_dir(path):
    if path.is_symlink():
        raise ValueError(f'Symlink directory refused: {path}')
    if path.exists() and not path.is_dir():
        raise ValueError(f'Not a directory: {path}')
    return path


def stamp(path):
    st = path.stat()
    return (st.st_size, st.st_mtime_ns, st.st_ino)


def check_region(path, coords):
    if path.is_symlink() or not path.is_file():
        raise ValueError(f'Not a regular region file: {path}')
    with path.open('rb') as src:
        h = src.read(16)
    if len(h) != 16 or h[:8] != MAGIC or struct.unpack('>ii', h[8:]) != coords:
        raise ValueError(f'Invalid PUMP header or coordinates: {path}')
    if path.stat().st_size < 8448:
        raise ValueError(f'Truncated PUMP region: {path}')


def atomic_copy(source, target):
    before = stamp(source)
    fd, name = tempfile.mkstemp(prefix='.stage-', dir=target.parent)
    os.close(fd)
    temp = Path(name)
    try:
        shutil.copy2(source, temp)
        if stamp(source) != before or temp.stat().st_size != before[0]:
            raise ValueError(f'Source changed during copy: {source}')
        with temp.open('rb') as f:
            os.fsync(f.fileno())
        temp.replace(target)
    finally:
        temp.unlink(missing_ok=True)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--world', type=Path, required=True, help='world root (not region directory)')
    p.add_argument('--data', type=Path, required=True, help='plugins/data/minedmap-pumpkin')
    p.add_argument('--registry', type=Path, required=True)
    p.add_argument('--world-id', default=None)
    p.add_argument('--dimension', choices=['all', *DIMS], default='all')
    mode = p.add_mutually_exclusive_group(required=True)
    mode.add_argument('--region', nargs=2, type=int, metavar=('RX', 'RZ'))
    mode.add_argument('--all', action='store_true', help='stage every region in selected dimension(s)')
    p.add_argument('--check', action='store_true', help='dry run, no changes')
    p.add_argument('--replace', action='store_true', help='replace existing staged files; no render job may be active')
    a = p.parse_args()
    try:
        if a.region and a.dimension == 'all':
            raise ValueError('--region requires one --dimension')
        world = a.world.resolve(strict=True)
        data = a.data.resolve(strict=True)
        if not world.is_dir() or not data.is_dir():
            raise ValueError('World and plugin data folder must already exist')
        if world == data or world.is_relative_to(data) or data.is_relative_to(world):
            raise ValueError('World and plugin data directories must not overlap')
        world_id = a.world_id or world.name
        if not world_id or '\n' in world_id or len(world_id) > 100:
            raise ValueError('Invalid world ID')
        root = real_dir(data / 'offline')
        marker = root / 'world.txt'
        if marker.is_symlink() or (marker.exists() and marker.read_text().strip() != world_id):
            raise ValueError('Existing offline snapshot is for another world')
        registry = a.registry.resolve(strict=True)
        with registry.open(encoding='utf-8') as f:
            header = f.readline().rstrip('\n').split('\t')
        if len(header) != 4 or header[:3] != ['PUMP_REGISTRY', '1', '5023'] or not re.fullmatch(r'[0-9a-fA-F]{40}', header[3]):
            raise ValueError('Expected generated DataVersion 5023 registry')
        inputs = []
        for dim, legacy in DIMS.items():
            if a.dimension not in ('all', dim):
                continue
            source = world / 'dimensions' / 'minecraft' / dim / 'region'
            if not source.is_dir():
                source = world / legacy
            if not source.is_dir():
                if a.dimension == dim:
                    raise ValueError(f'No terrain region directory for {dim}')
                continue
            dest = real_dir(real_dir(root / dim) / 'region')
            paths = [source / f'r.{a.region[0]}.{a.region[1]}.pump'] if a.region else sorted(source.glob('r.*.*.pump'))
            for path in paths:
                match = REGION.fullmatch(path.name)
                if not match:
                    continue
                coords = tuple(map(int, match.groups()))
                if any(abs(c) > 58594 for c in coords):
                    raise ValueError(f'Region outside vanilla bounds: {path}')
                check_region(path, coords)
                target = dest / path.name
                if target.is_symlink():
                    raise ValueError(f'Symlink target refused: {target}')
                if target.exists() and not a.replace:
                    raise ValueError(f'Staged file exists: {target}; use --replace explicitly')
                inputs.append((path, target))
        if not inputs:
            raise ValueError('No matching .pump terrain files found')
        registry_dest = root / 'pump-5023.tsv'
        if registry_dest.is_symlink():
            raise ValueError('Symlink registry target refused')
        if registry_dest.exists() and registry_dest.read_bytes() != registry.read_bytes():
            raise ValueError('Staged registry differs; verify the world/registry before replacing manually')
        total = sum(src.stat().st_size for src, _ in inputs) + (0 if registry_dest.exists() else registry.stat().st_size)
        free = shutil.disk_usage(data).free
        print(f'world={world_id} regions={len(inputs)} bytes={total} free_bytes={free}')
        if total > free:
            raise ValueError('Insufficient disk space (before map cache growth)')
        if a.check:
            print('Check passed; no files modified. Check additional room for the map cache.')
            return
        root.mkdir(exist_ok=True)
        if not registry_dest.exists():
            atomic_copy(registry, registry_dest)
        for i, (src, dst) in enumerate(inputs, 1):
            dst.parent.mkdir(parents=True, exist_ok=True)
            atomic_copy(src, dst)
            if i == len(inputs) or i % 32 == 0:
                print(f'Staged {i}/{len(inputs)} regions', flush=True)
        if not marker.exists():
            marker.write_text(world_id + '\n', encoding='utf-8')
        print('Staging complete. Run /minedmap fullrender in Pumpkin.')
    except (OSError, ValueError) as e:
        p.exit(1, f'ERROR: {e}\n')


if __name__ == '__main__':
    main()
