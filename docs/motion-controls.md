# Direct bone controls

Use `globberator describe RECIPE.json` to find the exact bone names. A bone on
a limb, an attached part or the spine can receive the same local offset on a
ground, flight or swimming clip. The scene root is reserved for root motion.

For a named clip in `motion.clips`, supply `base` and `overlay` to layer
offsets on a supported procedural clip. This fragment applies a traveling
bend to the beagle's spine.

```json
{
  "base": "walk",
  "overlay": {
    "bone:spine1.rotation": {
      "keys": [[0,0,0,0], [0.25,0,5,0], [0.5,0,0,0], [0.75,0,-5,0], [1,0,0,0]],
      "chain": ["spine2", "chest"],
      "delay": 0.08
    },
    "bone:head.translation": [[0,0,0,0], [0.5,0,0.01,0], [1,0,0,0]]
  }
}
```

- Direct bone keys use `[t,x,y,z]` in strictly increasing time order. In
  `overlay`, time and delay are fractions of the recorded clip (0 to 1).
  For a new action, omit `base` and put the keys in `tracks` in seconds.
  Its default duration includes the last child's delay. Explicit `length`
  can trim or extend the recording. Actions are limited to eight million
  bone samples across all frames.
- Rotation adds right-handed local Euler angles in degrees, applying Z,
  then X, then Y. Translation adds a vector in the parent's frame in recipe
  units. The baker eases each component between keys. For fast turns use
  enough frames to keep consecutive rotations below 180 degrees.
- A plain array addresses one bone. The object form optionally repeats the
  curve down a list of direct children in the exported hierarchy. Each step
  adds the given nonnegative delay, default zero. Loops wrap the delay and
  close on the first pose. Write matching endpoints for a smooth seam.
  One-shot clips hold the nearest key outside the specified times.
- Direct offsets compose in recipe order, with `tracks` first and
  `overlay` second. They follow procedural posing and IK, and precede spring
  dynamics. A bone moves its descendants. Offsets can change segment lengths,
  break foot planting or exceed joint limits. Footfall events still describe
  the underlying gait. Review the rendered strip and run `check` on the
  exported motion before accepting changes.

## IK controls

Use `KEY.hand` for a target in limb lengths, or `UID.hand` for a mirrored
pair, on ground-pose arms, fins and generic appendages. A weight needs a
matching hand target. Ground legs accept swivel only. Swivel requires an
intermediate joint. Wings, tails, free-motion poses (flight and swimming)
and regrip use their own posing logic. Use direct bone controls for those
poses. Unsupported limb channels return an error naming the affected track.

## Standing, gaze and tail

Use `motion.style` for recipe-wide settings, or `style` inside a named
general-animator clip. For example, put this in `motion`:

```json
{
  "include": ["idle", "walk", "bound"],
  "style": {"tailWag": 0},
  "clips": {
    "idle": {"base": "idle", "style": {"headSweep": 0, "standSettle": 0}},
    "walk": {"base": "walk", "style": {"settle": 0.06}},
    "bound": {"base": "gallop", "period": 0.5}
  }
}
```

- `headSweep`: scales the automatic ground-pose look-around. The default
  is 1; 0 shuts it off. A recipe-authored `head_yaw` track takes over the
  gaze without having to counter the automatic sweep.
- `tailWag`: scales automatic sideways wag and vertical oscillation in
  ground poses. The default is 1; 0 shuts both off. Authored `tail_lift`,
  direct bone tracks, passive springs and swimming propulsion are separate.
- `settle`: extra walking/running drop in leg lengths. It does not change
  the stationary pose. `standSettle` independently overrides standing
  drop in leg lengths; omit it for automatic reach clearance at the rest
  footprint, or set it to 0 to request no standing drop. Authored crouch
  and lift tracks still apply. Review foot contact if overriding the drop.

## Name a quadruped clip

On rigs with forelegs and hindlegs, `motion.clips.NAME.base` can use
`trot`, `gallop` or `sniff` while the exported animation is named
`NAME`. For example, the clip above exports as `bound`, with gallop's
footfalls and a 0.5-second period. Overrides go directly on the clip and
replace whole top-level values, just like edits to the built-in gait.
For example, use `tail: {"wag": 0}` for the quadruped solver. These bases
do not use the general animator's `style`, `overlay` or `tracks`.
Existing clips named `trot`, `gallop` and `sniff` still work.

## Showcase motion

Review the actual named clip in each exported GLB. The beagle also exports
the general-purpose `run`. Select `gallop` for the dedicated canine gait.

```sh
gb=./target/release/globberator
"$gb" check examples/beagle/recipe.json --out out/dog
"$gb" render --glb out/dog/beagle.glb --clip gallop --frames 12 --views side,front --out out/stride
"$gb" check examples/ray/recipe.json --out out/ray
"$gb" render --glb out/ray/vesper_ray.glb --clip pelagic_cruise --frames 12 --views front,three_quarter,top --out out/stroke
```

