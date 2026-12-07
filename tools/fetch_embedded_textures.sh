#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# 0042: original libre artwork from the maintained Pixel Perfection Legacy pack.
repo=https://github.com/NovaWostra/Pixel-Perfection-Chorus-Eddit.git
rev=3ce5c701f2d167652f071f21144b2b0f46494608
out=plugins/minedmap-pumpkin/generated
mkdir -p "$out"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git init -q "$tmp/pack"
git -C "$tmp/pack" fetch -q --depth=1 "$repo" "$rev"
test "$(git -C "$tmp/pack" rev-parse FETCH_HEAD)" = "$rev"
# Only block PNGs are interpreted by our generator; no game code or assets from Mojang.
git -C "$tmp/pack" archive --format=zip FETCH_HEAD assets/minecraft/textures/block > "$tmp/pack.zip"
python3 tools/generate_texture_atlas.py "$tmp/pack.zip" "$tmp/textures.json"
python3 - "$tmp/textures.json" <<'EOF'
import json,sys
x=json.load(open(sys.argv[1]))
assert 1000 <= len(x) <= 10000 and all(len(v)==256 for v in x.values()), 'Invalid 8x8 atlas coverage'
assert all(k in x for k in ('stone','dirt','grass_block','oak_planks','water','deepslate','cherry_planks','pale_oak_planks','copper_block')), 'Missing required textures'
EOF
# Preserve the original artwork's share-alike terms; the current pack listing also
# identifies CC BY 4.0 for the Legacy contributions. Both notices are distributed.
license_rev=28e38cab7c1f03f86364ef704f705bebcc13cb3d
curl --fail --silent --show-error --location --retry 3 "https://raw.githubusercontent.com/Athemis/PixelPerfectionCE/$license_rev/LICENSE.md" > "$tmp/LICENSE-textures.md"
test -s "$tmp/LICENSE-textures.md"
grep -qi 'Attribution-ShareAlike 4.0' "$tmp/LICENSE-textures.md"
git -C "$tmp/pack" show FETCH_HEAD:pack.txt > "$tmp/UPSTREAM-README.md"
cat > "$tmp/TEXTURE-NOTICE.txt" <<EOF
Pixel Perfection Legacy (Minecraft 26.3 era), original art by XSSheep; maintained by Nova_Wostra. Additional credits in UPSTREAM-README.md (upstream pack.txt).
Source: https://github.com/NovaWostra/Pixel-Perfection-Chorus-Eddit/tree/$rev
Pack listing and attribution: https://modrinth.com/resourcepack/pixel-perfection-legacy
Legacy listing license: CC BY 4.0 https://creativecommons.org/licenses/by/4.0/
Original Pixel Perfection artwork: CC BY-SA 4.0 https://creativecommons.org/licenses/by-sa/4.0/
Derived block atlas distributed under CC BY-SA 4.0; see LICENSE-textures.md. Original attribution and upstream license notices retained.
Changes: block PNGs only, first animation frame, 8x8 RGBA nearest-neighbor sampling, top-face aliases added. No official Mojang assets fetched. MinedMap code license unchanged.
EOF
for f in textures.json LICENSE-textures.md UPSTREAM-README.md TEXTURE-NOTICE.txt; do
    install -m 0644 "$tmp/$f" "$out/$f"
done
