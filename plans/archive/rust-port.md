# Globberator in Rust: plan (archived)

Completed. Kept for the reasoning behind the design; open work is in
[`plans/`](../).

## Goal

Rebuild the whole Globberator pipeline in Rust: recipe → clay → rig → motion
→ game-ready GLB, plus the renderer an agent uses to review its work. We own
every stage, so each one can be optimised and changed without working around
three.js, Node or a headless browser.

The product is still the agent loop: an agent turns a brief and a reference
into an animated game asset, and a person sees only the finished result.

## Status (first build)

Phases 0–6 are done; globberator-3js is frozen.

- **Open decisions:** settled as recommended: a separate `globberator-rs`
  repository, xatlas bound, MCP over stdio.
- **Phase 6:** the fox was built end to end from a reference. The repository
  now keeps three showcases instead, one per locomotion family, matching the
  other repos: `examples/beagle` (land), `examples/moth` (flight) and
  `examples/ray` (swimming).
- **Beyond the plan:** the Python Globberator's animator (any leg count,
  slither, swim, flight, authored clips), its animation library
  (`animations list|bake`) and its part library (opt-in, with auto-fit) are
  ported. See AGENTS.md.
- **Testing:** kept deliberately small; see "Testing" below.
- **JS parity retired:** the `"compat": "globberator-3js"` setting, the
  parity tests and `fixtures/` were removed together once the port was done.
- **Follow-ups:** finer clay with 2K–4K textures, and our own simplifier and
  UV unwrapper, moved to their own plans in `plans/`.

## Decisions already made

| Topic | Decision |
| --- | --- |
| Language | Rust for everything: geometry, rig, motion, export, renderer, command line |
| Viewer | None. The agent reviews with headless renders. The person gets the GLB, an MP4 of each clip and a contact sheet, and opens the GLB in any engine or standard viewer |
| Human role | Out of the loop until one final review gate before hand-off |
| Recipes | Same JSON format as globberator-3js, so existing recipes build unchanged |
| Output | Same deliverables as globberator-3js today: LOD0/1/2, baked base colour, normal and ORM textures, metres, sockets, collision capsules, footfall events, optional root motion, glTF extras plus `.asset.json` sidecar. No mesh compression |
| Checks | A handful of hard gates for technical correctness. Everything else is reported as diagnostics with no thresholds. Likeness is judged by looking at renders (see "Review without gaming checks") |
| Reference | globberator-3js stays frozen as the reference implementation until the Rust version matches it, then it is retired |

## Open decisions

1. **Where the code lives:** a new `globberator-rs` repository (the user
   creates it) or a Cargo workspace inside `globberator-3js`. I recommend a
   new repository: clean history, and the JavaScript stays untouched as the
   reference.
2. **UV unwrapping:** bind xatlas (C++) now and maybe replace it later, or
   write our own from the start. I recommend binding first. Writing our own is
   the single largest job (xatlas is about 10k lines) and changes nothing
   visible.
3. **MCP transport:** stdio only, or stdio plus HTTP. I recommend stdio
   first.

## Architecture

One Cargo workspace, one crate per stage, so each stage can be tested,
benchmarked and replaced on its own.

| Crate | Responsibility | Built on |
| --- | --- | --- |
| `gb-core` | Vector and quaternion maths, recipe types and validation, spine frames and mounts | `glam`, `serde`, `serde_json` |
| `gb-clay` | SDF primitives (round cone, ellipsoid, loft, custom), smooth union and subtraction, voxel field sampling, surface nets, Taubin smoothing | `rayon` for multi-core sampling |
| `gb-parts` | Part generators: `spine_body`, `profile_body`, `chain`, `paw_digitigrade`, `profile_head`, `drop_ear`, `blob`, plus a registry | `gb-clay` |
| `gb-rig` | Layout, bones, skin weights, tone, ground shift, sockets | `gb-parts` |
| `gb-motion` | Pose system, two-bone IK, gaits, idle, sniff, ear springs, automatic body drop, keyframe baking, skinning evaluator for playback checks, footfall events, root motion | `gb-rig` |
| `gb-game` | Scale to metres, LOD simplification, UV unwrap, MikkTSpace tangents, BVH, texture bake (normal, colour, AO), dilation, collision shapes | `meshopt` (Rust bindings), xatlas (FFI), `mikktspace` (pure Rust) |
| `gb-gltf` | GLB writer and reader: meshes, skins, animations, materials, PNG textures, extras | Own code, `png` |
| `gb-render` | CPU rasterizer: skinned meshes, clay shading, shadow, ground grid, labels, wireframe and weight heat-map modes; contact sheets, frame strips; MP4 through an `ffmpeg` pipe | Own code, `rayon` |
| `gb-tools` | Recipe commands: `search`, `describe`, `new`, `apply`, `attach`, `surface`; part library loading; templates | `gb-core`, `gb-rig` |
| `gb-cli` | The `globberator` binary: all commands, iteration workflow, MCP server | everything above |