### Canine gallop

The [original observations](https://github.com/nsb1014/globberator/blob/HEAD/examples/land/revision-references.md)
use a [slow-motion greyhound](https://commons.wikimedia.org/wiki/File:Slow_motion_of_running_greyhound.webm)
at 4.6–8.0 display seconds and [Muybridge's mastiff](https://commons.wikimedia.org/wiki/File:Dog_Dread_galloping_(rbm-QP301M8-1887-707).jpg).
Use these proxies for the order of poses. The beagle's 0.4 s period and
excursions are authored choices. Look for hind drive, suspended extension,
staggered forepaw loading and a second suspension with paws gathered.
Check chest continuity at full reach and paw orientation before landing.

For the built-in name, set `motion.clips.gallop` to a gait specification without a base or tracks.
The engine merges top-level fields over the quadruped defaults. Older recipes
without a named gallop retain the settings under `motion.clips.run`.
The offsets advance each leg by a fraction of a cycle. Duty is the fraction
spent planted. Under `legs.foreleg` or `legs.hindleg`, `foldEnd` ends paw
curl, and `reachStart` starts lower-leg extension (defaults to `foldEnd`).
Both use fractions of swing. `reachPastern` is the peak angle in degrees
subtracted from the pastern during reach, returning to zero at touchdown.
Check slide and sink using the reported forward speed for in-place motion.

### Shoulder travel and limb folding

The quadruped solver accepts upper and lower links ending directly in a
paw, or a separate pastern between the lower link and paw. The beagle uses
both layouts. Pastern controls only affect limbs with that extra link.
For an offset paw pivot in `rig.pivots`, the solver compensates for paw
rotation so the tip attachment follows the swing path. Use `curl` for the
fold during recovery and `reach` for the opposite rotation before landing.

A gait can use a limb's existing `girdle` bone to carry its root. In
`legs.foreleg` or `legs.hindleg`, set `girdleCycle` to at least three
evenly spaced `[rise, advance, pitch]` samples starting at that leg's
touchdown. Omit the duplicate end key. The periodic cubic interpolator
moves the shoulder along its parent's Y and Z axes in recipe units and
rotates the blade about X in degrees. The pivot translation compensates for
rotation, so editing pitch preserves the shoulder path. This is applied
before the paw solve. The resulting translation and rotation are baked
into the GLB. The general animator's `girdleFollow` is a separate control.

For quadruped gaits, `headNod.bias` sets the steady pitch in degrees
under the cyclic nod. Positive values lower the muzzle. The neck shares
half the rotation and the head takes the rest. It defaults to zero.
The beagle trot uses this to lower the gaze without pitching the chest
or changing the paw targets.

Optional gait `bendLimits` are minimum and maximum flexion of the first
inner joint in degrees from straight. They use the rest hinge plane to
stabilize the bend direction. Reaching a limit can move a paw off its target.
Review stance errors and the exported contact report. `pasternEnd` sets the
fraction of swing at which the lower segment finishes folding, default 0.85.

For legs with a separate pastern, the default trot follows the paw through
stance and swing. It adds `pasternBias + pasternFollow * pitch` to the swing
angle before solving for the knee or elbow. Pitch measures the line from the
moving hip or shoulder to the paw target in the YZ plane, in degrees from
down toward the rear. Both controls default to zero when omitted. Tune bias
for the resting segment and follow for the amount of rotation over a stride.
The default trot travels 0.36 recipe units during stance at 2 units per second.
Use the speed reported by the clip to move the character in game.

An authored `pasternCycle` replaces both the follow and swing
controls with at least three evenly spaced angles in degrees, starting at
touchdown. Positive angles rotate the resting segment about the lateral
axis toward the rear for a vertical segment. The paw target stays fixed
during this rotation. The beagle uses this to keep the hock behind the
knee as the paw moves forward under the body.

These parameters are authored per gait. No species limits are imposed.

### Paired fin stroke

The ray ports the [original swimming study](https://github.com/nsb1014/globberator/blob/HEAD/examples/swim/swim.py).
Both fins lift together. Each successive section trails its parent. In front
view the tips should finish the previous stroke as the roots reverse. In top
view the disc should narrow as the fins rise without sweeping back like oars.

Use the [ray recipe](../examples/ray/recipe.json) as a template. A `swim`
base on a paddling rig can opt into `finWave`. Its `limb` names a paired fin.
Supply one angle per segment from root to tip, excluding the terminal bone.
`bend` sets lift, `harmonic` shapes the stroke at twice the frequency and
`feather` twists the local section. `lag` and `harmonicLag` delay each successive
joint. Angles and phase lags are degrees. Body `pitch` uses degrees and
`heave` uses recipe units. Optionally supply a `tail` UID with `tailPitch`
and `tailYaw` per segment. The showcase uses 124 intervals at 30 fps.
Keep at least 24 samples per stroke. Plain swim clips retain the paddle motion.
