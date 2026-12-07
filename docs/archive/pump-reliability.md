# Pump reliability (0006)

- Watch create/modify/remove events for terrain regions, plus a periodic 60-second rescan.
- Retry failed generation in watch mode. One-shot generation returns an error on region failure.
- Check size, modification time and (Unix) inode/device/ctime before and after each Pump read, before saving its results.
- Failed reads abort the downstream tile/metadata generation for that pass. Previously saved intermediate data and lightmaps may already have been updated for other successful regions: this is not a transactional world snapshot.
- Concurrent writes cannot be ruled out absolutely with metadata checks. Use an offline copy for guaranteed consistency. Do not edit the registry while rendering. Use separate output folders for different worlds/registries.
- Compare Anvil/Pump PNGs and JSON metadata with tools/compare_pump_anvil.py. Differences can originate in the converter as well as the renderer; investigate before deployment.
- For a live test, use a disposable copy of a world, never deliberately corrupt production data.