The library data (`library/parts/*.json`, animation sheets) and example
recipes copy across unchanged.

**What we own and what we bind:**
- **Own from day one:** clay, parts, rig, motion, bake, GLB, renderer,
  commands.
- **Bind at first:** meshoptimizer (simplification) and xatlas (UV unwrap).
  Both can be replaced with our own code later without changing anything
  else.

## Phases

Each phase ends with something usable, checked against the JavaScript
version's output for the same recipes.

### Phase 0: setup (½ day)

- Repository, Cargo workspace, formatting and lint settings, CI running
  `cargo test`.
- A script in globberator-3js that exports **golden fixtures** for the Beagle
  and the quadruped template. The JSON fixtures hold rest mesh stats and
  samples, bone names and positions, skin-weight samples, contacts, every
  clip's keyframes, clip reports, LOD stats and the sidecar.
- Copy the library data and example recipes.

**Exit:** CI green on an empty workspace; fixtures committed.

### Phase 1: clay, rig and static GLB (2 days)

- `gb-core`, `gb-clay`, `gb-parts`, `gb-rig`, and the GLB writer in
  `gb-gltf`.
- `globberator build RECIPE --no-anim --dense` writes a skinned,
  vertex-coloured GLB.

**Parity with the fixtures:**
- Bone names and positions match within 1e-5.
- Surface within half a voxel of the reference (Hausdorff distance on
  samples), with volume within 1%.
- Contacts match within 1e-4, and skin weights match on sampled vertices.

**Exit:** the Beagle builds to the same shape and rig. The GLB passes the
Khronos validator and imports in Blender. A timing baseline is recorded.

### Phase 2: renderer (2 days)

- `gb-render`: perspective camera with the same named views as today (side,
  front, three-quarter, top, head, paw), clay shading, soft shadow, ground
  grid and labels.
- Modes: rest, clip frame, wireframe, skin-weight heat map per bone.
- Outputs: single views, labelled contact sheets, clip frame strips, and MP4
  through `ffmpeg`.
- `globberator render` and `globberator video`, for a recipe or a built GLB
  (any LOD).

**Exit:**
- Renders of the Beagle are clear enough to judge shape and pose: paws,
  ears and joins readable in close-ups.
- A 17 s MP4 of all clips renders faster than real time on a laptop CPU.
- Node and Chromium are no longer needed for review.

### Phase 3: motion (2–3 days)

- `gb-motion`:
  - Pose system, two-bone IK, gait foot cycles, the swing paw profile, and
    automatic body drop.
  - Idle, sniff, ear springs, and baking to keyframes.
  - A skinning evaluator that plays clips back for checks.
  - Footfall events and root motion.
- GLB animations in `gb-gltf`.

**Parity:**
- Clip names, durations, speeds and footfall events match exactly.
- Keyframe rotations are within 1e-3 rad and the pelvis track within 1e-4.
- Clip checks match the reference report: reach, stance error, sole height,
  drift.

**Exit:** all five Beagle clips render as frame strips that look the same as
the JavaScript version, and the GLB plays them back the same way.

### Phase 4: game export (2 days)

- `gb-game`:
  - Scale to metres from the recipe, then LODs (meshoptimizer), an xatlas
    unwrap shared by every LOD, and MikkTSpace tangents.
  - BVH ray casting to bake the normal, colour and AO maps, with dilation.
  - Sockets and collision capsules.
- `gb-gltf`: textures, materials, extras; `.asset.json` sidecar and
  `.report.json`.

**Parity:**
- LOD triangle counts are within the budgets.
- The normal map rebuilds the dense surface normal at LOD0 vertices (the
  existing test).
- Withers measure 0.37 m, and sockets and capsules are within 1 mm.

**Exit:** the game GLB passes the Khronos validator, imports in Blender and
one engine (Godot or Unity), and LOD renders match the dense clay.

### Phase 5: commands, iteration and MCP (1–2 days)

- Port the recipe commands (`new`, `search`, `describe`, `surface`, `attach`,
  `apply`). They must print the same JSON as today, checked against the
  fixtures.
- **Iteration workflow:**
  - `globberator run init|candidate|accept|reject|finish` keeps numbered
    candidates, each with its recipe, renders, report and a short note on
    what changed and why.
  - `accept` promotes a candidate; `reject` rolls back to the last accepted
    one.
- **MCP server** (`globberator mcp`, stdio) exposes the commands as tools,
  with results as JSON and image paths.

