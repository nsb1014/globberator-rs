# From observations to an animated asset

Start with a question the game camera can answer. For a gallop, ask when
the trailing hock comes under the hip and what the forepaws are doing at
that instant. A frame of the feet alone can hide a late shoulder or an
overly rigid back.

## Build the evidence before choosing controls

1. **Find complementary views.** Use the brief and approved project
   references for style. Look for a clear rest view and a complete action
   cycle at a similar speed and camera angle. Check original footage or
   design plates behind summaries. Record the creator, source link or local
   filename, usage terms, view, time range and any cropping, mirroring or
   retiming. Keep source media and notes in the game project.
2. **Separate evidence by purpose.** Use a silhouette for proportions, an
   anatomical reference for hidden pivots and a sequence for timing.
   Identify any proxy species or fictional design choices. Mark visible
   landmarks separately from inferred joint centers. If sources disagree,
   record which one informs each decision and why.
3. **Name the events.** Mark a repeatable start such as one particular
   footfall. Find the next occurrence on the same side. For a cycle from
   time a to b, use phase `(t - a) / (b - a)`. Check support, reversals,
   maximum reach and recovery. Record speed separately. A slowed recording
   preserves event order but may give a misleading real-time cadence.
4. **Map observations to decisions.** Pin [rest proportions](anatomy.md).
   [Pose the rig](rig-pose.md) at the difficult extremes before tuning
   timing. In the study's `research` object, connect each source to a
   question, a control to try and a view that could disprove the change.
   Use [motion controls](motion-controls.md) or adapt a [local preset](presets.md).
   Keep uncertain or hidden points out of numerical fitting.

## Preview the skeleton first

Use [rig fit](rig-fit.md) to map measured rest landmarks onto an editable
seed and preview the same clip before and after the change.
Keep working studies under `.globberator/studies/` in the game project.
Use `study RECIPE --spec STUDY.json --draft --out DIR` once the layout and
clip exist. Draft mode skips meshing and skinning. It honors explicit pivots
and estimates the ground from authored contacts or the lowest layout joint.
It cannot reproduce automatic pivot centering or mesh-derived foot contacts.
Use the draft to question joint placement and bend direction. Repeat without
`--draft` in a separate directory before fitting. The MCP tool `study` takes
`recipe`, `spec`, `out` and optional boolean `draft`.

## Compare the projected motion

Copy the closest study into the project and replace the bone names, clip
and observations for the new rig. Run from the repository root to inspect
the three supplied studies.

```sh
for name in beagle moth ray; do
  dir="examples/$name"
  globberator study "$dir/recipe.json" --spec "$dir/study.json" --out "out/$name/study"
done
```

| Study | Evidence and comparison | Follow-up |
| --- | --- | --- |
| [Beagle](../examples/beagle/study.json) | Three private side drawings give approximate chest and hock locations. The panel order and phase assignments are inferred. | Compare the trunk slope and recovering hind leg. Watch the shoulder and paw contacts from the front. |
| [Moth](../examples/moth/study.json) | The Samara plate gives resting proportions. The flying insect study suggests a thoracic sweep. | Compare left and right tip reversals from the front. Review spoon clearance from above. |
| [Ray](../examples/ray/study.json) | A dorsal image informs disc proportions. An authored stroke supplies the root-to-tip delay. | Follow the five sections on each side through reversal. Check the disc outline from above. |

The last two studies deliberately omit `references`. They show predicted
motion without assigning a score to observations the sources cannot support.

### Specify the comparison

- Select the actual `clip`. Set `view` to `side` for [−Z, Y], `front` for
  [X, Y] or `top` for [X, Z]. Positive screen coordinates point right and
  up. The side view faces left. Mirror a right-facing source horizontally
  before entering coordinates. Keep anatomical left and right consistent.
