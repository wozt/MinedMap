# 0061 — Continuous loading and retained pixels

Independent fallback branches share a bounded asynchronous priority queue. Visible native work is dispatched first, then visible descendants by depth, then the static coarse ring. No global barrier; idle slots can run ring requests even while visible requests are in flight. Existing HTTP timeout, cancellation and configurable limits remain in place. Index requests are independent and obsolete bounds are cancelled. Z2 composition and the existing Z1 worker are unchanged; no new native threads.

Painted outgoing cells are retained without new requests: two tiles around the viewport, with a three-second grace period up to two additional tiles away, and at most 64 retained cells after synchronization. Old dimensions are still disposed. Ring debug marks retained cells amber. The cache and fullrender formats are unchanged.
