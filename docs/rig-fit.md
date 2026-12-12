# Build a starting rig from measured landmarks

Choose the hierarchy first. Start with `globberator new` or a local recipe
with the right joints and parent relationships. Check the joint names in
a [draft study](research.md). If a joint is missing or an extra hinge
causes a bend, edit the chain before fitting. Moving points cannot fix
the hierarchy.

## Map a rest reference

Use a level, nearly orthographic image. [Measure the PNG](reference-measure.md)
and save its JSON output. For example, use named landmarks `hip`, `rib`,
`shoulder` and `elbow`, setting the measurement baseline to
`["hip","rib"]`. For hidden centers, record the anatomical source or
inference. Keep all working files in the project's local study folder.

```sh
globberator new --template quadruped --out seed.json
globberator reference measure --spec side-points.json > side.json
globberator rig fit seed.json --spec fit.json --out first
```

Use this mapping in `fit.json`. Measurement and optional motion study
paths resolve beside the mapping file. The MCP tool is `rig` with
`action` set to `fit`, plus `recipe`, `spec` and `out`.

```json
{
  "mode": "construct",
  "mirror": true,
  "views": [{
    "measurement": "side.json",
    "baseline": ["pelvis", "chest"],
    "targets": {"fore_upper_L": "shoulder", "fore_lower_L": "elbow"},
    "note": "Shoulder center estimated inside the rib contour"
  }]
}
```

The first measurement baseline point aligns with the first named bone.
The distance between the two points sets the pixel scale using the seed's
projected rest span. Both anchors refer to the original seed. Choose stable
landmarks and avoid using the span being fitted as the scale. The fitter
keeps the camera axes fixed. It honors `flipX` for mirrored photographs.
Perspective and tilted cameras require separate correction.

Each target maps a **bone head** to a named point. A paw pivot belongs
at its attachment, for instance. A toe tip would place it too low.
A side view measures Y and Z. A front view measures X and Y. A top view
measures X and Z, with positive Z down the PNG as in `reference measure`.
For a top-view motion study, positive Z points up on the plot, so vertically
reflect top-view image rows and their origin before using them as study
observations.

Add a second entry to `views` for depth. Each view needs its own visible
calibration span. A front view could use the two shoulder centers.
Repeated coordinates contribute equally to that axis. Unobserved axes
inherit the layout. With `mirror`, each observation also contributes to
the opposite paired bone with reflected X. Inspect disagreements before
accepting the average.

## Review before adding detail

- `construct` edits spine stations, limb mounts and segment vectors in
  parent order. Descendants follow a moved joint unless separately
  measured. Use it on a seed without absolute pivot overrides, with
  `mirror` enabled for shared paired limbs. Traced body profiles need
  direct profile edits. Midline spine stations stay on the midline.
- `pivot` sets explicit joint centers on an existing sculpt. It leaves
  the construction geometry alone. Use it for asymmetric adjustments
  or for an existing recipe with absolute pivots. Recheck the assembled
  rig because the draft cannot estimate centers from skin weights.

Open `first/fit.json` and compare the errors in pixels per view.
`target` uses ungrounded recipe coordinates. A null axis was unseen in
that view. Large errors can indicate conflicting observations. A zero
error in one view leaves depth, placement inside the mesh and deformation
unresolved. The editable result is `first/candidate.json`. Use a fresh
directory for each trial.

To play the same motion before and after fitting, add a top-level
`"study": "trot.json"` to the mapping. For the quadruped seed,
`trot.json` can start with the following study.

```json
{
  "clip": "trot",
  "view": "side",
  "origin": "pelvis",
  "scale": ["pelvis", "chest"],
  "segments": [
    {"name": "upper arm", "from": "fore_upper_L", "to": "fore_lower_L"},
    {"name": "forearm", "from": "fore_lower_L", "to": "fore_pastern_L"}
  ]
}
```

Compare `before/motion-study.svg` and `after/motion-study.svg` under
the fit directory. Add [observations at known phases](research.md) to
refine a draft with a bounded [study search](optimize.md). Reserve
other phases for review. Before accepting, run the assembled study,
check the original anatomy targets and inspect the mesh from another view.

```sh
globberator study first/candidate.json --spec trot.json --out assembled
globberator anatomy validate first/candidate.json
globberator render first/candidate.json --clip trot --views side,front --frames 12 --out review
```
