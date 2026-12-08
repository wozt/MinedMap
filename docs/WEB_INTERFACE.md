# Web interface

The WASM serves the HTML, JavaScript, Leaflet and worker locally. The browser uses a simple Minecraft coordinate projection: X east/right, Z south/down. Initial positions and zoom are configurable separately for Overworld, Nether and End. The Center button uses those settings (or spawn override); previously visited dimensions keep their session view. Player markers are separate from initial centering.

Native zoom levels Z1–Z9; virtual Z0. Visible native tiles have highest request priority, followed by visible recursive fallback branches and a single coarse peripheral ring. Requests are bounded by `parallel_loads` and obsolete requests are cancelled. Independent branches do not wait for global depth waves.

Short native retention keeps at most 16 formerly visible tiles within one tile of the viewport for less than 900 ms. Coarse ring history is not retained. The zoom transition snapshot is separate: it remains until authoritative replacement coverage arrives, clips out-of-view areas, and is bounded to 4096 pixels per side and 4 Mi pixels. No time-based transition expiry. The border overlay is independent of terrain transitions.

## HTTP routes

- `/`, `/preview-0072.js`, `/leaflet.js`, `/leaflet.css`, `/z1-worker.js`, `/z1-atlas.bin`
- `/status.json`
- `/zoom-index/<dimension>/<level>/<x0>/<z0>/<x1>/<z1>.json`
- `/zoom-fallback/<dimension>/<level>/<x>/<z>.json`
- `/zoom-fallback/<dimension>/<level>/<x>/<z>/children.json`
- `/zoom-tile/<dimension>/<level>/<x>/<z>/blocks.bin` (Z1), `map.webp`, `light.webp`
- `/biome/<dimension>/<block-x>/<block-z>.json`

Dimension IDs: `overworld`, `the_nether`, `the_end`. Map routes are GET/HEAD only. The map itself is unauthenticated; a public map also exposes status and player data. See [installation](INSTALLATION.md).

## Coordinate search and shared links (0069)

Enter integer Minecraft X/Z in the Map panel and submit to move within the active dimension at the current zoom. Copy map link includes dimension, rounded center coordinates and displayed Z0–Z9 zoom (including half steps) in the URL fragment. Opening that link overrides the configured initial view once, provided the dimension is enabled. Normal URLs without a fragment use configured defaults unless Restore last map view is enabled. No automatic URL updates while moving; copy a new link to share the new view. Clipboard failure exposes a selectable URL. No terrain generation or cache changes.

## Browser preferences (0070)

A first-party cookie stores the last active dimension, integer X/Z, displayed zoom (half steps), restore toggle, lightmap, drawer pin, statistics override and permitted ring debug preference for up to one year. Restore is off by default. Explicit valid share links take precedence over a saved view; disabled dimensions are never restored. The Center button continues to use server defaults. The cookie contains no identity or permission and is not an authentication mechanism. Browser profiles do not share preferences. Clearing site cookies resets them.

## Player recognition (0071)

`GET /identity.json` is a private-to-request, non-cacheable recognition hint, not authentication. See [player identity](PLAYER_IDENTITY.md) for deployment and trust boundaries.

## Chat (0072)

See [web chat](WEB_CHAT.md). Chat uses authenticated GET and one bounded POST route. Other routes remain read-only.
