# 0060 — Parallel wave loading

Visible roots share a breadth-first batch. Each completed image is painted by the existing draw callback; the next depth waits for the current wave. Static ring roots are queued together after visible work and never recurse. HTTP requests retain the 0059 cancellation and timeout logic.

Add to existing sections of config.ini (do not duplicate keys):

```ini
[http]
max_clients = 128
accept_per_cycle = 32
[interface]
parallel_loads = 32
```

Limits reload via existing Settings polling. Existing connections are allowed to finish when a limit is reduced. No map format changes. The browser and proxy may impose additional connection limits.
