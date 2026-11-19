# Heading and display-text completion

## Design and collaboration

Claude's approved design and exact file-ownership contract are in
`artifacts/claude-proposal-20261116T152643Z`. Its result declares STATUS: COMPLETE and releases
ownership; Codex verified all nine delivered file hashes before integration. The
implementation is original Rust and keeps Note Lab's visual palette.

In Write mode, `[[#heading` lists the current note's headings. `[[note#heading` lists headings
from exactly resolved candidate notes, with paths distinguishing duplicate titles. `|display text`
sets the inserted Markdown label. If the note part is unresolved, choosing a note makes its path
explicit before choosing a heading. Rewrites preserve existing heading/display suffixes and are
undoable. Generated Markdown uses exact relative note paths and the reader's shared anchor helper,
including duplicate/natural-suffix numbering, Unicode and exactly-once percent decoding. Only a
leading H1 title is hidden in suggestions; it still participates in anchor numbering.

Per-note heading results are cached by displayed content revision, preferring unsaved buffers.
Up to 1 MiB is parsed per input frame, except the first uncached note may take its full allowed
2 MiB so work can progress. Additional candidates continue on following frames. Idle frames do
no new parsing. This is bounded synchronous work, not a background worker or a measured latency
guarantee. At most eight candidate notes and eight suggestions are displayed, with explicit counts.

Code/embed/HTML/context exclusions, source-range/cursor/graph checks, IME and normal Enter/Tab/
Escape ownership, text undo, conflict/recovery state and source-size guards remain. Selection
rechecks the destination's displayed content revision. Stale targets invalidate both rows and
heading cache. Unsupported global heading search/block references explain the available action.
There is no Create row yet; its asynchronous file/continuation contract is drafted separately.

## Codex integration review

The combined build includes the guarded creation controller and measured reader cache from their
separate verified checkpoints. Claude's debug compatibility run is supplemental; Codex performs the
integrated release/MCP/package checks on the final tree.

Review found a self-reference edge case: inserting a heading link inside its own destination
heading can change its slug, and changing an earlier heading can renumber duplicates. A new real
input test reproduced a broken anchor before the fix. Heading choices now retain document order;
for same-note insertion, Codex previews the resulting Markdown and verifies the selected heading's
index, title, level and anchor before editing the buffer. If it would change the destination, the
writer retains the query with an explanatory notice. Ordinary same-note heading links still work.
This extra parse occurs only on explicit same-note completion, within the existing note size bound.

## Limits

Completion searches existing notes. No block references, whole-notebook heading index, note Create
row or generated answers are included. Current-note queries can reparse that note as its text
changes. Syntax input has existing 256-character/1024-byte bounds and does not accept `[ ] \ |`
inside display text/headings as literal query characters. Highlighting retains a rare contextual
case-folding limitation. A full native accessibility audit and long-query input latency study remain
open. No new retrieval policy, graph revision schema, storage format or dependency is introduced.

## Combined verification and UI feedback

`artifacts/heading-completion-20261116T161346Z` passed all 218 release tests: 155 library/controller/
input cases and 63 integration cases, with two opt-in profiles ignored. Formatting, release bins,
both bundled MCP flows (16 tools), package and strict deep codesign passed. Only documentation
changed after the frozen build manifest. All 41 protected Markdown files
match their hashes. Source ZIP/manifests, delivery/review records, diff and check logs are retained.

The older trail window was observed Saved and quit normally. The combined build was launched
with its new original eight-note fixture. Native CUA observed the user navigating Graph mode and
captured one graph screenshot; root performed no clicks, typing or scrolling in this build. The
heading popup itself was not reviewed natively: the user then rejected the overall UI and explicitly
asked Claude to work on it more. This is not visual acceptance. The visible graph has oversized
chrome, loose sidebar spacing, very small nodes and weak labels in a large empty canvas. A broader
main-shell/graph redesign is the user's next priority. Only this combined app remains open; prior
bundles/fixtures are preserved. It is a local ad-hoc-signed Apple Silicon build, not notarized.

The overall goal remains active. Headless correctness and performance results do not establish
that the current UI meets the user's expectations. Heading parsing latency, native accessibility,
Create-and-link and remaining broader product work are still open. Fixed graph stays default;
no public retrieval/POMDP benchmark was rerun or answer-quality gain claimed.
