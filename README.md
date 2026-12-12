# globberator-rs

Neutral-clay creature builder for game assets, in Rust. A recipe (spine,
limbs, parts) becomes a skinned clay mesh, procedural clips, game LODs with
baked textures, and review renders — all on the CPU, with no viewer. An AI
agent drives it through the CLI or the MCP server (`globberator mcp`, stdio).

See [AGENTS.md](AGENTS.md), open work in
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

See the [locked part settings audit](docs/catalog-audit.md) for native coverage of all 328 families, known placement limitations, and how to generate the per-family ledger.

## Study the movement

[Record sources, landmarks and key poses](docs/research.md) before sculpting.
[Fit measured landmarks to a starting skeleton](docs/rig-fit.md).
Preview a layout without building the skin, then compare the same motion with
the assembled rig. Open each output directory’s `motion-study.svg` to see
joint paths, angles and any reference observations.

```sh
dir=examples/beagle
globberator study "$dir/recipe.json" --spec "$dir/study.json" --draft --out out/layout
globberator study "$dir/recipe.json" --spec "$dir/study.json" --out out/assembled
```

## Reference anatomy

[Measure the reference and pin anatomy constraints](docs/anatomy.md)
before fitting. Run `globberator anatomy validate examples/moth/recipe.json`
to inspect proportions, limb counts, joint placement and silhouette errors.
After rig review, [compare the gallop and fin stroke](docs/motion-controls.md#showcase-motion) against their movement references.

## Rig before animation

Start with `globberator rig inspect RECIPE --out review` to see rest clay,
numbered joints, weight maps and articulation. [Rig workflow](docs/rig-workflow.md)
covers construction and pivot edits, surface diffusion, automatic refinement
and manual stress poses on dense clay and exported GLB levels of detail.
Use `run candidate --rig-only` during sculpt and rig review.

## Project workflow

Keep approved outputs and editable presets in the game project's ignored
`.globberator/` directory. [Project standards](docs/project-standards.md)
explains how to promote a finished run and compare future candidates with
its GLB. Start with `globberator reference list`.

- [Derive and reuse parts, limbs and motion studies](docs/presets.md)
- [Animate bones and propagate a curve along a chain](docs/motion-controls.md)
- [Control surface connectivity and skin weights](docs/rig-controls.md)
- [Inspect compression, stretching and clipping at the measured frame](docs/inspect.md)
- [Optimize selected recipe parameters](docs/optimize.md)
