# Test a rig before animating it

Use `globberator describe RECIPE.json` to find exact bone names. Put the
controls you want to exercise in a local JSON file. For the beagle, try
the shoulder and elbow alone, then together.

```json
{
  "individual": true,
  "views": ["side", "three_quarter"],
  "poses": [
    {
      "name": "Tuck",
      "mirror": true,
      "rotations": {
        "fore_upper_L": [-32, 0, 7],
        "fore_lower_L": [55, 0, 0]
      }
    }
  ]
}
```

```sh
globberator rig pose examples/beagle/recipe.json --spec poses.json --out out/manual
```

Open `out/manual/pose.png`. Each column keeps one camera fixed across the
rest row and every test pose. Look for volume loss, sharp creases or a
neighbor moving with the joint. The combined row reveals interactions that
the individual tests can miss. The command applies rotations directly from
rest, without running clips, IK, joint limits or spring motion. It leaves the
recipe and animation library unchanged.

- Each pose needs a unique name and a nonempty map of bone names to local
  [X, Y, Z] angles in degrees. Rotations apply Z, then X, then Y, matching
  [direct bone motion controls](motion-controls.md). Each pose starts fresh.
- `mirror` defaults to false. When enabled on a pose it also applies
  [X, −Y, −Z] to the matching opposite `_L` or `_R` bone. Give one side of
  each pair. Names without a side suffix affect only that bone.
- `individual` defaults to false. Enable it to add rows isolating each
  control in a multi-control pose. A mirrored pair stays together.
- The default views are `side` and `three_quarter`. Also available are
  `front`, `rear` and `top`. Keep a sheet to 64 tiles including rest.

## Check an exported LOD

Add `"glb": "out/beagle/beagle.glb", "lod": 1` to the top-level spec
to pose a previously exported Globberator mesh directly. The path is
relative to the working directory or absolute. LOD indices start at 0,
the default. The GLB provides the geometry, weights and skeleton. Its
asset name must match the supplied recipe. Choose the intended revision
explicitly since two exports can have the same name. The file stays unchanged.

## Interpret the measurements

`pose.json` records the expanded rotations and one-based sheet row of
each test, along with measurements against the same mesh at rest.

| Field | Interpretation |
| --- | --- |
| `maxStretch`, `maxPinch` | Largest and smallest edge length ratios relative to rest, with 1 neutral. The matching `AtRest` fields locate the affected edge midpoints on the original mesh. Edges shorter than one quarter of the median are excluded. |
| `newlyBuriedVertices` | Vertices whose normal ray now exits through another surface. A crease can also trigger this signal. |
| `maxDisplacement` | Largest vertex movement in recipe units for dense clay or meters for a GLB. Zero can reveal a bone that moves no skin. |
| `volumeChange` | Fractional change in the whole mesh's signed volume. A negative value indicates loss. Null for open or degenerate meshes, including LODs with split UV seams. |

Vertex counts depend on topology. Compare ratios and renders across LODs,
and use the same mesh when comparing counts.
