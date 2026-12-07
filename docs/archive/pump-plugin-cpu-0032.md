# 0032 CPU optimizations

No cache format, WebP quality, disk-access policy or checkpoint changes.

- Skip resolved columns and stop scanning immediately when all columns are resolved.
- Resolve NBT section index once per section; borrow names and reuse per-job string buffers.
- Precompute texture alpha and luminance factors.
- During an active offline job, service the zoom queue every four ticks by default; idle, paused or TPS-limited jobs service it every tick. Set MINEDMAP_ZOOM_INTERVAL to 1..20 (1 restores previous behavior). This is cooperative scheduling, not parallel execution.
- Status reports performance_patch and zoom_interval. Existing render_rate remains the global metric.

Benchmark on comparable terrain with identical budgets, clients, texture atlas and zoom queue. The guest remains single-threaded; real native parallel rendering requires a separate host API or worker architecture.
