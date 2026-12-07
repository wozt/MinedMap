# 0053: navigation and Nether
- Drag updates are throttled to 100 ms; no persistent browser bitmap cache.
- Missing native tiles use a read-only sparse cover of published descendants, coarsest first, up to 128 source tiles per visible cell. Native tiles replace the fallback on publication. No server rendering from HTTP.
- Region ordering uses Chebyshev rings, then aligned power-of-two groups. Resumed pending regions are reordered; the in-progress region is retained.
- Nether defaults to Y=75 (environment override remains supported). Both offline and live retain the ceiling block when no air pocket exists in a column. Existing Nether cache requires explicit re-render; Overworld and End are compatible.
- Storage remains maps-v4, compression config and renderer budgets unchanged.
