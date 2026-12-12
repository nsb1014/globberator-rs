# Inspect clipping in the recipe

Run `globberator inspect RECIPE --out DIR [--clips walk,run] [--top 4]`.
The MCP tool is `inspect`. Omit the clip list to use the recipe's normal
selection. Choose 1–12 rows. This renders dense clay before game export.

Open `inspect.png`. Each row shows the whole posed animal and a close-up
at the same time. A ring marks the projected vertex at the median depth,
even when another surface hides it. The close-up hides unrelated triangles.
Orange marks the first bone's region, blue the region it entered. Red marks
the first region's vertices below the rest floor for ground events.
Colors follow dominant skin weights and can interpolate at triangle edges.

Treat these as leads. The detector estimates penetration from ray exits
on the posed mesh and assigns a bone from the exit triangle. A fold inside
a larger connected surface can send a ray out through a different region.
If the isolated patches look separated, inspect the surrounding skin on
the whole creature before changing the motion. The percentage on each row
is estimated depth as a fraction of the rest height.

Read `inspect.json` for the full names, clip, `peakTime` in seconds, one-based
row and `at` location in recipe units. Compare against neighboring frames
before changing a contact, limb mount or trajectory. A sheet showing only
the rest pose means no sampled event met both thresholds.

The sampler checks 15 poses per second, at least six per clip. A bone pair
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
