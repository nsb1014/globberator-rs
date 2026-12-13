# Project reference outputs

Start the CLI or MCP server in the game project directory. Set
`GLOBBERATOR_PROJECT` to that directory if the server starts elsewhere.
An explicit `--project DIR` takes precedence. Each project keeps its own
`.globberator/references/` and `.globberator/presets/`. The first
`run init`, `reference list` or `preset list` creates the folders and
a local Git ignore file. The repository keeps just the beagle, moth and ray
showcases. Project standards start empty. `run init` reports `standardStatus`:
`missing` for a new project, `disabled` when you opt out, or `pinned` when
the run has selected an approved snapshot. When missing, the candidate and
final outputs repeat the promotion instructions. Review the first asset
against the brief and measured references; do not treat that draft as its own
baseline.

## Establish a standard

1. Use `run init`, `run candidate`, `run accept` and `run finish` as usual.
2. Review the exported GLB, contact sheet, video and warnings with the
   person approving the asset. A passing build can still have visual flaws.
3. After approval, run `globberator reference promote NAME --dir RUN`.
   This selects the new standard in the run's project. Pass `--project DIR`
   to copy it to another project instead. Use a fresh name for each revision.

Promotion saves a copy of the recipe from export time, the GLB, sidecar,
report, review sheet and any review video. The manifest records the brief,
clip speeds and flags. Only finished runs passing the five hard gates can be
promoted. Re-run `run finish` on older runs to capture the recipe.
Keep these outputs local. Nothing is uploaded by the tool.

## Review new work

`globberator reference list` shows available snapshots and the active one.
Use `globberator reference use NAME` to switch or `reference use none` to
disable comparisons. A new `run init` pins the active reference by path.
`--standard NAME` or `--standard none` overrides it for that run only.
Keep that folder in place until the run is complete. Reference PNGs and
measured ratios supplied to `run init` still work independently.

Look at `standardComparison.contactSheet` in the candidate or final output.
The left column shows the approved GLB at LOD0. The right shows the current
candidate clay or the finished GLB. Cameras frame each creature separately,
so judge shape and finish here and check physical dimensions in the sidecar.
The MCP response includes the sheet. Open `standardComparison.strips` for
side views at matching fractions of each shared clip. Candidates use
`--clips` and final reviews use all exported clips. `unmatchedClips` and
`standardOnly` identify differences in the available motions.
These comparisons inform visual review and do not change build gates.

Reuse a successful fragment with `preset derive` and the saved
`.globberator/references/NAME/recipe.json`. Use `preset list` to discover
editable files. See [presets](presets.md) and [optimization](optimize.md).
