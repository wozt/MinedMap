# 0056: warm ring and prediction debug

The browser always warms the one-tile ring, including corners. During a real grab only, the predictor extends up to three further tiles (24 speculative cells maximum). The visible viewport wins I/O priority, then the ring, then the predictor; both speculative classes share two of eight I/O slots. Outside the wanted area, detached canvases and pending jobs are released.

Add to the existing `[interface]` section of `config.ini`:

```ini
show_prediction_debug = true
```

The default is false; older INI files without the key are valid and are not rewritten. Newly generated INI files include it. This exposes a checkbox, not the debug mode itself. The checkbox starts unchecked. The debug overview displays the actual tile canvases at half CSS scale, with a centered 40% logical viewport. White/blue/yellow outlines identify visible/ring/prediction tiles; dotted means waiting and dashed loading. Leaving the inner frame while dragging terminates the grab without inertia. The physical Z level and world center do not change. At small window sizes, some off-screen predictions cannot fit in the overview; the HUD still reports them. Disable debug to return to the ordinary full-screen map.

No terrain/cache regeneration or persistent browser tile cache is introduced.
