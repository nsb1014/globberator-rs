# Animation library review

The [PR review](https://github.com/nsb1014/globberator/pull/26#issuecomment-7245665370) records the
independent review of the original deck. The follow-up visual pass checked the
five regenerated motion sheets.

| Sheets | Follow-up observations |
| --- | --- |
| [Bat hang idle](sheets/bat/hang_idle.png) and [wing threat](sheets/bat/wing_threat.png) | Both feet stay on the overhead perch. The idle holds the folded wings while the threat opens and closes both membranes. |
| [Cetacean dive](sheets/cetacean/fluke_out_dive.png) and [fish dive](sheets/fish/pitch_dive.png) | Both pitch downward and settle at depth. The cetacean's flukes clear the waterline and submerge again. |
| [Cetacean breath](sheets/cetacean/surface_for_breath.png) | The head rises through the waterline, holds at the surface, and levels. |

An independent second visual pass on the revised sheets is pending.

## Automated verification

- The Blender 4.3.2 fast suite checked grouped selection errors, the unavailable
  gallop capability, the bake gate and selected-only GLB export.
- A separate completed-Blender-file check confirmed the CLI rejects missing
  review records and accepts the matching recipe review.
- The renderer's `--check` was exercised on a clean catalog and on a temporary
  catalog with a missing and an orphaned sheet. It returned a failure for the
  latter and left the files untouched.

```text
$ blender -b -t 4 --python-exit-code 1 -P pf.py -- test --fast
tests: 1359 passed, 0 failed (123s)
```
