# Optimize a recipe against project measurements

[Anatomy checks](anatomy.md) constrain assembled searches. Start with a
passing recipe and inspect rejected trials before changing the design.

Use this when you can name both a visible problem and a few continuous controls
that could fix it. Measure ratios on an approved local project reference using
the same landmarks as `diagnostics.proportions`. Keep any controls that define
the design fixed by omitting them from `variables`.

```sh
globberator optimize work/recipe.json --spec work/search.json --out work/pass-1
```

For a recipe with a first spine station of half-height 0.14, an articulated
joint named `fore_upper_L` and a walk clip, a search file could contain

```json
{
  "variables": [
    {"path": "/spine/0/h", "min": 0.10, "max": 0.19}
  ],
  "objectives": [
    {"metric": "ratio", "name": "body_depth", "target": 0.33, "weight": 2},
    {"metric": "volume_loss", "name": "fore_upper_L"},
    {"metric": "collision", "name": "walk", "max_error": 0.05, "weight": 0}
  ],
  "rounds": 3
}
```

Use JSON pointers into existing numeric fields. Array indices start at zero.
Choose plausible bounds that include the current value. Avoid integer switches,
counts and key times. Sampling controls such as voxel size, smoothing and fps
are fixed. By default each probe reassembles the creature at recipe resolution and
runs the requested measurements. ROM and clip measurements can be expensive.

| Metric | Name | Measured value |
| --- | --- | --- |
| `ratio` | Proportion name | Span divided by body length. Supply a positive reference `target`. |
| `volume_loss` | Swept bone | Largest absolute ROM volume change as a fraction of the smaller side of the joint |
| `surface_fold` | Swept bone | Largest folded fraction of the blended surface across ROM poses |
| `collision` | Clip | Deepest qualifying median collision depth divided by body height |
| `ground` | Grounded clip | Deepest qualifying median ground penetration divided by body height |
| `rest_fusion` | Omit | Longest reported rest seam reach divided by body height |
| `anatomy` | Omit | Cost of the recipe's embedded anatomy checks |
| `study` | Relative study JSON path | Mean normalized distance between posed landmarks and observations at the reference phases |

Set `"draft": true` at the top level of a search specification to fit
a [starting skeleton](rig-fit.md) before sampling any clay. Use only
`study` objectives in this mode. Drafts preserve the anatomy targets
and defer evaluating them until assembly. They estimate ground and skip
automatic pivot centering, skinning and contact checks. The report is
marked as a draft. Repeat without draft mode and inspect the assembled
result before accepting a candidate.

Each objective contributes `weight × abs(measurement − target)`. Weight
defaults to one. All metrics except ratios target zero. A `max_error` is
a hard upper bound on absolute error in these units. Set weight to zero for
a constraint alone. An absent joint, clip or ratio makes a trial invalid.

For motion fitting, add an objective such as
`{"metric":"study","name":"references/walk.json","weight":2}`.
With `--spec work/search.json` this reads `work/references/walk.json` once
before the search. Keep observations in the game project. A study influences
the weighted error only and cannot have `max_error`. Only observed points
contribute to the distance. Choose a few relevant controls such as stride
or lift and check intermediate frames for motion the reference leaves open.

The search visits 1–16 variables in order, trying both bounds in the first
round, then steps of 1/2, 1/4 and so on of each range. It runs 1–12 rounds
(default 3), at most `1 + 2 × variables × rounds` evaluations. It prefers
lower total constraint violation, then lower weighted error. Ties retain the
earlier candidate. A local search can miss improvements that require multiple
controls to move together. If no feasible candidate is found, the command
fails without emitting a recipe.

A successful search writes `candidate.json` and `optimization.json` into
the chosen directory. Existing results are protected. The report records
the spec, original and winning measurements in objective order, parameter
changes, and each trial including evaluation errors. A feasible starting
recipe may win unchanged.

Review the resulting candidate against your project references. A change
that reduces clipping can also reduce motion or hide a feature. Inspect the
affected joints and clips, then run the full delivery checks before accepting.
