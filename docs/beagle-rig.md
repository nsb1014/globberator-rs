# Reviewing the beagle's shoulders

In the original [beagle recipe](../examples/beagle/recipe.json), the upper foreleg
disappeared into the rib cage during the backward bend of the joint sweep.
The side photograph constrained the silhouette but left the dog's breadth
open to interpretation. The revised stance is a little wider in front.

The shoulder mount moves outward while staying at nearly the same height.
The narrower upper arm blends into the torso over the first 80% of the
bone (`rootReach`). The lower segments angle slightly inward and extend
farther down, bringing the front soles level with the hind paws. The motion
settings and five clips are unchanged.

A mirrored `transfer` stroke gives the chest a share of the upper arm's
influence near its root. Two regional `smooth` strokes soften the transitions
around the upper arms and thighs. See [rig controls](rig-controls.md) for
the coordinate system. Adjust the mounts before tuning weights on another
animal, since paint alone cannot give an embedded elbow room to swing.

## Check the result

Run these from the repository root with a release build. Keep each candidate
in a separate local output directory.

```sh
gb=target/release/globberator
recipe=examples/beagle/recipe.json
out=.globberator/beagle-review
"$gb" rom "$recipe" --out "$out/rom" --joints fore_upper_L,hind_upper_L
"$gb" render "$recipe" --out "$out/rest" --views side,front,three_quarter
"$gb" render "$recipe" --out "$out/run" --views side,front,three_quarter --clip run --frames 9
"$gb" check "$recipe" --out "$out/build" --texture 256
```

At the recipe's 0.008 voxel spacing, the joint sweep gave the following
maxima across left and right. Volume loss and folded share each use their
own worst pose.

| Joint | Volume loss before | After | Folded share before | After |
| --- | ---: | ---: | ---: | ---: |
| Upper foreleg | 40.6% | 34.7% | 12.9% | 6.9% |
| Lower foreleg | 4.6% | 5.5% | 1.0% | 0.1% |
| Upper hindleg | 13.9% | 15.3% | 9.3% | 9.2% |
| Lower hindleg | 8.9% | 9.6% | 4.4% | 4.1% |

At 0.37 m withers height, the maximum resting sole gap across all four
paws fell from 1.40 mm to 0.11 mm. The distance between the front sole
landmarks increased from 93 mm to 120 mm. Check that width against a
front reference when adapting the stance for a project.

Compare the shoulder strip at `bend-` with the three-quarter run view as
the foreleg folds under the chest. More of the upper arm remains visible.
The shoulder still bulges during recovery, and the extreme sweep can still
push it into the trunk. The small increase in hindleg volume loss buys
little improvement in folding. Watch the inner thighs during side bends,
where the hind legs can still cross. Check foot contact separately in
motion, since even soles in the rest pose do not guarantee planted feet.

## Try a fixed-shape adjustment

Keep the shared recipe editable at the construction stage. For a local
variant, run the following after the setup above.

```sh
"$gb" rig inspect "$recipe" --joints fore_upper_L,fore_lower_L,hind_upper_L,fore_paw_L --out "$out/inspection"
"$gb" rig optimize "$recipe" --joints fore_upper_L --preserve-shape --rounds 1 --out "$out/shoulders"
"$gb" build "$recipe" --no-anim --out "$out/rest-export"
```

One round moved the paired shoulder pivots and reduced worst shoulder
volume loss to 29.4% and folded share to 6.0% on the dense mesh. The
backward bend still creased at the chest. Compare the six-pose strips
before choosing a version. Build `"$out/shoulders/candidate.json"` in a
different directory to test that variant. Its absolute pivots are specific
to this sculpt.

Use the [manual pose example](rig-pose.md) with each exported GLB. The
7-degree side rotation deliberately spreads the forelegs. Inspect the
front view with and without that rotation to distinguish the pose from
the resting stance. Repeat on LODs 0, 1 and 2, then run the animated check
on the chosen recipe.
