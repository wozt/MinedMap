#!/usr/bin/env python3
"""Load the actual component on a disposable Pumpkin server, not a real world."""
import json
import os
import pathlib
import pty
import select
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
import urllib.error

server, plugin = [pathlib.Path(p).resolve(strict=True) for p in sys.argv[1:]]
with tempfile.TemporaryDirectory(prefix="minedmap-ci-") as temp:
    root = pathlib.Path(temp)
    (root / "plugins").mkdir()
    shutil.copyfile(plugin, root / "plugins/minedmap-pumpkin.wasm")
    (root / "pumpkin.toml").write_text('''[telemetry]
enabled = false
[plugins]
ask_permission_confirmation = false
allow_unsigned = true
[plugins.overrides.minedmap-pumpkin]
allowed_permissions = ["network.tcp.bind", "fs.read.data", "fs.write.data", "world.saved.read"]
[plugins.overrides.minedmap-pumpkin.environment]
MINEDMAP_PORT = "18100"
MINEDMAP_BIND = "127.0.0.1"
''')
    master, slave = pty.openpty()
    proc = subprocess.Popen([str(server)], cwd=root, stdin=slave, stdout=slave, stderr=slave,
                            env={**os.environ, "TERM": "xterm", "NO_COLOR": "1"})
    os.close(slave)
    output = bytearray()
    def drain(timeout=0.25):
        if select.select([master], [], [], timeout)[0]:
            try:
                chunk = os.read(master, 65536)
            except OSError:
                return
            output.extend(chunk)
            sys.stdout.buffer.write(chunk)
            sys.stdout.flush()
    try:
        deadline = time.monotonic() + 180
        while time.monotonic() < deadline and proc.poll() is None:
            drain()
            if b"Server is now running" in output and b"MinedMap: HTTP listening" in output:
                try:
                    with urllib.request.urlopen("http://127.0.0.1:18100/status.json", timeout=3) as response:
                        status = json.load(response)
                    assert status["source_backend"] == "pumpkin-saved-world", status
                    with urllib.request.urlopen("http://127.0.0.1:18100/identity.json", timeout=3) as response:
                        assert json.load(response) == {"recognized": False, "authenticated": False}
                        assert response.headers.get("Cache-Control") == "no-store"
                    with urllib.request.urlopen("http://127.0.0.1:18100/chat.json", timeout=3) as response:
                        assert json.load(response) == {"recognized": False, "authenticated": False, "name": None, "messages": []}
                        assert response.headers.get("Cache-Control") == "no-store"
                    req = urllib.request.Request("http://127.0.0.1:18100/chat/send", data=b"hello", headers={"Content-Type":"text/plain"}, method="POST")
                    try:
                        urllib.request.urlopen(req, timeout=3)
                        raise AssertionError("Unauthenticated chat accepted")
                    except urllib.error.HTTPError as e:
                        assert e.code == 403, e.code
                    assert "offline_sources" in status, status
                    assert status["texture_source"] == "embedded", status
                    assert status["texture_count"] >= 1000, status
                    assert status["texture_pixels_per_block"] == 8, status
                    assert status["texture_patch"] == "0041", status
                    assert status["image_patch"] == "0051", status
                    assert status["navigation_patch"] == "0072", status
                    assert status["interface"]["show_prediction_debug"] is False, status
                    assert status["nether_ceiling"] == 75, status
                    # HTTP can become ready before the first capture callback.
                    # Keep polling within the existing 180-second deadline.
                    if not status["cache_ready"]:
                        continue
                    assert status["webp_quality"] == "lossless", status
                    assert status["z1_codec"] == "browser-z12", status
                    print("MinedMap status:", json.dumps(status), flush=True)
                    break
                except (OSError, ValueError):
                    pass
        else:
            raise RuntimeError("MinedMap HTTP startup failed")
        os.write(master, b"stop\r")
        deadline = time.monotonic() + 30
        while proc.poll() is None and time.monotonic() < deadline:
            drain()
        if proc.wait(timeout=5) != 0:
            raise RuntimeError("Pumpkin did not stop cleanly")
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
        os.close(master)
print("MinedMap WASM smoke passed; empty world only.")
