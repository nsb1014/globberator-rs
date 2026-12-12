# Editable project presets

Use a preset to copy one part, limb or motion into another recipe. Presets
default to `.globberator/presets/KIND-ID.json` under the current project.
Use `--project DIR` or `GLOBBERATOR_PROJECT` to choose that project, or
`--out FILE` to choose an explicit preset path. Deriving a preset keeps
existing files intact. Use another filename for a second variant.

```sh
globberator preset derive part ear_pinna
globberator preset apply recipe.json .globberator/presets/part-ear_pinna.json --uid ears --out next.json
globberator preset derive motion pawed_quadruped.walk --recipe next.json
globberator preset apply next.json .globberator/presets/motion-pawed_quadruped.walk.json --uid amble --out animated.json
```

The commands above assume a pawed quadruped. For a different rig use
`animations list RECIPE` to choose a compatible study. Review the study
sheet and compare the resulting clip strip with the project standard.

## What to derive

| Kind | ID | Editable value |
| --- | --- | --- |
| `part` | Library family | Part instance, tip or joint chain |
| `motion` | Study ID | Base clip with style and overlay, or an empty track scaffold |
| `local-part` | Recipe part UID | Complete instance, including its mount and controls |
| `limb` | Recipe limb UID | Chain with any custom shapes and tip |
| `clip` | Authored clip name | The entry from `motion.clips` |

All except `part` require `--recipe FILE`. A promoted project's
`references/NAME/recipe.json` can serve as the source. Copy host parts before
their children. Extracting one fragment leaves global settings, skin paint
and separately mounted children in the source.

## Editing and applying

Edit `value` in the preset. The `reference` section preserves the library
card or study for inspection. Changes to the card have no effect on the
locked library. Applying a preset copies the edited definition into an
ordinary recipe. The recipe still uses the installed library for any family
IDs, and can be built without the preset file.

- A matching UID or clip name replaces that entry in the output. Use a
  fresh `--uid` for a separate variant. For a tip, `--uid` identifies
  the destination limb and replaces its tip.
- Surface parts use the family's normal mount rules. For a limb-mounted
  surface set `value.onLimb`. Set `value.mount.u` to a normalized spine
  position in [0, 1] in place of `value.mount.bind` for a portable mount.
  Library limbs use the card's editable rest chain and family motion limits.
  Core sculpts are reference cards only. The body still needs a spine or
  profile. The native `paw_digitigrade` tip uses its native controls.
- The optional top-level `remap` maps exact source names to destination
  names, e.g. `{"fore_L":"arm_L","elbow_L":"wrist_L","r8":"nose"}`.
  It applies to host IDs, mount stations, bone references, limb channels,
  gait offsets, `bone:NAME` targets and each child in a bone track chain.
  Remapping two channels to one destination is an error.
- For a ready motion, edit the base clip's overlay and style. The preset
  copies study stride and lift where supplied. Timing comes from the
  animator. Built-in action keys, when present, are recorded in
  `reference.actionKeys` for use in a custom action. Special procedural
  behavior can depend on the original action name. Legacy quadruped clips
  available only through the separate gait engine use their original name
  and support selection only.
- A `reference_only` study has an empty `value.tracks`. Author keys before
  applying it. The generator does not infer 3D poses from a sheet.
- Applying a clip exercises it on the destination rig and appends its name
  to an explicit `motion.include` if missing. Set `expectations.clips`
  separately to require it at delivery.
