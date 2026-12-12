# Inspect the rig before editing

Run `globberator rig inspect RECIPE --out DIR [--joints BONE,...] [--top 4]`.
Use the numbered skeleton to find a joint, then use its name in `--joints`
or an edit. For example, inspect both elbows on the existing beagle.

```sh
globberator rig inspect examples/beagle/recipe.json --out out/elbows \
  --joints fore_lower_L,fore_lower_R
```

Inspect writes four PNGs and the same metadata it prints to `rig.json`.
Use a separate directory for each candidate to preserve earlier sheets.

* **skeleton.png** (`contactSheet`) labels bone heads by one-based ID. Lines
  connect each head to its parent. Orange labels mark the selection. For
  overlapping joints follow the leaders or check another view. Very dense
  projections can omit labels when the sheet fills. The index lists every
  bone, including the ground root.
* **clay.png** (`claySheet`) shows the same rest mesh with labels hidden.
  Both sheets use front, side and top orthographic views at one scale.
  In front, +X points right and +Y points up. In side, -Z points right and
  +Y up. In top, +X points right and -Z up.
* **weights.png** (`weightSheet`) shows the selected bones in order,
  one per row. Dark blue is zero weight, green is half and red is full
  weight. The side camera faces the selected side of the animal. Each
  row shows that bone's own influence and excludes descendant weights.
* **articulation.png** (`articulationSheet`) holds a fixed close-up for
  each row, starting with rest, followed by positive and negative bend,
  side and twist probes. The column signs name the sweep directions.
  Each angle in degrees is relative to rest. A limited joint uses its
  bend endpoints. Side and twist use default probes. These are test poses.
  Check the actual clip before changing anatomy.

The default selects up to four swept bones by largest absolute fractional
change in volume. If no bone has enough blended skin to score, it takes
the first non-root bones in skeleton order. Supply 1–12 unique names to
override the ranking, or change `--top` to 1–12. A named bone outside
the sweep still gets a weight map and rest tile. Its pose columns read
`Unscored` and its `selected[].rom` is null.

## Coordinates and IDs

`joints` lists the bone name, parent, mirror, rest coordinates, number of
weighted vertices and maximum weight. `rest` gives the assembled pivot in
ungrounded recipe units. Add `groundShift` to its Y component to recover
`groundedRest`. The synthetic root stays at the grounded origin. +X is
the animal's left, +Y up and +Z forward. The ungrounded frame also applies
to `orthographic.center`. Each square panel covers `orthographic.extent`
recipe units in both dimensions.

For a swept bone, `axes` gives the world-space unit axes in the rest
frame. `range` records the source of the sweep. The selected rows include
the measurements and angles under `rom`. Mirror pairs use matching
`_L` and `_R` suffixes. Treat them as naming relationships since edited
pivots can be asymmetric. IDs follow assembly order and can change when
adding or removing bones. Use names for edits and saved operations.
