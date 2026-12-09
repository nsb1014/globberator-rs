# Our own simplifier and UV unwrapper

## Status

Implemented in Rust and removed the meshoptimizer and xatlas bindings.
The endpoint quadric simplifier keeps original skin weights, protects
open boundaries and the last face of an island, and collapses compatible
UV seam wedges together. The atlas grows connected charts, checks
conformal flattening for foldover and overlap, and does deterministic
padded packing on one page. No symmetry sharing or per-part texture
budgets were needed. MikkTSpace is unchanged.

Pinned baseline: `d0c9f86`. Same showcase recipes, release build, eight
Rayon threads. Here coverage is the fraction of the actual baked
texture covered by chart rasterization. Unwrap time excludes simplification
and baking. A missed normal ray can transfer from a nearby, similarly
facing point on an actual dense triangle within the original cage. The
report distinguishes first-pass ray misses, recovered pixels, and
unmapped pixels.

| Showcase (1K) | Charts | Coverage | Unmapped texels | Unwrap seconds |
| --- | ---: | ---: | ---: | ---: |
| Beagle | 179 → 249 | 52.02% → 52.70% | 0 → 0 | 5.77 → 0.28 |
| Moth | 802 → 484 | 12.17% → 54.40% | 0 → 0 | 2.28 → 0.62 |
| Ray | 155 → 230 | 46.21% → 57.04% | 0 → 0 | 10.22 → 0.20 |

Beagle 4K at its default clay voxel: 6.21 s → 0.23 s to unwrap and
21.67 s → 4.21 s for one build. Atlas coverage was
53.79% → 52.69% in this 4K case.
Compared the three matched views for each lower LOD and examined textured
close-ups; the 18 default silhouette comparisons all improved. The new lower
LODs hit 8,000 and 3,000 triangles on the showcases; the previous moth LOD2
stopped at 4,192. Budgets remain targets rather than
permission to destroy topology. Atlas coverage can vary with resolution; the
beagle 4K comparison above uses the same clay voxel on both builds.

## Why

LOD simplification and the UV unwrap are the only stages we don't own.
`meshopt` (meshoptimizer, C++) simplifies and `xatlas-rs-v2` (xatlas, C++)
unwraps, both behind `gb-game::lod`. They work, and so far they haven't
limited the output, so this plan is about control rather than a known defect:

- Both need a C++ toolchain to build, and their behaviour can shift with
  upstream versions.
- The unwrap dominates game export: about 2.9 s of a 4.4 s beagle build at
  1K, and 7.3 s at 4K (see `finer-clay-and-textures.md`).
- With our own code we can use what we know about the creature: bone
  regions, symmetry, where seams hide (undersides, inside limbs) and which
  features deserve texels (face, feet).

Related: `mikktspace` 0.3 pulls in `nalgebra` 0.26, which Cargo warns will be
rejected by a future Rust. Replacing or updating it is a small separate fix,
not part of this plan.

## Where it starts

`gb-game::lod::build_lods`: the dense clay is simplified to LOD0 (20,000
triangles) with meshoptimizer's attribute-aware simplifier, xatlas
charts and packs LOD0 into one atlas, then LOD1 and LOD2 (8,000 and 3,000) are
simplified from LOD0, keeping UV seams. LOD0 vertices are dense vertices, so
skin weights carry over exactly. Normals are welded across seams.
The beagle gets 178 charts at 52% atlas coverage.

## Steps

1. **Pin the behaviour to beat.** Record for the three examples: triangle
   counts, silhouette difference per LOD (already in diagnostics), chart
   count, atlas coverage, bake miss rate, unwrap time, and close-up renders
   of seams on the textured GLB.
2. **Simplifier first** (smaller and self-contained): quadric error edge
   collapse with attribute and boundary terms, locks for UV seams, and an
   option to protect skinning boundaries. Swap it in behind the same
   function and compare against step 1.
3. **Unwrapper:** segment charts (region growing on normals, seeded by bone
   regions), flatten each chart (LSCM or ABF, with distortion checks), and
   pack (rectangle or skyline packing with padding). Optionally mirror
   symmetric charts to share texels, recorded in the sidecar.
4. **Remove the bindings** once both replacements match or beat step 1, so
   the build no longer needs a C++ compiler.

## Done when

- LOD silhouettes, bake miss rate and atlas coverage are no worse than step 1
  on the three examples, and seams on the textured GLB look no worse in
  close-ups.
- The unwrap takes clearly less time than xatlas at 1K and 4K.
- `cargo tree` shows neither `meshopt` nor `xatlas-rs-v2`, and the three
  examples still pass the hard gates and build deterministically.