**Exit:** an agent can take a brief from `new` to a finished asset through
MCP alone.

### Phase 6: review workflow and retirement (1 day)

- `AGENTS.md` for the Rust version: the loop, the commands, the gate list,
  diagnostics, and the review protocol below.
- Run the loop end to end on one new creature (for example a fox) from a
  reference, with no human input until the final gate.
- Freeze globberator-3js with a pointer to the Rust repository.

**Exit:** the user approves the final MP4 and contact sheet for the new
creature.

### Effort

| Phase | Agent time |
| --- | --- |
| 0 Setup and fixtures | ½ day |
| 1 Clay, rig, static GLB | 2 days |
| 2 Renderer | 2 days |
| 3 Motion | 2–3 days |
| 4 Game export | 2 days |
| 5 Commands, iteration, MCP | 1–2 days |
| 6 Review workflow, first creature | 1 day |
| **Total** | **about 10–12 working days** |

Writing our own UV unwrapper and simplifier instead of binding them would
add roughly a week, and is deferred.

## Review without gaming checks

Earlier in this project, the gait checks passed while the paws tip-toed and
looked like human feet. Checks are tools for finding problems. They don't
decide whether the asset matches its target.

### Hard gates (the only pass/fail checks)

1. The GLB is valid (Khronos validator, no errors) and imports.
2. Requested clips exist and loop.
3. Planted feet neither slide nor sink.
4. No detached or missing geometry.
5. The same recipe builds the same output.

Each is a property of a working file, not of likeness, so meeting it never
trades off against looking right.

### Diagnostics (reported, never thresholds)

- Body drop, reach, joint angles and IK clamping.
- Interpenetration depth at rest and per clip frame.
- Stretch and pinch on the deformed mesh.
- LOD silhouette difference against LOD0, and bake miss rate and seams.
- Proportion ratios measured on the asset next to the same ratios measured on
  the reference.

They help locate a problem already seen in a render. They are never the
reason to call something finished.

### Acceptance: by eye

- **Every iteration:** the agent renders the reference-matched view next to
  the reference, plus the complementary view, close-ups of defining features
  (head, ears, paws, joins) and frame strips of changed clips. Each finding
  names a view or frame.
- **Before hand-off:** an independent vision reviewer gets only the brief,
  the reference and the renders. It sees no check results and no criteria,
  and answers "what looks wrong compared with the reference?" The agent fixes
  what it finds.
- **Anatomy notes** (for a dog: pad-standing compact paws, wrist folding
  back in swing, ears hanging clear, smooth neck-to-chest taper) are things
  to look at, not boxes to tick.
- **When a number and the picture disagree, the picture wins.** Fix what
  looks wrong, then correct or loosen the check. Never tune parameters until
  a number passes.
- **Final gate:** the user sees the MP4 and contact sheet and approves or
  sends it back.

## Testing

Kept small on purpose. `cargo test` runs:

- **The hard gates and a render** on `examples/beagle`.
- **The library lock:** `library/LOCK.json` hashes every finalised part and
  animation file, so an accidental change fails. See `library/README.md`.

The JS parity tests ran against `fixtures/` during the port and were removed
with the compat setting. The Khronos validator runs through Node (`tools/`);
the pipeline itself needs no Node. Per-stage timings are in each build's
`.report.json` (`timings`). `tools/anim_parity.py` compares the animator with
the Python one by hand; it needs the Python repo and is not part of
`cargo test`.

## Risks

| Risk | Mitigation |
| --- | --- |
| Motion drifts during the port and looks different | Keyframe parity against fixtures, and frame strips compared side by side before Phase 3 exits |
| Slower iteration on motion tuning (compile step, stricter compiler) | Keep motion parameters in recipe and clip JSON so tuning needs no recompile; fast incremental builds |
| CPU renders too crude for an agent to judge shape | Phase 2 exit requires close-ups where paws, ears and joins are readable; add ambient occlusion or better shadows if needed |
| xatlas binding friction | Isolated in `gb-game` behind one function; a simpler charting unwrap is a fallback |
| Owning everything invites scope creep | Bound libraries stay until there is a concrete reason to replace them |
| Checks become targets | Five hard gates only; everything else diagnostics; acceptance by eye; reviewer blind to checks |

## After the port

These are candidates once parity is reached, in rough order of value:

1. Generators for more library parts (pointed ears, hooves, wings, digitigrade
   hind feet distinct from forepaws).
2. More body plans and motion families (bipeds, birds, six-legged creatures).
3. Finer clay and 2K–4K bakes, now that speed allows it.
4. Our own simplifier and UV unwrapper, if the bound ones limit us.
5. A GPU or native viewer, if a person ever needs to look during the loop.
