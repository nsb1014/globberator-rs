# Creature animation library

Browse the [offline catalog](index.html) by body plan, gameplay category, or action.
Each card opens an eight-frame pose sheet with normalized phase labels, timing,
and motion notes. The [machine manifest](manifest.json)
contains the same entries, so a planner can select a stable ID such as
`hoofed_quadruped.gallop`.

The library has 348 sheets across 15 body plans. The 330 base studies include 22
per body plan, and the 18 targeted studies raise hoofed quadrupeds and fish to
28 each, birds to 26, and flying insects to 24. The [coverage checklist](CHECKLIST.md)
tracks which motion categories still need studies.

The targeted motion decks add one-shot studies with individually labeled poses.
The [ground deck](decks/ground_transitions.json) covers canter leads, gait changes,
hoof placement on starts and stops, and a planted turn. The [air deck](decks/air_transitions.json)
covers foot-assisted and running launches, a landing flare, and banking maneuvers.
The [water deck](decks/water_transitions.json) covers abrupt starts, braking,
coasting, and tight turns.

## Use a finished creature

Build a reviewed creature with both its Blender rig and its exported recipe.
The .blend is named after the recipe's creature name (CREATURE below).

```sh
python3 pf.py review out/asset/recipe.json --out out/asset/review
# Inspect the renders, then record the result.
python3 pf.py review out/asset/recipe.json --out out/asset/review --accept "Reviewed silhouette and articulation"
python3 pf.py build out/asset/recipe.json --review out/asset/review/review.json --out out/asset/export --formats blend
python3 pf.py animations list out/asset/export/CREATURE.blend
python3 pf.py animations bake out/asset/export/CREATURE.blend \
  --review out/asset/review/review.json --entry hoofed_quadruped.walk --out out/asset/motion
```

With the Blender CLI, substitute `blender -b --python-exit-code 1 -P pf.py --`
for `python3 pf.py`. You can also pass a recipe JSON directly to `list` or
`bake`. Both bake inputs require an accepted review for the same recipe. Pass
`--review PATH` or place `review.json` beside the input. For a Blender rig, the
review is matched against the recipe embedded in its armature.

The listing shows inferred body plans, entry IDs, and selection status. Use
`--type TYPE` to inspect an individual deck. Run `animations list --help` for
the supported types. `ready` means the runtime and anatomy support the binding.
`reference_only` marks a pose guide, `unavailable` identifies a pending runtime
implementation, and `incompatible` identifies a rig requirement.

The bake writes a JSON report with the selected IDs, root travel where
available, and sampled contact and deformation checks. Findings marked
`review` or `unavailable` block the GLB and leave the diagnostic report. Inspect
the flagged poses and rerun with `--accept-review` if you accept the findings.
The report records the decision. `not_applicable` means the check does not
apply to that motion, such as a stance-foot check for flight.

## Add a native binding

1. Implement the action in [animator.py](../globberator/animator.py). Return its
   clip name from `available_clips(rig)` for supported rigs and add any new
   implementation-level requirement to `MOTION_CAPABILITIES`. Test it on the
   intended anatomy and preview for contact drift and deformation.
2. Set the entry's `native_clip` in the appropriate file under `decks/` and
   regenerate the catalog with the command below. Test that a compatible rig
   lists it as `ready` and the selected-only GLB carries the clip.
3. Run `python3 tools/render_animation_library.py --check` and
   `blender -b -t 4 --python-exit-code 1 -P pf.py -- test --fast`.
   Add any new capability case to `test_library_motion` in
   [tests/suite.py](../tests/suite.py).

The runtime sets the exported clip timing. The schematic retains its own
duration, stylization, and pose labels.

## Original studies and regeneration

Deck JSON files define the entries, durations, and authored phase overrides.
[animation_studies.py](../globberator/animation_studies.py) defines the standard
phase labels and pose geometry. Every entry is an
original authored study. Its poses are generated from parametric body plans and
general motion principles such as footfall order, stroke phase, and body waves.
The library contains original drawings. Keep third-party media and source references out of the decks. The catalog loader rejects a deck
entry that carries a `source` field. Describe a motion in your own words in its
`notes` and express it through the pose generator instead.

Regenerate the catalog and all PNGs from the checkout root with Pillow installed.

```sh
python3 tools/render_animation_library.py
python3 tools/render_animation_library.py --check
```

The catalog runs locally in a browser. The renderer validates frame bounds and
variation, and the saved PNGs before writing the index and manifest.

The check regenerates into a temporary directory and compares the index, manifest,
and sheet bytes. Use the same Pillow and DejaVu Sans font versions when checking
reproducibility. See the [review record](REVIEW.md).
