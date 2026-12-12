# Measure a reference silhouette

Use a clean PNG of a single subject in a rest pose. Keep the unmarked image
and a separate JSON file of pixel coordinates together in your project.
Exclude floor shadows, captions and other subjects from the mask. Measure
each view separately.

```sh
globberator reference measure --spec work/side.json
```

A specification for a left-facing animal on transparent background could
look like this. Replace the coordinates with measurements of your image.

```json
{
  "image": "side.png",
  "view": "side",
  "mask": {"mode": "alpha", "threshold": 128},
  "landmarks": {
    "shoulder": [180, 140],
    "rump": [540, 140],
    "withers": [180, 80],
    "floor": [180, 350]
  },
  "baseline": ["shoulder", "rump"],
  "ratios": {"withers_height": ["withers", "floor"]}
}
```

The CLI resolves the image relative to the spec. Only `image` and `view`
are required. Landmark coordinates start at the top left of the original
PNG, with X increasing rightward and Y downward. Each ratio is the straight
line distance between its two landmarks divided by the baseline length.
Here the height is 270 pixels over a 360-pixel baseline, giving 0.75. To
compare against recipe proportions, use the same endpoints and baseline as
the model measurement. An oblique view can foreshorten a measured span.

## Orientation and mask

Match the orthographic cameras in [rig inspect](rig-inspect.md).

| View | Image right | Image down |
| --- | --- | --- |
| side | −Z | −Y |
| front | +X | −Y |
| top | +X | +Z |

The animal's nose points left in side view and down in top view. For a
right-facing side reference, set `"flipX": true`. This reverses the profile
columns and preserves the original landmark coordinates and bounds.

Mask thresholds are 0–255, default 128. The `alpha` mode selects opacity at
or above the threshold. Use `dark` for a dark subject on a light background
or `light` for the reverse. These modes compare weighted grayscale against
the threshold (below for dark, at or above for light) and ignore completely
transparent pixels. Omitting `mask` uses alpha if any pixel has opacity below
128 and dark otherwise. A solid foreground or empty mask is an error.
The tool accepts PNGs up to 128 MiB decoded.

## Interpret the result

Check `bounds`, `foregroundPixels` and `warnings` before using a measurement.
Bounds are left, top, right and bottom pixel edges with right and bottom
exclusive. The `ratios` field is a plain name-to-number map.
The `profile` field captures the subject's outer envelope in 32 vertical
strips of equal width across the tight foreground box. Its 64 values are
alternating top and bottom offsets measured down from the box top, divided
by box width. A strip without any foreground contributes `[-1, -1]`.

The same measurement on projected mesh triangles retains aspect ratio and
ignores image padding, translation and uniform scaling. It cannot reveal
holes, internal seams or overlaps within a strip. Use the largest differences
to locate a region for visual review, then check the complementary view
before editing the recipe.

## Validate a recipe

Run `globberator anatomy validate RECIPE --views side,front,top` to see
the current rest profiles. To track a reference over multiple edits,
copy the measured `view` and `profile` into an entry in the recipe's
`anatomy.checks` array. Set `metric` to `"silhouette"`, choose a unique
`name`, record the image and annotation file in `source`, and record
`confidence` as `"measured"` or `"estimated"`. Use `target` 0 and choose
a positive `tolerance` based on pose and image uncertainty. Set `required`
to false for an advisory check.

The score is the mean absolute difference across 64 offsets. A strip
occupied in just one silhouette contributes 1 for each of its two offsets.
For matching occupied strips, 0.02 corresponds to an average boundary
difference of two percent of the subject width. Re-run validation after
edits and keep the measured profile pinned to the original reference.
