# Interface type, Markdown editing and graph legibility

This follows the frozen 222-test main redesign. Claude's second-pass claim, coordination reply,
delivered hashes, retained failures and ownership release are in
`artifacts/claude-ui-polish-20261116T2022Z`. Root's integrated release checkpoint is
`artifacts/ui-polish-20261116T2050Z`; consult its check ledger for completed checks.

The Mac UI loads the operating system's interface and monospaced fonts at runtime, with egui's
built-in fonts retained as fallbacks. System font files are not copied into the repository or
bundle. `NOTE_LAB_BUILTIN_FONTS=1` exercises the fallback in a separate process. This is a Mac
prototype; identical typography across platforms is not established.

Write adds display-only Markdown styling: heading sizes, quieter editable syntax, distinct links,
code, quotes and list markers. Every source byte remains present in order. Link detection and
insertion, cursor/selection, undo, storage, revision checks and recovery keep their existing
contracts. The styling pass has a 512 KiB source limit and a 16384-section threshold (at most eight
additional sections to finish/fall back), with complete plain-text fallback. These bounds do not
truncate the note. Search positions are cached within
the scan so unfinished markup does not repeatedly search the same suffix.

The graph follow-up makes labels avoid node marks, floating controls and the selection card,
uses less-crowded positions for selected labels and makes the grid quieter at small scales.
Sidebar hints name folders more naturally instead of eliding the middle of folder names. No
semantic edge is added and no source note is dropped. Mark-avoidance uses screen cells and is
limited to visible sets up to 1500; dense graphs can still need zoom/selection to read detail.

## Independent parser review

Root found quadratic work in the first styling candidate before delivery: long unfinished wiki
links repeatedly searched almost the entire remaining suffix. The exact independent probe and
both frozen candidate sources are in `artifacts/markdown-style-review-20261116T2040Z`. On its
128 KiB `[` input, three-sample debug layout-job construction medians changed from 15385.39 ms
to 8.69 ms after the fix. The other unfinished-target input also passed. Both probes verified
the unchanged text and complete, contiguous section coverage.

Those are diagnostics of the saved work-in-progress modules, not native/release input latency,
galley/GPU time, retrieval quality or general editor throughput. Deterministic work/section bounds
and adversarial/UTF-8 regressions are the guarantee. Root verified that rustfmt 1.90 / edition 2021
applied to the independently probed fixed source produces the delivered styling module exactly;
delivery-equivalence.json records both hashes. The delivered source therefore has no additional
implementation change beyond that tested fix.

## Validation status

Root verified all eight delivered hashes before integration and confirmed every other existing
source file matches the first redesign. The integrated root tree passed **230 release tests**
(167 library/controller/input, 63 integration; three opt-in profiles ignored). A separate process
with built-in fallback fonts passed all 167 release library/UI tests and the same three ignored
profiles. Formatting, release build, both bundled MCP flows with 16 tools, packaging and strict
deep codesign also passed. The runner verified that all 150 frozen source/documentation files
remained unchanged throughout the checks. Only documentation changed for final reporting.

The previous app was observed Saved, quit normally and verified absent before this bundle opened.
Only `artifacts/ui-polish-20261116T2050Z/Note Lab.app` is now running, Saved on Welcome in Graph,
using the existing `.test-work/ui-redesign-20261116T173115Z/Knowledge desk` review notebook.
The Read view loaded its content, five pins and paths; one Graph click and one bounded native
screenshot (489042 bytes) showed all 37 notes / 77 source links. Root observed clearer type,
natural folder hints, larger marks, a shorter selection card and label placements avoiding nearby
marks in this fixture. No native typing or repeated behavior-test loop was performed.

Root also visually inspected Claude's compact GPU capture of the minimum-size Methods Write
view. Its temporary notebook name is a harness folder, not the native review notebook's name.
That image establishes styled-source appearance in an offscreen frame, not native editing,
hidden-syntax Live Preview or VoiceOver acceptance. Markers remain editable; the system font
uses its default display instance with one weight. Dense graph labels can still give way, and
mark avoidance is limited as stated above. User visual acceptance remains open.

Final source ZIP/manifests/diff/verification and the exact test logs are retained in the release
artifact. Preserve all previous bundles, source snapshots, original fixtures and failed attempts.

Storage, MCP tools and graph_fixed retrieval remain unchanged. No public retrieval benchmark,
POMDP/DRIFT policy promotion or generated-answer improvement is part of this UI pass. The full
product goal and user visual acceptance remain open.
