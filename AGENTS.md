# Build and animate with Globberator

Turn a brief and a reference into an animated, game-ready neutral-clay asset.
You work alone until the final gate: the person sees only the finished MP4,
contact sheet and GLB, and approves or sends it back.

## Quality comes first

The goal is an asset a game team would use: it matches the reference from the
game's camera, deforms cleanly when it moves, and moves like the animal. Every
tool and rule here serves that. Passing the gates is the floor, not the goal:
gates say the file works, flags and diagnostics say where to look, and the
renders decide. Judge your own work as harshly as a reviewer would. Name what
is wrong in each view and frame ("reads as a chop" or "acceptable" names
nothing), fix the worst first, and state plainly what you leave. When a tool or
rule stands in the way of quality, say so instead of working around it.

`globberator` is the binary from this repository (`cargo build --release`,
then `target/release/globberator`). Every command prints JSON. `globberator mcp`
serves the same commands as MCP tools over stdio; renders also return their
contact sheet as an image. Run `globberator help` for every option.

## The loop

1. **Read the brief and the reference.** Name the reference view (side, front,
   three-quarter) and list what defines the creature: proportions, head and ear
   shape, paws, tail, how it stands. Flag anything you must infer. Measure a few
   spans on the reference as ratios to body length (`withers_height`,
   `head_length`, `foreleg_height`, `tail_length`, `ear_length` and so on; the
   names match `proportions` in a candidate report) and save them as
   `ratios.json`: `{"head_length": 0.42, ...}`. Treat hidden spans as estimates.
2. **Start.** `globberator new --out work/recipe.json --name NAME` (the quadruped
   template builds and animates as is), then
   `globberator run init RUN --recipe work/recipe.json --brief "..." --reference ref.png --ratios ratios.json`.
3. **Change one thing at a time.** Find parts with `search` and `describe --part`;
   find mounts with `surface RECIPE X Y Z`; edit with `apply RECIPE OPS.json --out NEXT.json`
   (`set`/`scale`/`add`/`remove`/`rename`) and `attach RECIPE SHAPE.json --out NEXT.json`.
   Keep instance uids when revising a part so its children keep their host.
   Build in a **neutral rest pose**: legs straight and apart, arms out from
   the flanks, wings and fins spread, tails extended, ears, horns and antennae
   standing clear of the head, each meeting the body only at its root. Motion
   folds parts together; the rest pose shouldn't. Rest-pose fusion is flagged.
4. **Look.** `globberator run candidate RUN NEXT.json --note "what changed and why" --ref-view side --clips walk`.
   Open the contact sheet, the reference comparison, the close-ups (head, paw)
   and the clip strips. Write each finding against a view or frame
   ("side: muzzle too short against the reference"; "walk 0.30 s, rear: web between hind legs").
   Each candidate also reports `restPose` (rest-pose fusion flags) and `rom`
   (range-of-motion flags), with a strip for every flagged joint in
   `romStrips`. Fix the skin before judging motion: a clip can't hide a
   shoulder that collapses when it bends.
5. **Decide.** `run accept RUN --note "..."` if it is better, `run reject RUN --note "..."`
   to roll back to the last accepted candidate. Repeat from step 3.
6. **Independent review** before finishing (see below). Fix what it finds.
7. **Finish.** `globberator run finish RUN` builds the GLB (LOD0/1/2, baked
   textures, clips, sockets, collision), runs the hard gates and diagnostics,
   and writes `final/review.mp4`, `final/contact_sheet.png` and `summary.json`.
   All five gates must pass. Then hand the MP4, contact sheet and GLB to the
   person, with any unresolved findings and flags stated plainly.

Other commands: `render RECIPE --out DIR [--views ...] [--clip NAME --frames N] [--bone NAME] [--wire]`
(or `render --glb FILE --lod N`), `video RECIPE|--glb FILE --out FILE.mp4`,
`build RECIPE --out DIR`, `check RECIPE` (build plus gates, flags and diagnostics),
`rom RECIPE --out DIR [--joints BONE,...] [--top N]` (range-of-motion strips).
Views: side, front, three_quarter, top, rear, head, paw, paw_side, low_side, part:UID, joint:BONE.

## Hard gates: the only pass/fail checks

1. The GLB is valid (Khronos validator, no errors) and imports.
2. The requested clips exist and loop.
3. Planted feet neither slide nor sink.
4. No detached or missing geometry.
5. The same recipe builds byte-identical output.
These describe a working file, not a likeness. Passing them never means the
asset is finished.

