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
