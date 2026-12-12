# Reviewing the beagle's shoulders

The [beagle](../examples/beagle/recipe.json) uses a side photograph for
its profile. A side view alone leaves room for a serious error. Moving
the shoulder mounts outward gave the elbows more clearance during bends,
but the forelegs looked attached to the sides of the chest. In front view
the shoulders were 24% wider than the ribs. The upper arms should form
part of the chest contour and the lower legs should emerge beneath it.

## Fit the surface first

The mirrored `rootOffset` moves each foreleg inward by 0.05 recipe units.
A narrow upper-arm root lets the rib cage define the shoulder contour.
The chest profile rises slightly between the forelegs, and the root blend
ends before the elbow. Check the three-quarter view for a shallow hollow
between the breastbone and the moving leg. The shoulder should still read
as part of the chest from the side.

The front sole landmarks are about 92 mm apart at 370 mm withers
height, close to the original 93 mm stance. The intermediate wide version
measured 120 mm. The rest-surface regression test compares each shoulder
with the rib cage on that side. Its proportions are specific to this dog.

## Fit the rotation separately

The upper end of the shoulder volume sits above and forward of the point
where the upper leg rotates. Paired `rig.pivots` place that rotation center
inside the chest. A local transfer stroke keeps the top of the shoulder
with the moving shoulder blade as the leg reaches forward. A second stroke
returns part of the inner upper arm's influence to the chest so the leg
doesn't pull the sternum across during stance. Smoothing spreads the
transition toward the elbow. See [rig controls](rig-controls.md) for the coordinates.

To change proportions with `rig edit --mode construct`, remove `rig.pivots`
from a working copy first. Refit the pivots after reshaping. Absolute
coordinates from this example will not follow a different chest.

## Check the whole stride

Each front leg hangs from its own girdle bone. The gallop uses
[shoulder travel and limb folding](motion-controls.md#shoulder-travel-and-limb-folding)
before solving the paw target. The front paw is a direct child of the
forearm. Its pivot sits at the top of the paw, with a short blend of skin
weights there. The hind legs retain their separate pasterns. Reimport the
skin and skeleton together when replacing an older export.

For the 0.5 s trot, watch the near foreleg leave the ground around the
loop seam. The blade slides back during stance and forward during recovery.
The paw folds gently as the elbow bends, then opens before contact near
0.24 s. Compare the opposite leg half a cycle later. A short diagonal
offset lets the forepaw land just ahead of its partner. These are animation
choices for this dog. The gallop drawing does not establish trot timing.

In the 0.4 s gallop, follow the recovering foreleg through the loop boundary
and into the reach at 0.10–0.15 s. Look for a continuous forearm from the
elbow at the chest to the paw. Check that the toes unfold before landing
and that the shoulder stays seated against the chest.

Run `globberator inspect examples/beagle/recipe.json --clips gallop --top 4 --out stride`.
Compare the marked patches with neighboring frames, especially the crease
between the legs during extension. Use a front view as well as the side.
The mesh flags can locate compressed skin without knowing what a dog is.

## Check the result

Run these from the repository root with a release build.

```sh
gb=target/release/globberator
recipe=examples/beagle/recipe.json
out=.globberator/beagle-review
"$gb" rig inspect "$recipe" --joints fore_upper_L,fore_lower_L,hind_upper_L,fore_paw_L --out "$out/inspection"
"$gb" render "$recipe" --out "$out/rest" --views front,three_quarter,side
"$gb" build "$recipe" --no-anim --out "$out/rest-export"
"$gb" check "$recipe" --out "$out/build"
"$gb" render --glb "$out/build/beagle.glb" --out "$out/gallop" --views front,three_quarter,side --clip gallop --frames 12
```

Compare front and three-quarter views before interpreting the joint sweep.
These historical dense mesh measurements predate the moving shoulder blades.

| Beagle revision | Shoulder volume loss | Folded share |
| --- | ---: | ---: |
| Original | 40.6% | 12.9% |
| Wide stance | 34.7% | 6.9% |
| Inset shoulders | 29.6% | 5.4% |

Use the [manual pose example](rig-pose.md) on each exported detail level.
Watch the crease below the neck when the forelegs reach forward. In the
side view, check that the elbow remains distinct from the ribs. Look for
foot sliding during the [gallop](motion-controls.md#showcase-motion).
Check [optimizer](rig-optimize.md) candidates against these views before
adopting them. A lower fold score alone missed the wide stance.
