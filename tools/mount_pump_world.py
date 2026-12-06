#!/usr/bin/env python3
"""Expose existing terrain directories inside the Pumpkin WASI data preopen.
Run as root on the Docker host with Minecraft stopped, but AMP container running.
Only mounts are changed; no world file is copied or modified. Mounts are ephemeral.
"""
import argparse, json, os, re, subprocess, sys
from pathlib import Path, PurePosixPath
DIMS=('overworld','the_nether','the_end')
REGION=re.compile(r'r\.-?\d+\.-?\d+\.pump\Z')
def run(*args):
    return subprocess.check_output(args,text=True).strip()
def inspect(container):
    return json.loads(run('docker','inspect',container))[0]
def pick(a):
    if a.container:return inspect(a.container)
    ids=run('docker','ps','-q').splitlines()
    matches=[]
    for ident in ids:
        obj=inspect(ident)
        if any(n.get('IPAddress')==a.container_ip for n in obj['NetworkSettings']['Networks'].values()):matches.append(obj)
    if len(matches)!=1:raise ValueError(f'Expected exactly one running container at {a.container_ip}; got {len(matches)}. Use --container NAME.')
    return matches[0]
def mapped(obj,path):
    matches=[]
    for m in obj.get('Mounts',[]):
        src=Path(m['Source']).resolve()
        if path.is_relative_to(src):matches.append((len(src.parts),str(PurePosixPath(m['Destination'])/path.relative_to(src).as_posix())))
    if not matches:raise ValueError(f'Not in a Docker volume/bind mount: {path}')
    return max(matches)[1]
def decode_mount(s):return re.sub(r'\\([0-7]{3})',lambda m:chr(int(m[1],8)),s)
def mountinfo(pid):
    result={}
    for line in Path(f'/proc/{pid}/mountinfo').read_text().splitlines():
        fields=line.split();result[decode_mount(fields[4])]=set(fields[5].split(','))
    return result
def view(pid,path):return Path(f'/proc/{pid}/root')/path.lstrip('/')
def same(a,b):
    try:return os.path.samefile(a,b)
    except OSError:return False
def ns(pid,*args):
    subprocess.run(['nsenter','--target',str(pid),'--mount','--root','--wd','--',*args],check=True)
def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--world',type=Path,required=True);p.add_argument('--data',type=Path,required=True)
    group=p.add_mutually_exclusive_group(required=True);group.add_argument('--container');group.add_argument('--container-ip')
    modes=p.add_mutually_exclusive_group();modes.add_argument('--check',action='store_true');modes.add_argument('--unmount',action='store_true')
    a=p.parse_args();mounted=[];pid=None
    try:
        if os.geteuid()!=0:raise ValueError('Run with sudo on Docker host')
        world=a.world.resolve(strict=True);data=a.data.resolve(strict=True)
        if not world.is_dir() or not data.is_dir() or world.is_relative_to(data) or data.is_relative_to(world):raise ValueError('World and plugin data must be separate directories')
        offline=data/'offline';marker=offline/'world.txt';registry=offline/'pump-5023.tsv'
        if offline.is_symlink() or marker.is_symlink() or registry.is_symlink() or not marker.is_file() or marker.read_text().strip()!=world.name or not registry.is_file():raise ValueError('Expected existing offline/world.txt and pump-5023.tsv for this world; stage one region first')
        obj=pick(a);pid=obj['State']['Pid']
        if not obj['State']['Running'] or pid<=0:raise ValueError('AMP container must be running; stop Minecraft only')
        if os.readlink(f'/proc/{pid}/ns/mnt')==os.readlink('/proc/self/ns/mnt'):raise ValueError('Container shares host mount namespace; refusing')
        data_inside=mapped(obj,data)
        if not same(data,view(pid,data_inside)):raise ValueError('Plugin data mount does not match host path')
        # Do not rely on propagation of host bind mounts into Docker.
        plans=[]
        for dim in DIMS:
            src=world/'dimensions'/'minecraft'/dim/'region';dst=offline/dim/'region'
            if not src.is_dir() or src.is_symlink() or dst.is_symlink() or dst.parent.is_symlink():raise ValueError(f'Unexpected source/target directory: {src} / {dst}')
            source=mapped(obj,src);target=str(PurePosixPath(data_inside)/'offline'/dim/'region')
            if not same(src,view(pid,source)):raise ValueError(f'Source not visible in container: {source}')
            count=sum(f.is_file() and not f.is_symlink() and REGION.fullmatch(f.name) is not None for f in src.iterdir())
            flags=mountinfo(pid).get(target)
            if flags is not None and (not same(src,view(pid,target)) or 'ro' not in flags):raise ValueError(f'Unexpected existing mount at {target}; refusing to change it')
            plans.append((src,dst,source,target,count,flags is not None))
        print(f'Container: {obj["Name"]} (PID {pid})')
        for src,dst,source,target,count,already in plans:print(f'{src.parent.name}: {count} regions; {source} -> {target}; {"already mounted RO" if already else "not mounted"}')
        if a.check:print('Check passed; no changes.');return
        for src,dst,source,target,count,already in plans:
            if inspect(obj['Id'])['State']['Pid']!=pid:raise ValueError('Container restarted during operation')
            if a.unmount:
                if already:ns(pid,'umount',target)
                continue
            if not already:
                dst.mkdir(parents=True,exist_ok=True)
                if not same(dst,view(pid,target)):raise ValueError(f'Destination not visible in container: {target}')
                ns(pid,'mount','--bind',source,target);mounted.append(target)
                ns(pid,'mount','-o','remount,bind,ro,nosuid,nodev,noexec',target)
            flags=mountinfo(pid).get(target,set())
            if 'ro' not in flags or not same(src,view(pid,target)):raise ValueError(f'Read-only mount verification failed: {target}')
            actual=sum(f.is_file() and REGION.fullmatch(f.name) is not None for f in view(pid,target).iterdir())
            if actual!=count:raise ValueError(f'Region count changed during mount: {target}')
        print('Unmounted; original staged files are visible again.' if a.unmount else f'Verified {sum(v[4] for v in plans)} regions via read-only mounts. Start Minecraft; inspect status.json before fullrender.')
    except (OSError,ValueError,KeyError,subprocess.CalledProcessError) as e:
        for target in reversed(mounted):
            try:ns(pid,'umount',target)
            except Exception as cleanup:print(f'WARNING: rollback failed for {target}: {cleanup}',file=sys.stderr)
        p.exit(1,f'ERROR: {e}\n')
if __name__=='__main__':main()