## Flags: quality findings to review

`flags` in the report and summary list quality findings, graded `warning`
(large: look first) or `info`. They never fail a check: a number can't say
whether a problem shows in the game, and chasing a number to quiet a flag
helps nothing. Each flag says where to `look` (a clip and time, a rest-pose
seam, or a joint pose). Render it; fix what shows; state what you leave in the handoff.

- **Clipping** (`source: clipping`): a part passing through another part, or a
  non-contact part below the ground, during a clip (`collision` and `ground`
  events in `diagnostics.clipping`, below). Warning from 5% of body height deep.
- **Rest-pose fusion** (`source: restFusion`): an appendage (limb, wing, fin,
  tail, and every part that owns a bone, such as ears, horns, antennae or a
  chained `prims` part, with anything mounted on it; only the head is not one)
  sharing skin with the body or another appendage beyond its root, the first
  third of its first bone. Warning from 10% of body height past the root. The
  clay merged them at rest, so skinning drags one with the other: an arm fused
  down the flank pulls the body when it lifts. Fix the pose or slim the shapes
  that meet, not the motion. Clay and skin already keep an appendage apart
  from the body past its root (see "Clay joins" below), so what this flags
  is shape that truly overlaps.

- **Range of motion** (`source: rom`): every build bends, side-bends and
  twists each joint alone from rest, on the skin as built, before any clip
  is made (`report.rom`, `diagnostics.rom`). A joint with limits
  (`bendLimits`, or a library `family`) bends from its lower to its upper
  limit about the animator's own axis, and side-bends 10° and twists 15°.
  Otherwise a limb joint sweeps 60/30/45° (bend/side/twist), each bone of a
  chain (tail, fin, wing past its root, antenna, chained part) 30/15/20° and
  the trunk 20°. Each pose reports `loss`, the volume the mesh loses
  (negative: gains) as a share of the part the joint moves (`partVolume`,
  the smaller side of the joint), and `folded`, the share of the joint's
  blended surface whose triangles flip against the turn (a torn seam, skin
  folding over itself). Warning from a 35% volume change or 8% folded; info
  from 20% or 5%. A clean wrist changes about 10%, a clean 60° knee folds
  about 4% in its crease. `globberator rom RECIPE --joints BONE`
  renders the joint's strip, framed from the side that sees most of what the
  joint moves. When one side swells as the other collapses, the flag names
  the cause from `pivotOffset` (the distance to the pivot that would keep
  the volume, in radii of the joint's blend zone): near 0.25–1 the pivot is
  off centre; above 1 no pivot can help, because the skin the joint bends is
  lopsided, a limb buried in or lying along the body (re-pose or reshape).
  A twist that pinches to a waist is the candy-wrapper of linear blend
  skinning. Each joint also lists `contacts`: what the moved skin runs into
  away from its own crease, `collision` (a part it did not touch at rest:
  a thigh swung into a hanging hand, an ear into a horn) or `fused` (a part
  it shares skin with at rest). A collision is not skin collapse and is not
  counted in the volume; it says the range reaches a neighbour, and is
  flagged with the pose and the part it enters (a warning only when the
  joint's own limits drive it 5% of body height deep). If the animal moves
  that far, move or reshape the parts; if not, set the joint's limits. Fix
  the shape, the mount or the joint's limits for the anatomy, not the
  threshold.

## Diagnostics: no thresholds

`check` and `run finish` report, under `diagnostics`: body drop, reach and IK
clamping per clip; stretch and pinch on the deformed mesh; interpenetration
(vertices that move inside the surface during a clip, with the bones involved
and a depth estimate); LOD silhouette difference against LOD0; bake and atlas
statistics; and proportion ratios. Each candidate reports its proportions next
to your `ratios.json`.

`diagnostics.clipping` sorts each clip's interpenetration by cause, sampled at
15 fps. Each event gives the bones, time span, peak vertex count, median depth
and its share of height:

- `joint`: folding inside a joint (same bone, or bones a few links apart near
  the joint between them). Expected; look only if a crease shows in a strip.
- `fused`: bones whose regions already touch at rest, such as a limb fused
  to the body wall. A rest-pose problem (see the flags): give the limb clearance
  from the body before you touch the motion.
- `collision`: unrelated parts passing through each other, such as a limb
  through the torso or a fin through the neck. Find the time in the clip
  strip. If it shows, fix the pose (offsets, stride, track amplitude) or the
  part's size and mount.
- `ground`: non-contact geometry below the ground plane in grounded clips.

Events shallower than a voxel are dropped. `collision` and `ground` events
become flags; `joint` and `fused` don't. A deep event with
only a few vertices is often a thin tip wedged into a neighbour; check it in
a render.

Use diagnostics to locate a problem you have seen in a render, or to decide
where to look. Never tune a parameter until a number looks good, and never
call something finished because the numbers are quiet.

## Review: the picture wins

- **Every iteration:** compare the reference-matched view with the reference,
  check the complementary view, the head and paw close-ups and strips of any
  clip you changed.
- **Look for anatomy, not checkboxes.** For a dog or fox: compact paws standing
  on their pads, wrists folding back in swing, ears hanging or standing clear of
  the head, a smooth neck-to-chest taper, a tail that continues the spine.
- **Before finishing:** give an independent vision reviewer (a subagent with no
  access to your notes) only the brief, the reference and the current renders
  and strips. Do not show it check results or criteria. Ask: "What looks wrong
  compared with the reference? Name the view or frame for each point." Fix
  significant findings and rerender.
- **When a number and the picture disagree, the picture wins.** Fix what looks
  wrong, then correct the check if it misled you.

## Clay joins

Each appendage (a limb with its tip, or a part that owns bones, with
everything mounted on it) is its own clay group. It fillets into the body
with its blend radius only at its root, the first third of its first bone,
and past it meets the body with a two-voxel fillet: a leg near the chest
wall stays a leg instead of webbing to it. Skin weights follow the same
rule: past the root, weight crosses between the body and an appendage, or
between two appendages, only over a seam of about a voxel. `rootBlend` on a
limb or part sets the root in lengths of its first bone (`1` blends along
the whole first bone). Widen it for anatomy that really grows out of the
body along its length; never to hide a rest pose that buries a limb.

Each appendage's root pivot is then moved across its bone (never along it)
to the point that keeps the bent skin's volume to first order, unless that
point lies beyond the root (the report's `pivots` lists each shift, or why
it was kept). `"pivot": "mount"` on a limb or part keeps the authored joint.

## Adapting parts and rigs

- **`prims` builds any feature from shapes, no code needed:** ellipsoids, cones
  and lofts in a part frame (x outward, y up, z forward; mirrored for the right
  side), with optional `subtract`, a bone `chain` (bones `uid`, `uid_1`, ...,
  `uid_end`, weighted smoothly along the chain), ground `contacts` and
  secondary `dynamics`. `describe --part prims` gives the format, its frame
  and which way each rotation turns (also `blob`, `profile_head`, `drop_ear`). Unknown keys and malformed
  vectors are errors, never silently ignored. Parts mounted `on` a host part
  mirror by default; a spine-mounted part (eyes, antennae) needs
  `"mirror": true` for a pair.
- **Limb tips:** `paw_digitigrade`, `prims` (your own shapes and contacts), or a
  preset sized from the limb's end radius: `cap`, `hoof`, `foot`, `pad`, `claw`,
  `bird_foot` (`{"part": "hoof", "params": {"size": 1.2}}`).
- **Secondary motion:** tails follow through by default; any limb or chained
  `prims` part with a `dynamics` object gets a spring chain
  (`freq`, `damping`, `inertia`, `drag`, `stiffen`, `maxDeg`, `gravity`).
  `"dynamics": false` on a tail turns it off. Clip reports list each chain's
  peak deflection under `secondary`.
- **Scale measure:** `withers` needs a foreleg; use `height` or `length` for
  other body plans.
- **Thin features:** `diagnostics.thinFeatures` compares shape thickness to
  the active clay voxel size. If a reference-matched GLB close-up shows a
  stair-stepped or broken feature near 2.5 voxels, thicken it if the reference
  allows, or compare a finer export (`--voxel 0.004`). Higher-resolution
  bakes (`--texture 2048` or `4096`) can retain this detail when it is visible.
  Keep the default 1K unless the finer game GLB reads better. The asset
  sidecar records `material.textureSize`.

## Motion

Clips come from the procedural animator (`crates/gb-motion/src/anim/`). It works from the rig, for any
body plan: legs (any limb whose role contains "leg", any count, sprawling or
upright) plan footprints and swing between them; arms counter-swing; legless
bodies slither (`motion.locomotion: "crawl"`); swimmers (`"axial_lateral"`,
`"axial_vertical"`, `"paddling"`) and fliers (`"flight"`, with wing limbs or
prims parts with `"cap": "flap"`) use their own profiles; `"pulse"` gives a
bell pulse. Parts animate by capability (`params.cap`: look, flop, flap, sway,
paddle). Actions (roar, wave, hop, reach, landing, startle, scan, walk_halt,
takeoff, coil ...) are offered only when the anatomy supports them.

- `describe --motion RECIPE`: the clips this rig can play, gait numbers, each
  limb's role, stance, phase offsets and reach, and the dynamics chains.
- `motion.include` picks clips; default is every clip the rig supports.
  Directional and turning variants (`walk_left`, `run_back_right`,
  `walk_turn_left`, `turn_left_90`) can be requested by name. `trot`, `gallop`
  and `sniff` come from the older quadruped engine on fore+hind bodies.
- Limb `stance` (plantigrade, digitigrade, unguligrade, point) sets the foot
  roll; tips set it by default. `bendLimits` per inner joint, or a library
  `family`, limit joints.

## Motion library

`library/animations` holds 348 studies across 15 body plans (decks, eight-frame
pose sheets, manifest), with its selection logic.

- `animations list RECIPE [--type BODY_PLAN]` infers the body plans that fit
  the rig and marks each study `ready` (a clip binds to it and the rig can
  play it), `reference_only` (a pose sheet to author from), or `incompatible`
  (with the reason). Each entry names its clip, binding (`native` from the
  Python decks, `rust` for studies the Rust engines add: backward and sidestep
  walks, trot, canter and gallop, planted turns) and pose-sheet PNG.
- `animations bake RECIPE --entry ID [--entry ID...] --out DIR` bakes the
  selected ready entries' clips (each once), builds and gate-checks the GLB,
  and writes `NAME.animated.animation-report.json`.
- Look at a study's sheet before using it, and at the baked strips after.

## Library parts

`library/parts_geometry` holds the 328 sculpted part families of the part
library (ears, eyes, jaws, horns, hands, feet, hooves, fins, shells ...) as
committed meshes. Name one by id
in a recipe part or limb tip; `search` and `describe --part ID` find them.
They animate by capability (eyes blink, jaws open for `bite` and `peck`,
hinged pieces move by role).

Placement and size are solved, not guessed:

- **Surface parts** are seated on the real clay surface along their mount
  normal, sunk in by their family's root depth. Mount on the spine (`mount`),
  on a part (`on` + `offset`, whose direction is the normal), or on a limb
  (`onLimb` + `at` 0..1 along the chain + `theta`). Size with `params.size`, or
  with `span`: the part's greatest span as a multiple of the host's thickness
  there (`"span": 0.9` = an ear 0.9 of the head's depth).
- **Tips** (`tip: {"part": "foot_hoof"}`) seat on the chain end. By default the
  socket matches the limb end as built. State the anatomy you want with
  `tip.fit: {"length": 0.2, "width": 1.15}` (fractions of the limb's length and
  its end's width) and the scale is solved; the socket may then differ from the
  limb end and the report says by how much. For library feet, opt into
  `tip.contactMode: "tipMesh"` to sample the exposed tip's rest clay, or
  `"anatomical"` to use a card's default heel, sole, and toe. See
  [native tip rigging](docs/native-tip-rig.md) for limits and supported slots.
- `diagnostics.partFits` reports each part: size and where it came from, span
  and root relative to the host, seat shift, tip width/length relative to the
  limb, the family's shape ratios against its design ranges, and notes with
  the fix when a ratio is extreme. `render --views part:UID` frames one part.
- These numbers locate a problem; the close-up and the reference decide. A
  part that is right in every number can still be the wrong part.

**The library is locked.** `library/LOCK.json` hashes every part and animation
file, and `cargo test` fails on any change. Adapt a part in your recipe
(controls, `scale`, `tip.fit`, or a `prims` shape) instead of editing the
library. Change library files only when asked, then regenerate the lock (see
`library/README.md`).

## Shaping limbs and authoring motion

Build the anatomy the animal has, then the motion it uses. Declare the clips
you need up front in `expectations.clips`; anything the rig can't play is
reported under `diagnostics.motionFit.missing`.

- **Limb shapes.** A limb's clay can be authored along its chain with
  `shapes` (the prims shape list, in the limb frame: x outward, y up, z
  forward from the mount), instead of round tubes. Shapes without `bone` are
  weighted along the chain; `"bone": N` binds one rigidly to the Nth bone (the
  last is the terminal: a foot, hand or blade that plants flat). A flipper is
  a short chain buried in the body wall with a broad flat blade on the
  terminal bone, not a leg with a paddle on the end.
- **Gait style** (`motion.style`, or per clip): `stride`, `lift`, `frequency`,
  `bob` (multipliers), `settle` (extra crouch, leg lengths), `duty`
  (`{walk, run}`), and `offsets` per limb uid or key (`{"fore": 0}` puts both
  fore limbs in phase).
- **Authored clips** (`motion.clips.NAME`):
  - `{"base": "walk", "style": {...}, "overlay": {TRACK: [[phase, value], ...]}}`
    restyles a loop; overlay tracks run over each stride (phase 0..1).
  - `{"tracks": {TRACK: [[seconds, value], ...]}, "length": 1.6, "loop": false, "from": "idle"}`
    is a new action (`from` a gait plays it over the running gait).
  - Tracks: `body_pitch`, `body_roll` (degrees), `body_lift` (leg lengths),
    `spine_arch` (a hump, degrees), `spine_bend` (a C curve, degrees),
    `spine_twist` (about the spine's own axis, degrees; the head turns back),
    `tail_lift` (degrees), plus the built-ins `crouch`, `jump`, `head_pitch`,
    `head_yaw`, `head_tilt`, `mouth`, `arms_up`, `flap`, `wave`, `reach`,
    `shake`, `coil`. Built-ins such as `arms_up` and `reach` move every arm;
    an unknown track name is an error.
  - Per-limb channels drive one limb in an authored clip: `KEY.channel` for
    one side (`arm_R`), `UID.channel` for both, mirrored. `KEY.hand` keys are
    `[t, x, y, z]`: the hand from the limb root in limb lengths, in the body's
    frame, x outward to that side, y up, z forward; the limb's IK reaches it.
    `KEY.weight` (0..1, default 1) blends it in and out of the stock pose.
    `KEY.swivel` turns the elbow or knee about the root-to-hand line
    (degrees, positive outward). `KEY.hand_pitch`, `hand_yaw`, `hand_roll`
    turn the end bone (degrees), for holding a tool at the right angle. Plan
    the path, not just the poses: the IK turns the shortest way between keys,
    so add a key where the hand must travel around the body or head.
  - Authored clips are baked, gated and checked like native ones. Planted feet
    that slide in an authored clip usually mean the overlay lifts or tilts the
    body further than the legs reach.
- **`diagnostics.motionFit`** flags stock strides on paddle-tipped legs, long
  bodies on very short legs and two-legged gaits on forelimbs alone, with the
  fix. Take the note seriously: author the clip rather than shipping the stock
  one.

## Examples

Three showcases, one per locomotion family, matching the other repos:

| Recipe | Body plan | Expected clips |
| --- | --- | --- |
| `examples/beagle` | Quadruped on land | idle, walk, trot, run, sniff |
| `examples/moth` | Winged flyer | `wingbeat` (authored on `fly`) |
| `examples/ray` | Finned swimmer | `pelagic_cruise` (authored on `swim`) |

`globberator check examples/NAME/recipe.json --out OUT` builds, gates and
renders one. The showcases are working files, not finished assets: they pass
the gates and carry warning flags (beagle: forelegs buried in the chest, crossing in
the walk and tearing out of the chest in range of motion; moth: wings fused
to each other and buried in the thorax at rest; ray: fins entering the neck,
fin roots folding into a sawtooth in a twist).
Re-run all three after
any change to parts, rigging or motion, and look at the renders: a change that
only works for one body plan is not done.

## Layout

| Path | Contents |
| --- | --- |
| `crates/gb-core` | Maths, recipe access, spine frames and mounts |
| `crates/gb-clay` | SDF primitives, field sampling, surface nets, smoothing |
| `crates/gb-parts` | Part generators |
| `crates/gb-rig` | Layout, bones, skin weights, assembly |
| `crates/gb-motion` | Poses, IK, gaits, idle, sniff, ear springs, baking, skinning |
| `crates/gb-game` | Metres, LODs (meshopt), UVs (xatlas), tangents, bake, sockets, collision |
| `crates/gb-gltf` | GLB writer and reader |
| `crates/gb-render` | CPU renderer, contact sheets, MP4 |
| `crates/gb-tools` | Commands, gates, diagnostics, run workflow |
| `crates/gb-cli` | `globberator` binary and MCP server |
| `library/`, `examples/` | Part library and example recipes (same format as globberator-3js) |
| `plans/` | Open plans; finished ones move to `plans/archive/` |

Recipes use the globberator-3js format unchanged. `ffmpeg` is needed for MP4;
`tools/` holds the Khronos validator (`cd tools && npm install`), used by gate 1.
