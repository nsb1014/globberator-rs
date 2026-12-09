# Representative fit follow-up

The [catalog audit](catalog-audit.md) is the historical neutral baseline. At
`c74b81c` the same sweep reproduced 178 mixed, 89 inside-only, and two
outside-only surface placements. It also reproduced the neutral
`burrowing_forefoot` tip exception. A one-sign sample is a prompt to inspect the
mount, not a failed family: a solid host where a throat, shell aperture or
ventral groove belongs cannot tell us the fit is bad.

## Confirmed and tested

One default changed. The **native tactile leg** (`antenniform_feeling_leg`)
is authored to grow sideways along +X, with its short root straddling the
local origin. Its old dorsal mount did not overlap the body and did not
create the specified bilateral pair. Its inherited inset also measured the
reach rather than the short proximal root: just changing the angle left the
pivot far inside/across the carrier. The card now puts the pivot at the
lateral surface (`theta: 0, inset: 0`); the existing assembly mirrors the root
and the geometry to the other side. Rest-fit overlap and exposure were
observed on two straight lateral thorax proxies, with half-widths 0.11 and
0.21 and half-heights 0.09 and 0.15, respectively. The regression also checks
the two default roots have opposite X on the intended side walls. The
geometry and explicit recipe mounts are not reformatted; since inset is a
family default, any old recipe that wants the inherited 0.5 depth can pin it
explicitly.

Three other findings warrant **instance settings**, not global library edits:

| Family | Matched carrier comparison | Tested adjustment and limit |
| --- | --- | --- |
| `crest_dorsal` | Narrow and wide tapered backs with level dorsal rails (half-width at mid 0.11 and 0.21). At the legacy depth the wide fixture buries the entire rail; exposure on the thin carrier is on the wrong side. | Top-level `"inset": 0.04` puts the row at the dorsal surface with its continuous rail crossing the carrier. Start with the host's actual back profile: this does not conform a rigid rail to a curved back. |
| `suckers` | Two tapered gripping arms, proximal radius 0.045 and 0.077, straight along the strip's long axis. The card's 1.2 x approximately 0.29 root-radius formula sinks the patch past both arms (out the other side). | Explicit underside `theta: -90`, `at: 0.28` to keep the patch within the arm's length, and top-level `inset: 0.2` (thin) or `0.05` (thick) restore overlap and expose some of the strip. **Full strip conformity remains open**: the thick carrier still masks much of the strip, and neither setting certifies every cup is attached or visible. Use a tapered/curved host whose gripping surface follows the sculpt, or shorter strips placed individually, then inspect multiple cuts along the length. Do not copy these values as defaults. |
| `burrowing_forefoot` | Angled digging forearms with end radius 0.017 (card reference) and 0.034. Both show some tip at the standard socket scale, so the completely buried neutral proxy was a fixture-dependent result, not an always-buried default. | `"tip": {"part":"burrowing_forefoot","fit":{"length":0.35}}` exposes more of the spade outline on both while retaining overlap. Fit length is a fraction of limb length; scale to the intended proportions and inspect the wrist before using the override. |

The rest-fit test samples the placed fields, including subtractive features,
not just the library vertices. Counts below are the numbers of feature
interior samples overlapping the intended carrier and outside it,
respectively, out of a 21³ lattice over each placement's feature bounds.
Bounds can change between placements: counts are diagnostic evidence, not a
score or a global gate. The test requires both kinds of material where the
fixture calls for them. Sections keep framing fixed within each A/B row
(top nine planes are the original placement, bottom nine are the adjusted
one; gray = carrier only, orange = overlap, blue = exposed). The
same placement is also inspectable in the CLI renderer (which frames each
asset independently). Rest fit alone says
nothing about per-cup connectivity, clearance in motion, or reference likeness.

