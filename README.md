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

Game mesh simplification and UV atlas generation run in Rust without a C++
toolchain. The glTF validator check needs Node: `cd tools && npm install`.

Bakes default to 1K. Use `--texture 2048` or `--texture 4096` for an
asset that benefits from a larger atlas. Use `--voxel 0.004` for visibly
voxel-limited details; judge the textured GLB, not just the dense clay.
Baked maps stay embedded in the GLB (`--textures` also saves the PNGs).

To edit by hand, `build --dense` writes one skinned clay mesh with vertex
colours. After editing and re-exporting it, `game --glb EDITED.glb --out DIR`
makes the LODs, atlas and baked maps from it, keeping its skeleton, clips,
sockets, collision and metadata. On an unedited dense GLB the result is
byte-identical to `build`.

See the [locked part settings audit](docs/catalog-audit.md) for native coverage of all 328 families, known placement limitations, and how to generate the per-family ledger.
