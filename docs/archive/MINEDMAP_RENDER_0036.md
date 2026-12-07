# 0036 — render throughput

Preserves maps-v2, WebP quality, all nine levels, and the passive HTTP reader. No cache migration or deletion.

Base lightmaps reuse their already encoded lossless WebP bytes. Constant tiles avoid Lanczos3 work; non-constant tiles still use Lanczos3. Full-size chunk inputs avoid a redundant resize. Sibling bases are grouped within the spawn-prioritized region. Existing partial parents coalesce updates during fullrender (1.5–6 seconds maximum policy delay, or 4–32 new base commits); first publication and newly completed 2x2 groups are not deferred. Dirty markers are persistent; idle/shutdown recovery uses the existing queue. The maximum policy delay is not a wall-clock completion guarantee when the renderer is busy.

The rate improvement is not measured by this patch. Compare global chunks/s on the same server at identical budgets; do not clear maps-v2. `coalesced_checks` counts scheduler deferrals, not unique tiles.
