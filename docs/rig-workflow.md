# Build and review a rig before motion

Use [rig fit](rig-fit.md) to build a starting skeleton from landmark measurements.
[Anatomy checks](anatomy.md) constrain assembled searches.

Start with a rest shape you can pose. Use the reference to place spine
stations, limb mounts and joint centers. Generate volumes around the chains,
then fit the tips and details. Keep an appendage clear of its neighbors
except where it actually joins them. Use an independent shell for surfaces
that slide past one another. [Surface controls](rig-controls.md) explain
which operations can cross a seam.

## Inspect

```sh
globberator rig inspect work/recipe.json --out work/initial
```

[Inspect](rig-inspect.md) produces four sheets without recording any animation.
Check the silhouette in clay, map the numbered joints to the joint table,
verify which surfaces each bone owns, then look at the isolated bends.
Use the same joint names in the following commands. The commands shown use
a paired forelimb. The MCP tool is `rig` with an `action` of `inspect`,
`fit`, `edit`, `pose` or `optimize`.

## Decide what should move

Use `construct` while adjusting proportions. The following edit moves both
elbows out by 0.01 recipe units. The lower limbs, tips and attachments are
regenerated from their new chain positions. Supply a fresh output file.

```sh
globberator rig edit work/recipe.json --mode construct --bone fore_lower_L --delta 0.01,0,0 --mirror --out work/sculpt.json
```

- Deltas are XYZ in the ungrounded recipe frame. Positive X points left.
  On paired limbs the two sides share a definition, so supply `--mirror`.
  The named side gets the requested displacement and the other reflects X.
- Moving the first joint sets a limb's `rootOffset` relative to the mount.
  Moving a downstream joint changes the preceding segment, keeping later
  segment vectors fixed. For authored limb shapes, centers, cone endpoints
  and ring centers follow their closest points on the old chain. Inspect
  rotated shapes and tight bends manually. Radii and rotations stay fixed.
- Move a named `rig.spine` joint in Y or Z to reposition its station on a
  `spine_body`. A traced profile has its own contour controls.
- Construction edits precede absolute pivot overrides. Start from a copy
  without `rig.pivots` when you want to change proportions again.

Use `pivot` when the sculpt looks right and a rotation center needs to move.
This writes absolute rest coordinates to `rig.pivots`. A pivot edit can
target one side or both and leaves child rest positions in place. The tool
reassembles the asset and requires identical dense vertices and triangles.

```sh
globberator rig edit work/sculpt.json --mode pivot --bone fore_upper_L --delta 0,0.01,0 --mirror --out work/rigged.json
```

Review weights after changing pivots. For unwanted pulls between nearby
surfaces, try `skin.diffusion` before painting. It seeds weights from additive
primitives and spreads them on triangle edges. It cannot separate surfaces
that already fused during meshing. [Optimize](rig-optimize.md) can search
regional diffusion and pivot offsets while holding the sculpt fixed.

## Exercise and verify

```sh
globberator rig optimize work/rigged.json --preserve-shape --joints fore_upper_L --out work/trial
globberator rig pose work/trial/candidate.json --spec poses.json --out work/poses
globberator build work/trial/candidate.json --no-anim --out work/export
```

[Manual poses](rig-pose.md) exercise single joints and combined bends.
Check extension, compression, side clearance and twists. Repeat the poses
with the exported GLB and LOD index in the spec to check the actual game
mesh. The dense sculpt and simplified mesh can deform differently.

For a tracked iteration use `run candidate RUN RECIPE --rig-only --note TEXT`
(MCP `rig_only`). This skips clip generation and still runs rest and joint
checks. Existing clip expectations remain intact for the full delivery
check. After the rig review, exercise the intended motions and verify the
normal animated export. See the [beagle walkthrough](beagle-rig.md) for
measured tradeoffs and a reproducible local experiment.
