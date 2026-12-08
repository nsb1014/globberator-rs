# Library data

Copied unchanged from the Python Globberator repository
([nsb1014/globberator](https://github.com/nsb1014/globberator), MIT):

| Folder | Source | Contents |
| --- | --- | --- |
| `parts/` | `globberator/data/parts/*.json` | 328 part specs: purpose, anatomy references, mount rules, controls with ranges, joint chains, motion roles, compatible tips |
| `animations/` | `animation_library/` | 348 eight-frame pose sheets across 15 body plans (`sheets/`), the machine manifest, the ground/air/water decks, and the offline catalog page (`index.html`) |

These files are the specification the three.js generators are built from. A
part id in a recipe resolves to a generator in `src/parts/index.js`; run
`node -e "import('./src/index.js').then(m => console.log(m.generatorStatus()))"`
to see which ids have generators. The animation README and checklist still
describe the Python `pf.py` commands they were written for; the sheets and
manifest are format-neutral.
