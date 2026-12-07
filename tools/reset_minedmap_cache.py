#!/usr/bin/env python3
"""Remove only obsolete MinedMap-generated images and old checkpoint; dry-run by default.
Stop the Pumpkin instance before --apply. Never touches Minecraft world files.
"""
import argparse
import pathlib
import shutil
import re

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('root',type=pathlib.Path,help='.../plugins/data/minedmap-pumpkin')
    p.add_argument('--apply',action='store_true',help='perform deletion after reviewing dry-run')
    p.add_argument('--reset-v2',action='store_true',help='ALSO erase the new maps-v2 cache and v2 checkpoint')
    a=p.parse_args();root=a.root.absolute()
    if root.name!='minedmap-pumpkin' or root.parent.name!='data' or root.parent.parent.name!='plugins' or not root.is_dir() or root.is_symlink():p.error('Expected an existing non-symlink .../plugins/data/minedmap-pumpkin directory')
    root=root.resolve()
    targets=[]
    def cache_dirs(base):
        if base.is_symlink() or not base.is_dir():return
        for x in base.iterdir():
            if re.fullmatch(r'tiles-v1-n\d+',x.name) and x.is_dir() and not x.is_symlink():targets.append(x)
    cache_dirs(root)
    for x in root.iterdir():
        if x.is_symlink():continue
        if (re.fullmatch(r'atlas-v2-[0-9a-f]+',x.name) or x.name=='atlas-classic-v2') and x.is_dir():cache_dirs(x)
        elif re.fullmatch(r'recovery-backup-\d{8}-\d{6}(?:-\d+)?',x.name) and x.is_dir():
            # Backups made by recover_0030_1 contain old archive copies only.
            files=[y for y in x.rglob('*') if y.is_file() or y.is_symlink()]
            if files and all(not y.is_symlink() and y.suffix=='.mmr' for y in files):targets.append(x)
    old=root/'render-job.json'
    if old.is_file() and not old.is_symlink():targets.append(old)
    if a.reset_v2:
        for name in ('maps-v2','render-job-v2.json'):
            x=root/name
            if x.exists() and not x.is_symlink():targets.append(x)
    total=0
    for x in sorted(set(targets)):
        if not x.resolve().is_relative_to(root):raise SystemExit(f'Unsafe target: {x}')
        n=sum(y.stat().st_size for y in x.rglob('*') if y.is_file() and not y.is_symlink()) if x.is_dir() else x.stat().st_size
        print(f'{"DELETE" if a.apply else "WOULD DELETE"} {n/1024**2:10.1f} MiB {x}')
        total+=n
    print(f'Total: {total/1024**3:.2f} GiB; {len(set(targets))} targets')
    if a.apply:
        for x in sorted(set(targets)):
            if x.is_dir():shutil.rmtree(x)
            else:x.unlink()
        print('Old generated map cache removed. Minecraft world, textures, configuration and plugins untouched.')
    else:print('Dry-run only. Stop Pumpkin and add --apply to delete these targets.')
if __name__=='__main__':main()
