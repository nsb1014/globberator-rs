# Native library tip rigging

A tip has its own bone below the chain terminal. The catalog's hinged tip
families, `hand_pincer` and `pincer_crescent`, now use that tip's rest frame
(including rotation and reflection) for the exported jaw rotation. A working
grip hinge enables `grasp`; `regrip` is available to a pair of grasping arms.
`regrip` is not included in default exports. A rigid hand does not get either
action merely for being a hand.

### Foot support

On a **library foot tip mounted on a leg**, choose how to get rest heel, sole,
and toe points:

- Omit `tip.contactMode` to retain the existing chain-terminal sampling
  (including the native `paw_digitigrade` and authored primitive paths).
  Catalog tips own separate skin weights, so this legacy mode can sample the
  end of the leg rather than its foot, or find no heel/toe points at all.
- `"contactMode": "tipMesh"` measures the exposed rest clay vertices with
  majority skin weight in the tip's subtree, not the leg terminal. It uses
  the low 15% of that mesh's vertical span for front/rear support extrema;
  these are mesh support samples, not labeled anatomical landmarks. If fewer
  than three vertices qualify, the build fails with a useful diagnostic
  rather than reporting guessed points. Expose the tip, refine the voxel,
  or remove this mode if terminal sampling is what you need.
- `"contactMode": "anatomical"` uses the heel, sole, and toe from a catalog
  motion card. It applies the same rot, size/seat, socket frame, mirror and
  fit as the clay. It preserves published landmarks instead of overwriting
  them with mesh samples. These are default-family landmarks: controls that
  change shape or topology may move the actual underside relative to them.
  Use `tipMesh` when the built surface, not the default anatomy, is the
  intended support. This option needs all three markers on the card.

Example: `"tip": {"part":"foot_hoof", "contactMode":"tipMesh"}`.

Both explicit modes export heel/toe markers and the exact selected sole
socket in the terminal frame; the animator uses the selected heel/sole/toe.
Neither mode is a proof that the entire deformed mesh clears the ground.
Review the posed foot, especially after major changes to fit or rotation.
Explicit modes reject hand sockets, non-leg roles, and non-catalog tips.
The procedural `paw_digitigrade` override retains its existing controls and
geometry; it does not instantiate its catalog card or use these modes.

### Native constructors still not implemented

The locked library has 15 limb families and four core families whose sculpts
are evaluable but which are **not** accepted as `limbs[].generator` or
`body.part`. `limbs[].family` may inform an authored chain's limits, stance,
or socket choice; it does not build that family's geometry.

| Slot | Families | Missing native contract |
| --- | --- | --- |
| Jointed feet and arms | `arm_grasping`, `leg_arthropod`, `leg_bird`, `leg_digitigrade`, `leg_jumping`, `leg_plantigrade`, `leg_sprawling` | Mount the card's chain and matching sculpture together. Export control/variant-synchronized rest joints, skin binding and socket orientation/default tips. Segment-count and sprawl controls cannot be modeled as offsets on an unrelated fixed chain. |
| Articulated blades | `avian_swim_flipper`, `bat_flight_wing`, `wing_feathered` | Bind blade/membrane/feathers to multiple moving supports, not one shaft bone. Test swim strokes, folds and full wingbeats. |
| Long and segmented appendages | `arm_hydrostatic`, `seahorse_grasping_tail`, `tail_flexible`, `tail_segmented` | Keep the centerline and skin synchronized during curl/arch/count changes; preserve segment-following sockets and distinct continuous vs. rigid cuticular motion. |
| Integrated claw arm | `pincer_limb` | Weight the arm's pieces to the chain and the moving jaw to its hinge, after mirrored/asymmetric sizing. It is not a `pincer_crescent` tip on a tube. |
| Radial/pulsing cores | `bell_radial`, `sea_star_rayed_core`, `urchin_test` | Define how radial cores attach to the authored skeleton and other parts. Bell/rayed bodies need rim/ray support; a rigid urchin needs a radial socket and orientation contract, not a fake spine body. |
| Continuous swimmer core | `ray_continuous_pectoral_disc` | Bind the continuous disc across the centerline and moving pectoral supports without splitting it into ornaments. |

Start with one jointed leg as a real native constructor, then measure
placement, socket/skin anchoring, and deformed export at several control
settings before reusing that constructor. Limb cards provide default
segments and radii; geometry variants do not emit synchronized chain
positions/bindings. Test topology-changing cases before widening the
constructor to all families. The audited slot rejection is intentional
until this data is available.
