#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
rev=28e38cab7c1f03f86364ef704f705bebcc13cb3d
out=plugins/minedmap-pumpkin/generated
mkdir -p "$out"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git init -q "$tmp/pack"
git -C "$tmp/pack" fetch -q --depth=1 https://github.com/Athemis/PixelPerfectionCE.git "$rev"
test "$(git -C "$tmp/pack" rev-parse FETCH_HEAD)" = "$rev"
git -C "$tmp/pack" archive --format=zip FETCH_HEAD assets/minecraft/textures/block > "$tmp/pack.zip"
python3 tools/generate_texture_atlas.py "$tmp/pack.zip" "$out/textures.json"
python3 - "$out/textures.json" <<'EOF'
import json,sys
x=json.load(open(sys.argv[1])); assert len(x)>=500 and all(len(v)==256 for v in x.values())
assert all(k in x for k in ('stone','dirt','grass_block','oak_planks','water'))
EOF
git -C "$tmp/pack" show FETCH_HEAD:LICENSE.md > "$out/LICENSE-textures.md"
git -C "$tmp/pack" show FETCH_HEAD:README.md > "$out/UPSTREAM-README.md"
cat > "$out/TEXTURE-NOTICE.txt" <<EOF
Pixel Perfection Community Edition; original art XSSheep, community updates by StonePendant, freejusticehere, Stingraych, Nova_Wostra, lazerl0rd and contributors.
Source: https://github.com/Athemis/PixelPerfectionCE/tree/$rev
License: CC BY-SA 4.0 https://creativecommons.org/licenses/by-sa/4.0/
Changes: block PNGs only, first animation frame, resampled to 8x8 RGBA with nearest neighbour, aliases added; distributed atlas remains CC BY-SA 4.0.
Minecraft game assets are not fetched. MinedMap code retains its existing license.
EOF
