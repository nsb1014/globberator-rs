# Build and animate with Globberator

Turn a brief and a reference into an animated, game-ready neutral-clay asset.
You work alone until the final gate: the person sees only the finished MP4,
contact sheet and GLB, and approves or sends it back.

**Instructions live where they apply.** Each command's output, describe card,
report note, flag `cause` and `look` says what it means and what to do at that
step. Read them as you go. This file holds only what is global.

## Quality comes first

The goal is an asset a game team would use: it matches the reference from the
game's camera, deforms cleanly when it moves, and moves like the animal.
Passing the gates is the floor, not the goal: gates say the file works, flags
and diagnostics say where to look, and the renders decide. When a number and
the picture disagree, the picture wins: fix what looks wrong, then correct the
check if it misled you. Judge your own work as harshly as a reviewer would.
Name what is wrong in each view and frame ("reads as a chop" or "acceptable"
names nothing), fix the worst first, and state plainly what you leave. When a
tool or rule stands in the way of quality, say so instead of working around it.

`globberator` is the binary from this repository (`cargo build --release`,
then `target/release/globberator`). Every command prints JSON; `globberator
help` lists every command and option. `globberator mcp` serves the same
commands as MCP tools over stdio. `describe --generators`, `describe --part
ID`, `describe --skin` and `describe --motion RECIPE` give the formats.

## Research first

Before sculpting or keying, [study the subject](docs/research.md). Record
sources, views, visible landmarks, action phases and uncertain inferences in
the project. Connect each observation to a rig or motion decision. Choose
the joint hierarchy before fitting. Use [rig fit](docs/rig-fit.md) with
measured rest landmarks to construct a seed. Inspect per-view errors and
unobserved depth. Preview
`globberator study RECIPE --spec FILE --draft --out DIR` before detailing.
When timed observations support it, use a draft study search and reserve
other phases for comparison. Repeat without draft mode in a separate
directory to review assembled pivots and check pinned anatomy.
Isolate one cause per trial and keep observations fixed across revisions.
Compare the same poses on the exported mesh and check a second view.

## Project standards

Run `reference list` and `preset list` in the game project. Set
`GLOBBERATOR_PROJECT` if the CLI or MCP server runs elsewhere. Use the
[project standard](docs/project-standards.md) as the local quality reference.
Compare the pinned standard sheet and motion strips at candidate and final
review. If no standard is pinned, review against the brief and reference;
promote a passing finished run only after explicit human approval.
Keep project outputs and reusable solutions local in `.globberator/`. Keep
the three existing showcases as the only examples in this repository.

Use [editable presets](docs/presets.md) for reusable solutions,
[bone tracks](docs/motion-controls.md) for local offsets and delayed chains,
and [surface and skin controls](docs/rig-controls.md) for articulation.
[Inspect](docs/inspect.md) clipping, compression and stretching at the reported frames before
editing. [Optimize](docs/optimize.md) a bounded set of recipe values when
the target can be measured. Review the result as a new candidate.

## The loop

1. **Read the brief and the reference.** Name the reference view and list what
   defines the creature: proportions, head shape, ears, feet, tail, how it
   stands. Flag anything you must infer. Measure a few spans as ratios to body
   length (the names match `proportions` in a candidate report) and save them
   as `ratios.json`. Follow [anatomy validation](docs/anatomy.md) to pin
   sourced checks in the recipe before starting the run. Preserve those
   targets between candidates. Inspect the anatomy report alongside the
   five export gates and review the original reference again after fitting.
2. **Start.** `new --out work/recipe.json --name NAME`, then
   `run init RUN --recipe work/recipe.json --brief "..." --reference ref.png --ratios ratios.json`.
3. **Change one thing at a time** (`search`, `describe`, `surface`, `apply`,
   `attach`). Build in a neutral rest pose: limbs straight and apart, wings and
   fins spread, tails extended, ears and horns clear of the head, each
   appendage meeting the body only at its root, unless the animal's anatomy
   encloses it. Motion folds parts together; the rest pose shouldn't.
4. **Rig before motion.** Follow the [rig workflow](docs/rig-workflow.md).
   Inspect clay, numbered skeleton, weights and articulation. Use
   `run candidate RUN NEXT.json --rig-only --note TEXT` to evaluate the
   sculpt and poses independently of the clip library. Verify combined
   poses on the exported GLB before judging movement.
5. **Look.** `run candidate RUN NEXT.json --note "what changed and why"`, and
   follow its `look`. Fix the skin before judging motion.
6. **Decide.** `run accept` if it is better, `run reject` to roll back. Repeat
   from step 3.
7. **Independent review** before finishing: give a vision subagent with no
   access to your notes only the brief, the reference and the current renders
   and strips, never check results or criteria. Ask: "What looks wrong
   compared with the reference? Name the view or frame for each point." Fix
   significant findings and rerender.
8. **Finish.** `run finish RUN` builds the GLB, runs the gates and
   diagnostics, and writes the MP4, contact sheet and summary. Hand them over
   as its `humanGate` says.

## Hard gates: the only pass/fail checks

1. The GLB is valid (Khronos validator, no errors) and imports.
2. The requested clips exist and loop.
3. Planted feet neither slide nor sink.
4. No detached or missing geometry.
5. The same recipe builds byte-identical output.

They describe a working file, not a likeness. Never game them.

**Flags** (`warning` or `info`: clipping, compression, stretching, rest-pose fusion, range of motion)
are quality findings, never failures: each says where to look and its likely
cause. Render it, fix what shows, and state what you leave. **Diagnostics**
have no thresholds: use them to locate what a render shows, never tune a
number until it looks good, and never call something finished because the
numbers are quiet.

## The library is locked

`library/LOCK.json` hashes every part and animation file, and `cargo test`
fails on any change. Adapt a part in your recipe instead. Change library files
only when asked, then regenerate the lock (`library/README.md`).

## Examples

Three showcases, one per locomotion family:

| Recipe | Body plan | Expected clips |
| --- | --- | --- |
| `examples/beagle` | Quadruped on land | idle, walk, trot, run, gallop, sniff |
| `examples/moth` | Winged flyer | `wingbeat` (authored on `fly`) |
| `examples/ray` | Finned swimmer | `pelagic_cruise` (authored on `swim`) |

`check examples/NAME/recipe.json --out OUT` builds, gates and renders one.
They are working files, not finished assets: they pass the gates and carry
warning flags. Re-run all three after any change to parts, rigging or motion
and look at the renders: a change that only works for one body plan is not
done.

## Layout

| Path | Contents |
| --- | --- |
| `crates/gb-core` | Maths, recipe access, spine frames and mounts |
| `crates/gb-clay` | SDF primitives, field sampling, surface nets, smoothing |
| `crates/gb-parts` | Part generators |
| `crates/gb-rig` | Layout, bones, skin weights and paint, assembly |
| `crates/gb-motion` | Poses, IK, gaits, the animator, springs, baking, skinning |
| `crates/gb-game` | Metres, LODs (meshopt), UVs (xatlas), tangents, bake, sockets, collision |
| `crates/gb-gltf` | GLB writer and reader |
| `crates/gb-render` | CPU renderer, contact sheets, MP4 |
| `crates/gb-tools` | Commands, gates, flags, diagnostics, range of motion, run workflow |
| `crates/gb-cli` | `globberator` binary and MCP server |
| `library/` | Part library (`parts_geometry`) and motion studies (`animations`) |
| `examples/` | The three showcases |
| `plans/` | Open plans; finished ones move to `plans/archive/` |

`ffmpeg` is needed for MP4; `tools/` holds the Khronos validator
(`cd tools && npm install`), used by gate 1.
