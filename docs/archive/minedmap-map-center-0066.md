# Independent browser views (0066)

Existing config.ini files are accepted unchanged. Append the following section to the plugin data config.ini, not the repository, to customize views. No cache invalidation or rerender is needed.

```ini
[map_center]
; Coordinates in blocks; zoom Z0..Z9 (Z0 is closest).
overworld_x = 0
overworld_z = 0
overworld_zoom = 4
nether_x = 0
nether_z = 0
nether_zoom = 4
end_x = 0
end_z = 0
end_zoom = 4
```

Coordinates are Minecraft block coordinates. Z0 is the closest virtual zoom, Z1 the closest native zoom, Z9 the farthest. Defaults are 0,0,Z4 for every dimension. Settings are polled by the server; reload the browser to apply the initial view. First visits use the configured view; later visits in the same page session preserve the previous view. Spawn and render scheduling are unchanged.
