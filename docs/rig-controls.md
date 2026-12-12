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

## Diffuse skin weights over the surface

Enable `skin.diffusion` when neighbouring pieces tug on one another across
air gaps. Omit it to keep proximity skinning. With full diffusion each clay
vertex starts from the nearest additive primitive's bone or interpolated
chain weights. Every pass mixes the current weights with those of the
vertex's direct neighbours along triangle edges and pulls the result back
toward the original primitive weights. Each pass keeps the four largest
influences and normalizes them. Separate shells and disconnected islands
have no edges between them. Direct meshes retain their authored weights.
Paint runs last.

| Control | Default | Effect |
| --- | --- | --- |
| `iterations` | 8 | 1–256 passes. More passes spread influence over more edges. |
| `anchor` | 0.15 | Fraction of the original primitive weights retained in each pass. At 1 the seed stays fixed, at 0 it diffuses freely. |
| `strength` | 1 | Blend the resulting weights into the original proximity skin. At 0 the original weights are unchanged. Intermediate values retain some proximity influence across gaps. |
| `regions` | empty | Per-bone overrides for `strength` and `anchor`. The largest initial primitive influence selects a vertex's region before diffusion. Use exact bone names, including side suffixes. |

To apply diffusion locally, set the global strength to zero and raise it on
the affected regions. Both `anchor` and `strength` range from 0 to 1.

```json
{
  "skin": {
    "diffusion": {
      "iterations": 12,
      "strength": 0,
      "regions": [
        {"bone": "fore_upper_L", "strength": 1, "anchor": 0.2},
        {"bone": "fore_upper_R", "strength": 1, "anchor": 0.2}
      ]
    }
  }
}
```

Inspect a bent pose for a crease at the boundary of a strong override. If
the surfaces have fused at rest, change their shape or `surface` setting
first. Diffusion follows existing connectivity.

## Override a joint pivot

`rig.pivots` maps exact bone names to absolute `[x, y, z]` positions in
recipe units before the ground shift and export scaling. The ground origin
`root` is fixed. Each entry overrides automatic centering and the item's
`pivot` setting. The mesh, skin weights and all other heads stay in place.
Moving a joint changes the adjacent segment lengths and potentially its IK
reach. Recheck the resulting motion.

```json
{"rig":{"pivots":{"fore_upper_L":[0.12,0.67,0.31]}}}
```

The `pivots` array in the build report identifies overrides by `source`
equal to `rig.pivots`. Its `from` and `to` coordinates include the ground
shift. Subtract `groundShift` from the reported Y coordinate before reusing
a pivot in a recipe.
