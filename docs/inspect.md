# Inspect animated mesh deformation and clipping

Run `globberator inspect RECIPE --out DIR [--clips walk,run] [--top 4]`.
The MCP tool is `inspect`. Omit the clip list to use the recipe's normal
selection. Choose 1–12 rows. This renders dense clay before game export.

For a single stride, try
`globberator inspect examples/beagle/recipe.json --clips gallop --top 4 --out review`.
Open `inspect.png`. Each row shows the whole posed animal and a close-up
at the same time. A ring marks a sample on the affected surface,
even when another surface hides it. The close-up hides unrelated triangles.
Pink marks a patch of compressed or stretched triangles.
Orange marks the first bone's region, blue the region it entered. Red marks
the first region's vertices below the rest floor for ground events.
Colors follow dominant skin weights and can interpolate at triangle edges.

## Deformation

Both `inspect` and `check` scan every baked key for connected patches where
triangles shrink below half their rest area or stretch more than 1.7×
along any direction. The second measure can reveal distortion even when
area stays constant. The scan skips thin rest slivers and patches smaller
than four triangles or 0.005% of the retained rest surface. The patch
metric is the median weighted by rest area. At or below 0.3× area or at
or above 2.5× stretch the flag is a warning. These are review heuristics.
They never reject a clip or determine anatomical correctness.

Look for `source: "deformation"` in the flags or read
`diagnostics.deformation.events` in the build report. The older aggregate
summaries use six poses. Each clip contributes at most one patch per kind,
prioritizing warnings, then distortion and affected area. The zero-based
`frame` and `peakTime` locate it. Compare `at` to `restAt` in recipe units
for inspect and metres for builds. The named bone dominates one sampled
vertex near the patch center. Inspect its neighbors and weight blends too.
The diagnostics cover the dense mesh at keys. Check interpolation and game
LODs separately. A fold under a tucked paw can be intentional.

## Clipping

Treat these as leads. The detector estimates penetration from ray exits
on the posed mesh and assigns a bone from the exit triangle. A fold inside
a larger connected surface can send a ray out through a different region.
If the isolated patches look separated, inspect the surrounding skin on
the whole creature before changing the motion. The percentage on each clipping row
is estimated depth as a fraction of the rest height.

Read `inspect.json` for the full names, clip, `peakTime` in seconds, one-based
row and `at` location in recipe units. Compare against neighboring frames
before changing a contact, limb mount or trajectory. A sheet showing only
the rest pose means no sampled event met both thresholds.

The clipping sampler checks 15 poses per second, at least six per clip. A bone pair
qualifies when a single frame has at least three affected vertices and a
median penetration of at least one clay voxel. `peakTime`, `peakVertices`
and `depth` describe the qualifying frame with greatest median depth. Ties
favor more affected vertices. `from` and `to` bound qualifying frames and
can include gaps. Each clip retains up to 12 of its deepest events.
`eventCount` counts those retained events across clips before the top-row
selection. In the full clipping diagnostics, each collision or ground
summary's `maxDepthOfHeight` uses all qualifying pairs before that cap.

Check rest fusion and joint range separately with `check` and `rom`.
A continuous surface intentionally shares the host's skin. For appendages
with a clay join, the fusion check uses the same root axis and `rootReach`
in recipe and export units. ROM collision warnings at a limited joint
apply only to its bend limits. Side and twist probes are informational.
