#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# 0043: the repository atlas is the single source of truth.
# Only publish an atlas for which you have the necessary redistribution rights.
out=plugins/minedmap-pumpkin/generated
atlas=textures.json
python3 tools/validate_repository_atlas.py "$atlas"
mkdir -p "$out"
install -m 0644 "$atlas" "$out/textures.json"
# Do not mislabel a user-supplied atlas as Pixel Perfection or Creative Commons.
for f in LICENSE-textures.md UPSTREAM-README.md TEXTURE-NOTICE.txt; do
    test -s "texture-notices/$f" || { echo "Missing texture-notices/$f" >&2; exit 1; }
    install -m 0644 "texture-notices/$f" "$out/$f"
done
sha256sum "$out/textures.json"
