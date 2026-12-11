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

```sh
globberator animations list RECIPE.json [--type BODY_PLAN]
globberator animations bake RECIPE.json --entry hoofed_quadruped.walk [--entry ID...] --out out/motion
```

The listing shows inferred body plans, entry IDs, and selection status. Use
`--type BODY_PLAN` to inspect an individual deck. `ready` means the animator
and anatomy support the binding.
`reference_only` marks a pose guide, `unavailable` identifies a pending runtime
implementation, and `incompatible` identifies a rig requirement.

The bake writes a JSON report with the selected IDs, root travel where
available, and sampled contact and deformation checks. Findings marked
`review` or `unavailable` block the GLB and leave the diagnostic report. Inspect
the flagged poses and rerun with `--accept-review` if you accept the findings.
The report records the decision. `not_applicable` means the check does not
apply to that motion, such as a stance-foot check for flight.

## Add a native binding

1. Implement the action in the animator (`crates/gb-motion/src/anim/`) and
   return its clip name from `available_clips` for supported rigs. Test it on
   the intended anatomy and render strips to check contact drift and
   deformation.
2. Set the entry's `native_clip` in the appropriate file under `decks/`, then
   regenerate the library lock (see the [library README](../README.md)).
   Check that a compatible rig lists the entry as `ready` and that
   `animations bake` carries the clip in the GLB.

The runtime sets the exported clip timing. The schematic retains its own
duration, stylization, and pose labels.

## Original studies

Deck JSON files define the entries, durations, and authored phase overrides.
Every entry is an original authored study. Its poses are generated from
parametric body plans and general motion principles such as footfall order,
stroke phase, and body waves. The library contains original drawings. Keep
third-party media and source references out of the decks, and describe a motion
in your own words in its `notes`.

The sheets, catalog and manifest are committed data; this repository has no
renderer that regenerates them. See the [review record](REVIEW.md).
