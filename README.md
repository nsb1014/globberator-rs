# globberator-rs

Neutral-clay creature builder for game assets, in Rust. A recipe (spine,
limbs, parts) becomes a skinned clay mesh, procedural clips, game LODs with
baked textures, and review renders — all on the CPU, with no viewer. An AI
agent drives it through the CLI or the MCP server (`globberator mcp`, stdio).

Successor to [globberator-3js](https://github.com/nsb1014/globberator-3js)
(frozen; same recipe format). See [AGENTS.md](AGENTS.md), open work in
[plans/](plans/) and the finished port plan in
[plans/archive/](plans/archive/).

```
cargo build --release
./target/release/globberator build examples/beagle/recipe.json --out out/beagle
```

Crates: `gb-core` (math, recipe, spine), `gb-clay` (SDF, field, surface nets),
`gb-parts` (part generators), `gb-rig` (layout, skinning, assembly),
`gb-motion` (pose, IK, gaits, clips), `gb-game` (metres, LODs, UVs, bakes,
sockets, collision), `gb-gltf` (GLB I/O), `gb-render` (CPU rasterizer,
sheets, MP4), `gb-tools` (commands), `gb-cli` (`globberator` binary).

The glTF validator check needs Node: `cd tools && npm install`.
