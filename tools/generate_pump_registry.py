#!/usr/bin/env python3
"""Generate a registry from an explicitly selected Pumpkin source checkout."""
import argparse
import itertools
import json
import re
import subprocess
import hashlib
from pathlib import Path


def values(p):
    if p['type'] == 'boolean': return ['true', 'false']
    if p['type'] == 'int': return list(map(str, range(p['min'], p['max'] + 1)))
    if p['type'] == 'enum': return p['values']
    raise ValueError(f'Unsupported property: {p}')


def build(blocks, props, biomes):
    by_hash = {p['hash_key']: p for p in props}
    states = {}
    for b in blocks:
        name = b['name']
        if ':' not in name: name = 'minecraft:' + name
        ps = [by_hash[h] for h in b['properties']]
        keys = [p['serialized_name'] for p in ps]
        if len(set(keys)) != len(keys): raise ValueError(f'Duplicate properties: {name}')
        combos = list(itertools.product(*(values(p) for p in ps)))
        if len(combos) != len(b['states']): raise ValueError(f'State count mismatch: {name}')
        ids = [s['id'] for s in b['states']]
        if ids != list(range(ids[0], ids[0]+len(ids))): raise ValueError(f'Noncontiguous state IDs: {name}')
        if b['default_state_id'] not in ids: raise ValueError(f'Invalid default: {name}')
        for sid, combo in zip(ids, combos):
            if not 0 <= sid <= 65535 or sid in states: raise ValueError(f'Invalid/duplicate state ID {sid}')
            states[sid] = (name, ','.join(f'{k}={v}' for k,v in zip(keys, combo)))
    if states.get(0) != ('minecraft:air', ''): raise ValueError('State 0 is not air')
    if not 0 < len(biomes) <= 256: raise ValueError('Invalid biome count')
    return states, dict(enumerate('minecraft:'+n for n in sorted(biomes)))


def main():
    p=argparse.ArgumentParser(); p.add_argument('pumpkin', type=Path); p.add_argument('output', type=Path); a=p.parse_args()
    root=a.pumpkin.resolve()
    version=(root/'crates/pumpkin-world/src/chunk/format/anvil.rs').read_text()
    m=re.search(r'WORLD_DATA_VERSION\s*:\s*i32\s*=\s*(\d+)', version)
    if not m or int(m[1]) != 5023: raise SystemExit('Expected Pumpkin WORLD_DATA_VERSION 5023')
    def git(*args): return subprocess.check_output(['git','-C',str(root),*args],text=True).strip()
    sha=git('rev-parse','HEAD')
    if git('status','--porcelain','--untracked-files=normal'): raise SystemExit('Pumpkin checkout must be clean')
    bp=root/'assets/blocks.json'; pp=root/'assets/properties.json'
    bd=root/'assets/datapack/data/minecraft/worldgen/biome'
    files=sorted(bd.glob('*.json'))
    states, biomes=build(json.loads(bp.read_text())['blocks'],json.loads(pp.read_text()),[f.stem for f in files])
    lines=[f'PUMP_REGISTRY\t1\t5023\t{sha}']
    lines += [f'S\t{i}\t{name}\t{props}' for i,(name,props) in sorted(states.items())]
    lines += [f'B\t{i}\t{name}' for i,name in biomes.items()]
    data='\n'.join(lines)+'\n'
    a.output.parent.mkdir(parents=True,exist_ok=True)
    a.output.write_text(data)
    print(f'registry: version=5023 commit={sha} states={len(states)} biomes={len(biomes)} sha256={hashlib.sha256(data.encode()).hexdigest()}')

if __name__=='__main__': main()
