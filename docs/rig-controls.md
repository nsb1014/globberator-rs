# Surface relationships and skin weights

Choose how each limb or part meets the rest of the creature. Put `surface`
beside the item's `uid`. This controls clay meshing and automatic skinning.
Bones keep their existing parents, so the same motion can drive each version.

| `surface` | When to use it | Result |
| --- | --- | --- |
| `joined` (default) | A limb growing from a joint | The usual root blend, limited by `rootReach` on a boned appendage. Intersecting shapes can still fuse farther along it. |
| `continuous` | A feature embedded along its length | Blend with the host throughout using the primitives' regular blend radii and weight falloff. The joint stays at its authored mount. |
| `independent` | A plate, ear or other piece that must move against its neighbour | Mesh a separate clay shell for each instance. Only primitives in that shell contribute automatic weights. |

Tips and parts mounted via `on` or `onLimb` inherit the host's shell. Give a
child `surface` set to `independent` to start another shell. Subtractive shapes
affect only their shell. Existing direct meshes keep their own connectivity.

Independent shells can intersect at their seats. They still share one skeleton
and export as disconnected regions of the skinned mesh. A part without a bone
continues to follow its host. Give it a bone or chain to animate it separately.
Seat each shell against the body, check for visible gaps at full extension and
inspect each LOD. The detached geometry gate still applies. The build report
lists shell names and dense mesh counts in `independentSurfaces`.

## Refine the weights

`describe --skin` lists the available brushes. `skin.paint` runs after automatic
skinning. The strokes can deliberately assign weight to any bone, even across
shells. Smoothing follows triangle edges and therefore stays on each shell.

Use `region.dominant` to limit a stroke to vertices whose largest current weight
belongs to a named bone. The filter combines with spatial limits such as
`within` and `along`. Omit the side suffix to resolve a mirrored pair.
Use `region.bone` to specify the spatial frame for a smoothing stroke.

To prevent a shoulder from pulling skin on the trunk, an `exclude` stroke
can follow any smoothing strokes. Replace the names with those from
`describe RECIPE`.

```json
{
  "op": "exclude",
  "bone": "fore_upper",
  "to": "chest",
  "region": {"dominant": "chest"}
}
```

The stroke removes the specified influence and redistributes it proportionally
among the others. If it was the sole influence, the required `to` bone takes
its place. A soft region edge reduces the amount removed. Later strokes may
reintroduce a removed influence. For direct reassignment to a particular bone
use `transfer`. Check the affected area with `render --bone` and the bent poses
with `rom --joints`.
