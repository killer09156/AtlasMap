# AtlasCraft feature specification

## Milestone 0 — compatibility discovery
- Confirm exact Starling 0.9.3 build/revision and active mod API.
- Confirm whether this build expects Horizon native `.hmod` source packages or a Sunrise `.smod` package.
- Inspect the official Minimap mod's manifest, API hooks, settings, and build instructions for the same pinned game revision.
- Do not guess a manifest format or revision pin.

## Milestone 1 — minimap configuration
- Square shape.
- Upper-left HUD position.
- North-up orientation.
- Terrain colors supplied by the game's supported minimap renderer.
- Player marker.
- Target coverage: 128 blocks; confirm whether this means radius or total width.

## Milestone 2 — information overlays
- X/Y/Z coordinates.
- Nearby entity markers, only where the public API exposes safe client-visible entity data.
- Distinguish hostile creatures from passive animals if the API exposes entity categories.

## Milestone 3 — exploration tools
- User-created waypoints.
- Large map screen.
- Saved map exploration data, if supported.

## Non-goals for the first prototype
- No x-ray view or hidden-entity detection.
- No reading server-private data.
- No claims of compatibility until built and tested on Starling 0.9.3.
