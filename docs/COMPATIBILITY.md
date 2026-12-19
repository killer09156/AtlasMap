# Compatibility research notes

Research source: official Starling and Horizon documentation.

- Starling states that it runs Horizon mods.
- Starling documents content mods (`.hmod`) and native mods; its older `.hnmod` and earlier WebAssembly formats are no longer supported on the current line.
- Horizon's official Minimap is a native mod. The game provides the minimap drawing path; the native mod configures it.
- The current Sunrise documentation describes `.smod` for Sunrise native mods. This must not be assumed to be the format for Starling 0.9.3 without checking that exact build.
- Fabric/NeoForge `.jar` mods do not run directly because they target Minecraft's Java runtime, which Horizon does not have.

Before coding, pin the exact Starling 0.9.3 source revision and inspect the matching official Minimap source and native-mod template.
