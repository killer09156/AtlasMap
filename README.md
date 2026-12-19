# AtlasCraft

An independent Minecraft mapping and exploration mod project targeting Starling 0.9.3 / Minecraft 26.3.

## Current status

**Planning scaffold only — not a working or installable mod yet.**

The official Starling documentation describes two relevant mod paths:
- Content mods (`.hmod`) for data/assets, without runtime code.
- Native mods for code-level features such as HUD integration.

A minimap renderer already exists in the Horizon game client, and the official Minimap native mod configures it. AtlasCraft should investigate and extend supported public hooks rather than implement a second terrain renderer blindly.

## Intended features

- Square minimap in the upper-left corner.
- North-up orientation (map does not rotate with the player).
- 128-block display radius/range target (exact interpretation to be confirmed in implementation).
- Terrain colors similar to vanilla map colors.
- Player marker and X/Y/Z coordinates.
- Nearby entity markers, subject to supported API and multiplayer/server rules.
- Waypoints and a larger world-map view as later milestones.

## Compatibility

Target: Starling 0.9.3, Minecraft 26.3, ARM64 Android.

Do not install this scaffold in Starling. It contains project notes only, not a compiled mod package.
