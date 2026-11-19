# Main shell and graph redesign

The user rejected the previous UI and explicitly asked Claude for a broader redesign. The design,
ownership contract, before/after software renders and complete handback are in
`artifacts/claude-ui-redesign-20261116T162401Z`. Claude declared STATUS: COMPLETE and released
ownership. Root verified the exact eight delivered source hashes before integration.

The implementation uses a 40pt global toolbar, one 36pt document bar, 28pt one-line navigation
rows, a 24pt status bar, common button/segmented-control roles, and a clearer search field. Read
keeps a 26pt title; Write uses the Markdown title itself. Paths distinguish repeated note titles.
The graph has larger marks and labels, collision-aware label placement, path context and floating
controls. Disconnected components use a radial spring outside the largest component; all notes
and original source edges remain present. A faint grid pans/zooms with the graph. The design and its
implementation are original Rust.

The functional baseline is 218 release tests. Root's integrated candidate passed **222 release tests**
(159 library/controller/input, 63 integration; three opt-in profiles ignored), formatting, release
build, packaging, both bundled MCP flows with 16 tools, and strict deep codesign. The check ledger,
frozen build manifest, final source ZIP/manifests/diff and verification are in
`artifacts/ui-redesign-20261116T173115Z`. Only documentation changed after the tested build manifest.

The four added checks cover minimum-window document/control layout, dense navigation with repeated
titles, small-graph scale/labels with all nodes retained, and the disconnected-component spring.
Claude's first implementation broke restored Back scroll positions by applying them to the note
selected before drawing the bar. The final view re-reads selection after the bar; the unchanged
trail regression passes. Preserve the original failing log in the handback folder.

## Native review

The older heading-completion app was observed Saved, quit normally, and verified absent before
opening this candidate. Only the new bundle is running. It uses a separate original 37-note review
copy at `.test-work/ui-redesign-20261116T173115Z/Knowledge desk`, preserving previous fixtures.
The startup Read view exposed the five pins, content and explicit destination paths. One Graph
click and one native screenshot showed **37 notes / 77 links**, readable paths and selection card,
floating controls, compact rows and the shared document bar. The app remains Saved on Welcome in
Graph. No native typing, scroll loop or repeated behavior test was performed. The one emitted native
capture was 494411 bytes; avoid uncompressed multi-megabyte software captures in chat.

This establishes launch and a brief appearance review, not user acceptance or a complete native
accessibility audit. Native heading-popup appearance and redesigned dialogs were not inspected.
The thin bundled default font remains a visible polish gap. Dense label plates can obscure nearby
marks; user visual acceptance remains open.

## Scope and performance

The controller, storage, MCP and retrieval policies are unchanged. Union-find identifies smaller
connected components once at simulation creation; each simulation step adds linear center/reach
passes and the radial spring. It never adds semantic edges or drops notes. An entirely link-free
notebook keeps its free spread. The existing 10k finite-position test passes; no new native FPS,
simulation timing or comparative rendering benchmark was run for this theme.

The earlier graph-render and Read-cache timings belong to their frozen source checkpoints. Do not
present them as fresh timings for this redesign. Public retrieval reruns remain deferred and
graph_fixed remains the default; no new POMDP, DRIFT or generated-answer improvement is claimed.

`src/desktop_offscreen.rs` is an unregistered, opt-in QA helper, not a production rendering path.
Its separately isolated Metal capture check and existing-file protection are recorded under
`artifacts/offscreen-qa-20261116T163113Z`. Claude's CPU captures of real egui meshes have a documented
small-disc rasterization limitation; the native screenshot, rather than those discs, was reviewed.
