# Returning through connected notes

## Design before implementation

Put compact Back and Forward controls beside the document path, using Note Lab's existing paper,
ink and blue focus palette. Draw small chevrons in Rust so they do not rely on font glyph coverage;
provide full accessible names, destination title/path tooltips and Command+[ / Command+] shortcuts.
This row must fit at 760 × 520 and stay useful in Focus mode. Keep the writing controls below it.
The navigation controls belong to the document, where following a link changes the current note.

Remember up to 128 visits in this notebook session. Store stable note identity, the last displayed
Read/Write/Graph mode and per-visit Read/Write vertical positions. Ordinary reselecting the current
note creates no duplicate; following a same-note heading link records a visit so Back can return
to its previous position. A new selection after Back replaces the forward branch. Mode changes
alone do not add visits. Text cursors/undo remain in the existing editor's per-note state; graph
camera state remains the graph view's session state.

Back/Forward use the current snapshot and existing buffers. Skip missing clean notes, but retain
access to an unsaved missing note. Renames follow stable IDs. Never discard a buffer, resolve a
conflict or write a file while traversing. Returning cancels pending heading/completion actions,
restores the selected mode and position, and reveals the sidebar row. Explicit heading links still
land at their destination. Disable traversal during modal dialogs and foreground operations; leave
ordinary text and graph arrows alone. Clear the trail only after a successful guarded notebook
transition, keeping it on failure or new-writing cancellation. No saved metadata or MCP changes.

Verify real egui input and rendering: branching, bounds, same-note heading returns, Read/Write
positions, Unicode text/cursor/undo retention, duplicate titles, rename/delete behavior, shortcut
ownership, modal guards, failed/successful notebook switches, and narrow control accessibility.
Run the integrated release and MCP checks, package separately, and briefly inspect native appearance.

## Implementation

The session trail stores only stable note IDs, modes and two optional vertical offsets per visit.
Selection, link/heading activation, search, pins, graph selection and recovered drafts pass through
the common selection path. Traversal reuses existing edit buffers and does no file I/O. A deleted
note is a valid destination only while its buffer is dirty; its conflict remains visible. A
successful notebook-open receipt clears the trail after the existing protected-writing check.

Read and Write positions come from the actual ScrollArea output. Explicit travel resets that
scroller's animation/momentum state before setting its offset: testing found that an unfinished
heading animation otherwise pulled the returned visit away from its saved position. Ordinary
heading jumps keep their existing animation. Cursor/undo state stays with the native TextEdit;
cursor movement itself can be a separate undo state in that editor.

The eight added headless cases use real egui frames, the production theme and a 760 × 520 window.
They cover pointer Back/Forward, per-visit Read positions, same-note headings, branching, stable-ID
renames, missing/unsaved notes, Graph mode, the 128-visit bound, exact shortcut ownership, modal/busy
guards, Focus mode, Unicode typing, scrolled Write positions, cursor/undo retention, and failed,
cancelled-by-new-writing and successful notebook transitions. The initial missing-link fixture
and stale-animation failures remain in the artifact logs. All eight cases passed after the fixes;
the integrated release suite is recorded below when complete.

Positions are vertical pixel offsets, clamped by the current rendered document. Resizing or editing
the content can change what occupies that position; this is not a semantic text anchor. Graph
camera state and writer cursor state remain per-session/per-note, rather than per-visit copies.
The trail is not persisted across app restarts. Native VoiceOver announcements and performance or
retrieval-quality gains have not been established by this feature.

## Verified checkpoint

Artifacts are in `artifacts/trail-20261116T152011Z`, including the new `Note Lab.app`, source ZIP,
hash manifests, changes from the previous checkpoint, logs and verification record. All 190
release tests passed: 127 library/controller/input and 63 integration cases. One opt-in profile
remains deliberately ignored. Formatting, release binaries, both bundled MCP flows (16 tools),
packaging and strict deep codesign passed. The existing heading, link-popup, pins and graph input
tests also passed with the new document header.

Native CUA review used two clicks and one screenshot: Current reading opened Research/Reading.md,
Back returned to Welcome, and Forward became available. The header, path, document and Saved
status were visible. There was no native typing or scrolling. Narrow geometry, writer state and
edge cases were checked headlessly; native VoiceOver acceptance remains open. The screenshot
stays in the conversation CUA output, with no exported image. The older connected-writing app was
closed normally after observing Saved. Only this new build remains open on the original Welcome
fixture; prior bundles and fixtures are preserved.

All 33 protected Markdown files kept their hashes. Only documentation changed after the build
manifest. No dependency, storage, MCP, graph-revision or retrieval-policy contract changed. The
local Apple Silicon bundle is ad-hoc signed, not notarized. The full product goal remains active,
including richer editing, long-note responsiveness and native accessibility. Fixed graph remains
the default; public POMDP/DRIFT/PageRank reruns remain deferred.
