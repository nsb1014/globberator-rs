# Our own simplifier and UV unwrapper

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
