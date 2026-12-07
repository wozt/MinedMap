# Patch 0011: discovery diagnostics and cursor biome

The new HTML references a versioned JavaScript URL. Reload the page after restart.
The status API exposes online/matching players, chunk probes, misses and completed tiles.
When no matching player is online, the scheduler probes each dimension's spawn neighbourhood, without forcing any chunk load. Existing tile images remain readable; biome data is available only after a tile is refreshed. The biome grid records the biome of the rendered surface, not the player's Y. The existing Nether interior projection is unchanged.

No offline region access is added: an empty server with no loaded chunks can still have an empty map. Runtime verification is required.
