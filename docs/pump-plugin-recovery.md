# 0030.1 — cache recovery and browser fallback

The HTTP chunk API is independent of the derived zoom pyramid. At zoom levels
0..2 (Leaflet native zoom 0..2), the browser progressively paints existing chunk
PNGs if a composite is pending. Four image requests run concurrently. Wider
views still require the pyramid. The scheduler completes a requested root before
starting the next one; status.json exposes zoom queue, build and error counters.
No terrain is generated. This does not claim to fix every WASI filesystem or PNG
encoder failure; inspect zoom.last_error and server logs if composites fail.

For cache layouts split by 0029, use the separate offline recovery script with
Pumpkin stopped. It copies only missing checksum-verified records, preserves
canonical records on collisions, and retains the old atlas directory. Cancel the
old render checkpoint and use missingrender to reconcile the inventory. Different
atlas styles can coexist until tiles are explicitly rerendered.