- Pick an `origin` bone identifiable throughout the action. Each frame
  subtracts its current position. Pick two `scale` bones whose projected
  **rest** separation is large and visible. For each named segment, `from`
  and `to` are bone names. Use adjacent joints to isolate a bend.
- Each optional reference needs `source`, `phase` from 0 to 1 and `points`
  keyed by bone name. Record ambiguity in `note`. Enter coordinates relative
  to the moving origin in units of the projected rest span. For raw image
  pixels also provide that reference's `origin` pair and positive `scale`
  in pixels per rest span. The tool subtracts the origin, divides by scale
  and flips image Y automatically. Keep one calibration for a fixed camera.
  Rescaling every frame to its posed length would erase foreshortening.
- For example, the beagle's middle panel has mirrored hip [467, 633] and
  chest [286, 641]. At 188 pixels per estimated rest span, the chest target
  is [−181/188, −8/188]. The drawing shows toes, but the rig's paw pivots
  sit above them. Excluding the toes avoids fitting two different landmarks.

## Review and revise

Open `motion-study.svg` and check the corresponding phases in
`motion-study.json`. Segment angles start at screen down and turn positive
toward the right. Compare the degree labels across rows, since each row
uses its own vertical range. Left and right wings moving together can have
opposite signed angles in the front view. A projected segment of zero length has no angle. A jump
between +180° and −180° can reflect angle wrapping. Each point's `delta` is
the prediction minus the observation. `meanDistance` averages the distances
over observed points in rest spans, so densely marked frames count more.
The origin is always zero by construction. It can anchor a reference line,
but contributes no distance or observation count. A null score means no
other points were observed.

For example, at the proposed gathered pose (phase 0.79), the beagle
study puts the drawn chest below the hip and the hock behind it. The
showcase raises the chest and carries the hock forward. Recheck the pose
assignment and the visible leg against a timed sequence before increasing
back flexion or pushing a joint farther. Record a timing ambiguity even
when the other two poses agree more closely.

Check camera direction, calibration and phase alignment before editing.
If several joints shift together, inspect their common parent. If the
skeleton follows the reference but the silhouette buckles, inspect weights
and surface blending. Use a bounded [study objective](optimize.md) only
when the landmarks and timing justify it. Preserve the source, calibration
and phases across trials. Save a separate study if evidence changes.

For a small fitting experiment, reserve some phases before running the
optimizer. Fit on the others and compare the reserved phases on the original
and candidate recipes. A lower training error alone can hide a poor transition.

Inspect the exported mesh between observations and across the loop seam.
A moving origin hides world travel, and a single projection hides depth.
Check planted feet against the ground and clearance from another angle.
Record the remaining discrepancy, the chosen tradeoff and the evidence
for accepting or rejecting the candidate in the [project](project-standards.md).

### Reproduce a small recovery experiment

Use a synthetic target to test the measurement and fitting process in
isolation. This exercise checks whether the tools recover an authored
control. It provides no evidence that the control is anatomically correct.

1. Run the assembled beagle study. In its report, find the indices of
   `hind_paw_L` and `hind_pastern_L` in `bones`. Copy their normalized
   `frames[].points` at the keys nearest phases 0.375 and 0.625 into a
   local study. Replace the drawing references, omit their pixel calibration
   and set `source` to the original recipe revision. Reserve 0.50 and 0.75
   in a separate study for testing. Use the exact key phases from the report.
2. In a working copy, change `/motion/clips/gallop/legs/hindleg/lift` from
   0.11 to 0.16. Run the reserved study on that copy to get a baseline.
3. Use [optimize](optimize.md) with only that variable, bounds 0.06 to 0.26,
   three rounds and one `study` objective naming the first local study.
4. Run the reserved study on `candidate.json`. In this experiment the
   fitter recovered 0.11 and the reserved landmark error fell from about
   0.052 rest spans to effectively zero. Inspect the trajectory between
   sampled phases and repeat with real observations before drawing
   conclusions about the animal.