| Case, carrier order as above | Before: overlap / exposed | After: overlap / exposed |
| --- | ---: | ---: |
| Tactile leg, narrow | 0 / 67 | 15 / 52 |
| Tactile leg, wide | 0 / 67 | 15 / 52 |
| Dorsal crest, narrow | 91 / 908 | 384 / 615 |
| Dorsal crest, wide | 999 / 0 | 384 / 615 |
| Suction cups, thin | 0 / 271 | 102 / 80 |
| Suction cups, thick | 0 / 271 | 176 / 6 |
| Digging forefoot, small wrist | 1338 / 18 | 618 / 1057 |
| Digging forefoot, large wrist | 1502 / 129 | 1389 / 286 |

## Second-pass screen of all 91 flags

Each flagged family was laid out twice more with its current card site,
orientation and default size, in a slimmer and a fuller version of a
dimensioned carrier. Early and late spine sites used tapered caudal and head
profiles respectively, underside sites used a flatter ventral profile, the
remaining body sites used an elliptic trunk, the body-plan site used a
flattened sole proxy, and limb sites used a radially tapered two-segment chain.
The two profiles use 0.65× and 1.35× the baseline half-widths/half-heights
(or limb radii) of each carrier. The test outputs the actual dimensions and
inside/outside occupancy for every row. These 182 comparisons use the
placed fields and make no per-family adjustment (other than exercising the
corrected tactile-leg card).

| Showed both overlap and exposure | Families |
| --- | ---: |
| Both profiles | 9 |
| One profile | 26 |
| Neither profile | 56 |

This brackets sensitivity; it does not certify the 35 mixed placements.
Some parts need a particular cavity, secondary carrier, or pose the proxies
do not model. A solid oral proxy cannot prove a mouth detail is hidden
incorrectly, and thin clay tessellation can undersample tiny details. The
unresolved list below routes those families to more appropriate fixtures.
The corrected card also changes the original neutral rerun to 179 mixed,
89 contained, and one detached by vertex-sample classification.

## Unresolved fixtures by intended mount

All 91 original flags were classified: **87 body**, **1 body-plan proxy**,
and **3 limb**. Original placement orientation was 81
native body, four surface-aligned body, two forward body, three
surface-aligned limb, and one native body-plan proxy. Apart from the three
surface families tested above, the following 88 placements remain unverified
on an appropriate carrier. Categories name the *next fixture to build*,
not proven fixes; no card defaults were changed based only on the neutral sweep.

- **Skull, oral or nasal aperture, food handling and head sensory:** use
  a tapered head and explicit front/ventral mounts; place mouthparts on the
  real jaw/pad and allow intentionally stowed or recessed material. Check
  the open pose before calling a feeding feature missing.
  `beak_hooked`, `bifid_proboscis_gutter`, `bipectinate_sensory_antenna`,
  `centipede_forcipules`, `coiling_siphoning_proboscis`, `crossed_bill_tips`,
  `distal_bill_flexure`, `erectile_nectar_brush_tongue`, `everting_jaw_crown`,
  `externally_opening_cheek_pouch`, `folding_rostral_sheath`,
  `interdigitating_sieve_teeth`, `intracranial_jaw_hinge`, `mouth_palps`,
  `muzzle`, `nautilus_digital_tentacles`, `odonate_prehensile_labium`,
  `paired_antennal_breathing_tube`, `paired_labellar_sponge`,
  `paired_mobile_mandibular_rami`, `paired_nectar_trapping_tongue`,
  `pendulous_nasal_vestibule`, `seahorse_suction_snout`, `whiskers`.

