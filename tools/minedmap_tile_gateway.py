#!/usr/bin/env python3
"""Read-only WebP tile gateway (0035). Bind to loopback or a private Docker bridge."""
import argparse
import re
import urllib.parse
from pathlib import Path
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import BoundedSemaphore

ROUTE = re.compile(r'/zoom-tile/(overworld|the_nether|the_end)/([1-9])/(-?\d{1,7})/(-?\d{1,7})/(map|light)\.webp\Z')
MAX_BYTES = 2*1024*1024

def read_tile(root, path):
    m = ROUTE.fullmatch(path)
    if not m: return None
    dim, level, x, z, kind = m.groups()
    level, x, z = int(level), int(x), int(z)
    if max(abs(x),abs(z)) > 468751//(2**(level-1))+1: return None
    p = root / dim / f'z{level}' / f'{x}_{z}{".light" if kind=="light" else ""}.webp'
    try:
        if level == 1:
            work = root / dim / 'work' / 'z1'
            stamp = work / f'{x}_{z}.stamp'
            if not stamp.resolve().is_relative_to(root): return None
            if stamp.is_file():
                revision = stamp.read_bytes()
                if len(revision) != 8: return None
                p = work / f'{x}_{z}.{revision.hex()}.{kind}.webp'
        if not p.resolve().is_relative_to(root): return None
        with p.open('rb') as f: body=f.read(MAX_BYTES+1)
    except OSError: return None
    if not 12<=len(body)<=MAX_BYTES or body[:4]!=b'RIFF' or body[8:12]!=b'WEBP': return None
    import hashlib
    return body,'image/webp','"'+hashlib.blake2s(body,digest_size=16).hexdigest()+'"'

class Handler(BaseHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def setup(self):
        super().setup(); self.connection.settimeout(15)
    def do_HEAD(self): self.serve(True)
    def do_GET(self): self.serve(False)
    def serve(self, head):
        path=urllib.parse.urlsplit(self.path).path
        if not ROUTE.fullmatch(path): self.send_error(404); return
        tile=read_tile(self.server.root,path)
        if tile:
            body,mime,etag=tile
            unchanged=self.headers.get('If-None-Match')==etag
            self.send_response(304 if unchanged else 200)
            self.send_header('ETag',etag)
            self.send_header('Cache-Control','public, max-age=15, stale-while-revalidate=30')
            self.send_header('Content-Type',mime)
            self.send_header('Content-Length',str(0 if unchanged else len(body)))
            self.send_header('X-Content-Type-Options','nosniff')
            self.end_headers()
            if not head and not unchanged: self.wfile.write(body)
            return
        self.send_error(404, "Tile not ready")
    def log_message(self, fmt,*args):
        if len(args)>1 and str(args[1]).startswith('5'): super().log_message(fmt,*args)

class Server(ThreadingHTTPServer):
    daemon_threads=True
    request_queue_size=64
    slots=BoundedSemaphore(48)
    def process_request(self,request,address):
        if not self.slots.acquire(False): self.shutdown_request(request); return
        try: super().process_request(request,address)
        except BaseException: self.slots.release(); raise
    def process_request_thread(self,request,address):
        try: super().process_request_thread(request,address)
        finally: self.slots.release()

def main():
    p=argparse.ArgumentParser(); p.add_argument('--root',type=Path,required=True); p.add_argument('--upstream',required=True); p.add_argument('--bind',default='127.0.0.1'); p.add_argument('--port',type=int,default=8102); a=p.parse_args()
    upstream=urllib.parse.urlsplit(a.upstream)
    if upstream.scheme!='http' or not upstream.hostname or not upstream.port: p.error('upstream must be http://host:port')
    s=Server((a.bind,a.port),Handler); s.root=a.root.resolve(); s.upstream=upstream
    print(f'MinedMap tile gateway: {a.bind}:{a.port} root={s.root}',flush=True); s.serve_forever()
if __name__=='__main__': main()
