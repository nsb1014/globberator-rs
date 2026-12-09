# Library data

| Folder | Contents | Used by |
| --- | --- | --- |
| `parts/` | 328 part specs from the Python Globberator (`globberator/data/parts/*.json`, MIT): purpose, anatomy references, mount rules, controls, joint chains, motion roles, compatible tips | `search`, `describe --part`, part fitting |
| `parts_geometry/` | The same 328 parts as quantised base meshes with per-control offsets, exported by `tools/export_parts.py` | Opt-in library parts in recipes (`gb-parts::library`) |
| `animations/` | 348 eight-frame pose studies across 15 body plans, the manifest and the ground/air/water decks, from the Python repo's `animation_library/` | `animations list` and `animations bake` |

The animation README and checklist still describe the Python `pf.py`
commands they were written for; the sheets and manifest are format-neutral.

## Locked

These files are finalised. `LOCK.json` holds a SHA-256 for every file here,
and `cargo test` fails if any file is changed, added or removed. To change the
library on purpose, make the change, regenerate the lock and commit both:

```sh
GB_UPDATE_LOCK=1 cargo test --release -p gb-tools --test library_lock
```

The lock covers the data, not the code that reads it: a change to part
evaluation or the animator can still change what a part or study produces.