- **Shell, mantle, oral groove or non-spine chassis:** use a shell with a
  usable edge/opening, radial foot platform, column/flange or patterned
  mantle surface. A plain convex spine does not simulate these apertures or
  cavities. Check incision/negative space and hinge sweep separately.
  `ambulacral_tube_feet`, `asymmetric_shell_holdfast`,
  `basal_pedal_attachment_disc`, `byssal_tether_fan`,
  `chiton_pedal_sole` (body-plan proxy), `cubomedusan_tentacle_pedalium`,
  `expandable_burrowing_foot_wedge`, `folding_pleonal_apron`,
  `foot_carried_shell_operculum`, `fused_double_siphon`,
  `hinged_bivalve_valves`, `hinged_plastral_lobe`, `mantle_ribbon_fin`,
  `mussel_mantle_lure`, `ophiuroid_jointed_arm`, `paired_shell_aperture_valves`,
  `perforated_shell_vent_row`, `sediment_lunule_test_sector`,
  `segmented_grasping_cirrus`, `shared_colonial_cloacal_rim`,
  `sheathed_tentacle_with_tentilla`, `siphon`, `subumbrella_velarial_shelf`.

- **Limb, appendage pad or socket:** choose a shaped arm, flattened
  tarsus, ventral segment, or thorax socket. Several cards label these
  native ornaments as body mounts; that is not evidence that a dorsal
  mid-body site is meaningful. Use a local limb/part site where the feature
  is anatomically distal and check the relevant action, e.g. closing or
  swimming, apart from seating.
  `biramous_chaetal_parapodium`, `clubbed_halter_balance_organ`,
  `crustacean_swimmerets`, `deployable_water_carrying_feather`,
  `distal_tentacle_club`, `eversible_palpal_adhesive_pad`,
  `folding_fringe_swimming_oar`, `fossorial_tibial_shovel`,
  `hindfoot_excavation_spade` (limb), `kneecap` (limb),
  `latched_ventral_springfork`, `opposed_spined_foreleg`,
  `petalled_pusher_foot`, `sea_spider_ovigers`, `segmented_caudad_clasper`,
  `stiff_to_membranous_forewing`, `stomatopod_hammer_limb`,
  `subchelate_palm_fold`, `suction_disc_tarsal_palette`,
  `tibial_basket_pollen_press`.

- **Tail, caudal fin, posterior contact:** use a tapered tail or peduncle,
  with axial alignment and sections at root, mid span and tip. A continuous
  rail or membrane needs the right host profile over its entire span, not
  just at its pivot.
  `barbed_caudal_sting`, `bark_bracing_rectrix_pair`, `flattened_leaf_tail`,
  `hollow_quill_rattle`, `joined_terminal_median_fin_rim`,
  `paired_caudal_peduncle_keels`, `paired_to_single_caudal_scute_crest`,
  `ray_fan_with_ventral_sword`, `salamander_axial_fin`,
  `serial_caudal_finlets`, `solid_axial_swim_paddle`, `ventral_tail_contact_strip`.

- **Skin patch, surface relief or bulk:** use representative radii and wave
  profiles, control voxel size relative to relief, inspect sections as well
  as the fused silhouette; buried volume alone does not disqualify
  intentional subcutaneous bulk.
  `bulge`, `dorsal_brood_cell_patch`, `flank_spike_fringe`,
  `pedicled_ribbed_denticle_field`, `pressure_erectile_dermal_spine_field`,
  `raised_trunk_annuli`, `rolling_overlap_tergite_row`,
  `vascular_flank_filaments`, `ventral_traction_scute_row`.

## Reproduce

From repo root (artifacts remain outside the checkout):

```sh
out=$(mktemp -d)
GB_REPRESENTATIVE_FIT_OUT="$out" cargo test --release --locked -p gb-rig \
  --test representative_fit -- --nocapture
cargo build --release --locked -p gb-cli
target/release/globberator render "$out/lateral-socket-0-adjusted.json" \
  --out "$out/lateral-three-views" --views top,side,three_quarter --size 520x390
```

For the two-profile rescreen, save the original neutral output from the
PR #2 baseline (`c74b81c`) using the
[catalog audit instructions](catalog-audit.md), then run from the current checkout:

```sh
GB_FIT_BASELINE_LOG="/absolute/path/to/baseline-surface.log" \
  cargo test --release --locked -p gb-rig --test representative_fit \
  rescreen_neutral_flags -- --ignored --nocapture
```

The neutral historical counts refer to PR #2; current runs use the corrected
tactile-leg card.
