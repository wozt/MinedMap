# Rendering and cache

- Overworld live scan: Y=-64..319; End: Y=0..255.
- Nether live and offline scan starts at configured Y (75 by default), skips the solid ceiling until an air pocket, then selects the floor. If there is no interior air pocket, the actual block at the scan ceiling is the fallback. Changing height rebuilds Nether only after the current offline job ends and rendering is unpaused.
- The 8×8 block atlas is embedded by default. Local custom/auto and classic modes remain available. Preserve atlas identity when updating an existing map.
- Z1 uses compact block recipes; Z2 is composed in the browser; Z3–Z9 use configurable WebP map images. Z0 is a virtual browser zoom. Lightmaps and recipes do not use the configurable lossy quality. Aggregation uses nearest-neighbor sampling.
- Fullrender inventories existing saved regions and prioritizes near spawn. Checkpoints preserve pending regions and progress through restart. Final result can be `complete_with_errors`; inspect the error fields rather than assuming success.

## World Border

Read separately per dimension from Pumpkin. Entire exterior regions are skipped before listing chunk slots; exterior chunks are skipped before reading NBT or sampling live blocks. Partial chunks are masked at column granularity. Previously cached data is retained. The HTTP tile/index paths filter wholly exterior tiles and the browser draws a red rectangle and opaque exterior mask. Mixed cached tiles can still contain exterior data: this is not access control.

After expanding a border, use `missingrender` or `fullrender` for the affected dimension to revisit omitted data. Shrinking a border does not require deleting cache files.

Never reset the complete cache merely because a dimension opens on an empty location. Check its configured browser center first.
