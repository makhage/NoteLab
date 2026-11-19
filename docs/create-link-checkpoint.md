# Create-and-link continuation

This continues the frozen 230-test UI polish checkpoint. The integrated candidate is packaged and
open at `artifacts/create-link-20261116T2100Z/Note Lab.app`. Preserve the previous source and
verification records. The current artifact retains the initial failures, passing checks, exact
tested source ZIP, final source/manifests/diff and verification.

An eligible `[[note` query with no exact existing target adds a separate Create action after the
ordinary matches. It opens the ordinary editable New note dialog, without creating a file or
editing the source. The default path follows the wiki resolver's source-relative interpretation,
decodes once, and uses a visible .md filename. Heading, embed, alias-only, invalid and existing or
ambiguous exact targets do not offer creation. The user may edit the path before committing.

Create note remains the explicit commit; the activation gesture and held Enter repeats cannot
submit it automatically. Parents must already exist, following the storage contract. Invalid,
colliding or unrepresentable paths fail without writing. An I/O failure keeps the matching form
and source available for retry; it does not select a substitute target or filename.

A guarded receipt queues source insertion until after that frame's document input. Its token
records notebook/selection/editor-activity generations, source identity/path/base/content revision,
exact pending byte range and original slice, and collapsed character cursor. This makes source
typing, undo/caret round trips, navigation, observed rename/removal/conflict, form replacement,
path edits and same-frame input invalidate the continuation. Form edits have an epoch even when
the path is changed back. The new graph revision is expected to differ; the callback checks the
specific actual target and current collision/size rules rather than comparing the old graph hash.

Successful insertion uses the ordinary completion's shared undo/cursor transaction, leaves the
writer on the source and creates no canonical source write. Save updates the source graph. Undo
removes the link but retains the new file. Cancelled/stale continuations retain the file and current
writing, with its path and Search guidance. A queued callback after a notebook change names the
original absolute location instead of suggesting the new notebook's Search.

Initial failure evidence is retained. The first path test wrongly assumed automatic parent-folder
creation; it now verifies missing-folder failure and retry. Three old empty/disabled popup tests
used queries that now legitimately offer Create; they retain empty-state coverage using a missing
heading target and exact disabled target instead. The normal keyboard-creation fixture omitted a
key release between two Enter presses; egui correctly marks the second as repeat. The fixture now
models separate physical presses, and a new regression explicitly checks held-key non-submission.

The full preliminary debug run passed 249 tests (185 library/controller/input, 64 integration;
three opt-in profiles ignored). A later 14-test creation run also passed with real path-edit/undo
and source-typing/undo round trips. The checks cover explicit activation versus held Enter,
minimum-window/accessibility metadata, collision-after-submit/retry, exact actual target identity
with duplicate titles, cancellation/replacement/path edits, source cursor/history/navigation,
same-frame input, observed external rename/removal/revision, notebook switches, duplicate receipts,
undo/redo/save/reopen/graph targets and the 2 MiB source bound without allocating its full galley.

The new path tests exposed a pre-existing storage bug on the actual case-insensitive lab volume:
creating through `folder/` when the existing directory is `Folder/` wrote the file but returned
Missing because scanning reported the actual parent casing. Storage now returns the unique folded
path's actual Note/ID from the fresh snapshot and rejects ambiguity. The failing physical-file test
is retained in parent-case-before.log; the fixed test and edited-path UI continuation pass. Missing
parents are still rejected and existing files are never overwritten. This is the sole storage
behavior change; internal path-validator visibility also allows consistent UI preflight.

## Integrated release and appearance checks

The exact integrated tree passed **249 release tests** (185 library/controller/input, 64
integration; three opt-in profiles ignored). A separate built-in-font process passed all 185
release library/UI tests. Formatting, release build, both real bundled MCP flows with 16 tools,
packaging and strict deep codesign passed. All 154 tested files stayed unchanged through those
checks. Only documentation changed for final reporting. No dependency, MCP/retrieval-policy or
graph-layout change was made; the storage receipt fix is described above.

An isolated copy of the frozen tested tree rendered the Create row and its dialog through
egui-wgpu on Apple M3 / Metal at 760×520 logical points / 2× scale. It validated all 37 fixture
notes/77 resolved links, no file on activation, unchanged source, and refusal to replace existing
capture outputs. Both original PNGs remain on disk; the lossless review copies are 123408 and
133286 bytes, with CRC/raw-scanline equality recorded. The opt-in harness exists only in the
isolated tree, so it does not add an ignored production-source test.

Native replacement initially stopped when the user was actively navigating the previous app.
The user explicitly chose “Switch to the new build now.” After a fresh Saved observation, the
prior app quit normally and no process remained. The new bundle opened a separate original
37-note review copy at `.test-work/create-link-20261116T2100Z/Knowledge desk`. Its short Welcome
note was preauthored with a pending query and the same three original outgoing destinations;
no native typing or canonical source edit was needed.

Root switched to Write, placed/focused the caret at the prepared query, observed the enabled
Create Field notes action and opened it. One native screenshot (349711 bytes) showed the actual
path, two-stage wording, retention hint and Create/Cancel controls without clipping. Cancel and
Graph returned to Saved / Welcome, 37 displayed notes. All 37 canonical hashes remain unchanged
and Field notes.md is absent. End-to-end commit/undo/save/race behavior was tested headlessly,
not replayed through a long native script. Brief input-state guards were resynchronized; no app
hang was established. Only this useful current build remains open.

The offscreen captures and minimum-window/accessibility metadata tests are not a native
VoiceOver audit or user visual acceptance. No new frame-rate, retrieval or answer-quality gain
was measured. HEADLESS-READY.json records the earlier pre-switch state; verification.json is the
final checkpoint. Public benchmark reruns and POMDP/DRIFT promotion remain deferred, graph_fixed
stays default, and the full product goal remains active.
