# Animation library review

The original deck passed an independent review when it was authored. The follow-up visual pass checked the
five regenerated motion sheets.

| Sheets | Follow-up observations |
| --- | --- |
| [Bat hang idle](sheets/bat/hang_idle.png) and [wing threat](sheets/bat/wing_threat.png) | Both feet stay on the overhead perch. The idle holds the folded wings while the threat opens and closes both membranes. |
| [Cetacean dive](sheets/cetacean/fluke_out_dive.png) and [fish dive](sheets/fish/pitch_dive.png) | Both pitch downward and settle at depth. The cetacean's flukes clear the waterline and submerge again. |
| [Cetacean breath](sheets/cetacean/surface_for_breath.png) | The head rises through the waterline, holds at the surface, and levels. |

An independent second visual pass on the revised sheets is pending.

## Automated verification

`cargo test --release -p gb-tools --test library_lock` checks every file in
the library, sheets and decks included, against `library/LOCK.json`.
