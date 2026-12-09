# Finer clay and 2K–4K textures

## Status

Implemented conservative surface bricks and sparse surface-net traversal.
Small grids still use the dense path; larger grids only retain bricks that
can cross the surface, with exact halo samples and bounded allocation.
Baking now rasterizes and shades tiles in parallel and fills empty pixels
from a wavefront rather than copying the whole atlas for every pass. AO still
takes 32 rays per dense vertex, not per texel. The 1K default and embedded
PNG export remain; the sidecar now records the selected texture size.

Compared textured LOD0 close-ups: the beagle eye edge is cleaner and moth
antenna and forewing edges are smoother. The beagle paw and broad ray fin
show little benefit, so per-part resolution was not added. Separate maps
per LOD and changing the GLB packaging were unnecessary.

Release build timing in seconds, eight Rayon threads, pinned
`d0c9f86` baseline and this implementation in the same cloud environment.
The timing is for one build including GLB validation, not the entire
`check` command, which rebuilds for determinism.

| Showcase | Recipe voxel / 1K build | Fine .004 / 4K build | Fine clay | Fine bake |
| --- | ---: | ---: | ---: | ---: |
| Beagle | 1.97 | 9.54 | 0.43 | 5.53 |
| Moth | 2.78 | 14.24 | 0.71 | 5.72 |
| Ray | 1.76 | 14.82 | 1.27 | 6.60 |

The fine beagle build took 9.54 s. On the old mesh/atlas path
the sparse and tiled implementation reproduced the dense .004 / 4K GLBs
byte-for-byte on all three; the dense references for moth and ray required
raising the old grid guard in a temporary checkout. Final new-path checks
keep the showcase recipes unchanged.

## Why

Small features (claws, eyelids, antennae, whiskers) are limited by the clay
voxel size, and the game mesh only shows that detail through the baked
normal, colour and AO maps. Finer clay is worth having only together with
bigger bakes, so the two are one plan.

## Where it starts

Clay is an SDF sampled on a dense voxel grid (`gb-clay`), meshed with surface
nets and Taubin-smoothed. LOD0 is simplified to 20,000 triangles
(`gb-game::lod`) and the dense surface is baked onto it by ray casting
(`gb-game::bake`). Recipes set `clay.voxel` (default 0.008), and builds take
`--voxel` and `--texture` (default 1024). The grid refuses more than 6×10⁷
cells. `diagnostics.thinFeatures` flags shapes under about 2.5 voxels.

Measured on `examples/beagle` in the cloud container (milliseconds; whole
build including clips and the GLB):

| Setting | Dense vertices | Clay (field + mesh) | LODs | Bake | Build | GLB |
| --- | --- | --- | --- | --- | --- | --- |
| voxel 0.008, 1K (default) | 78k | 150 | 2,850 | 1,100 | 4,400 | 3.5 MB |
| voxel 0.004, 1K | 295k | 970 | 3,360 | 3,000 | 7,700 | 3.6 MB |
| voxel 0.008, 2K | 78k | 150 | 3,330 | 3,500 | 7,400 | 6.2 MB |
| voxel 0.008, 4K | 78k | 150 | 7,340 | 14,700 | 22,700 | 12.5 MB |

Halving the voxel costs 8× the cells and 4× the vertices. Bake time grows
with texels (about 4× per doubling). At 4K the unwrap itself also slows down.

## Steps

1. **Show the loss first.** Render close-ups (head, feet, wing or fin edges)
   of the three examples at the default and at voxel 0.004 with 4K maps, on
   the game GLB. Name the features that visibly improve. If none do, stop
   here and archive the plan with that finding.
2. **Sample only near the surface.** Use a coarse pass to find cells near the
   surface, then sample finely only there (narrow band or sparse bricks), so
   halving the voxel costs nearer 4× than 8×. Surface nets already need only
   cells that cross the surface.
3. **Per-part voxel size,** if step 1 shows that only small parts need it:
   fine clay for claws and faces, coarse for the body, blended where they
   join. Only worth doing if step 2 is not enough.
4. **Faster bakes.** Profile the bake at 4K: BVH traversal, AO rays (32 per
   texel), dilation. Bake in tiles in parallel, and cut AO rays where the
   result is visually the same.
5. **Texture size as a choice.** Keep 1K as the default. Allow 2K and 4K per
   build (already possible with `--texture`) and record the size in the
   sidecar. Consider a smaller texture per LOD, and whether the GLB should
   embed PNGs or ship them beside it at 4K.
6. **Update the thin-feature diagnostic and AGENTS.md** so agents know when
   to lower `clay.voxel`.

## Done when

- Close-ups at the new settings show the named features clearly better on the
  game GLB, judged by eye against the default.
- A 4K build of `examples/beagle` takes under about 10 s in the cloud
  container, and the default build is no slower than today.
- The three examples still pass the hard gates, and builds are still
  deterministic.
