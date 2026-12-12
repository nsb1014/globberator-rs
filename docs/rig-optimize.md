# Optimize a rig while preserving the rest mesh

[Anatomy checks](anatomy.md) constrain both optimizers. Start with a
passing recipe and inspect rejected trials before changing the design.

Use this when the silhouette already matches the project standard but skin
folds, stretches, or loses volume around a joint. Work in a new output
directory. The command needs no animation clips.

```sh
globberator rig optimize work/recipe.json --preserve-shape --out work/rig-1 --joints fore_upper_L --rounds 1
```

Select swept bone names from `rom`. The optimizer includes matching `_L` and
`_R` joints together and mirrors the displacement across X. Omit `--joints`
to start with the joint with the highest measured cost and its mirror.

The search tries regional skin diffusion strengths 0.5 and 1, keeping existing
diffusion settings elsewhere. It then tests pivot shifts along each positive
and negative axis in recipe coordinates. The first step is 12% of the smaller
of the blend radius and the distance to the parent joint. Each subsequent
round halves the step. Use 1–4 rounds. The search edits only
`skin.diffusion` and `rig.pivots` and verifies identical rest positions and
triangle indices on reassembly.

## Read the results

The report records the worst value of each measurement across positive and
negative bend, side bend and twist poses.

| Field | Measurement |
| --- | --- |
| `volume` | Absolute volume change divided by the volume of the smaller side of the joint |
| `fold` | Area fraction of blended triangles whose normals reverse relative to the expected rotation |
| `stretch` | Area-weighted root mean square of relative edge-length changes across the blend |

The blend includes hard seams where adjacent vertices have opposing weights.
The search minimizes the sum of `volume + 3 × fold + stretch` across the
selected joints, including their mirrors. It also checks their swept parents,
siblings and children. Each checked joint can worsen by at most 0.01 in
volume, stretch or total cost and 0.005 in fold. These are local search
tolerances. They do not change the delivery gates.

The final candidate must improve the combined cost on the original poses and
again with the rebuilt skeleton's own axes and limits. If either check fails
or a guarded joint disappears, `changed` is false and the original wins.
Trial acceptance records intermediate choices during search.

- `candidate.json` holds the editable recipe.
- `rig-optimization.json` records the trial history, measurements before and
  after the rebuild, and the paths to the renders.
- `comparison.png` previews the first joint. Each entry in `strips` shows all
  six poses at the same camera and original rotations, before above and after
  below.

Check the strips against your project standard. Then review the affected
clips, contacts and exported LODs and run the delivery checks. Preserving
the rest mesh does not guarantee good motion, valid contacts or a better
silhouette under load.
