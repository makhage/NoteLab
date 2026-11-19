# Notebook-local graph preferences

The graph remembers its local/all scope, link depth, Controls panel, unlinked-note visibility,
labels, folder colors, arrows, node/edge sizes and force settings in
`.note-lab/graph-preferences.json`. The versioned document contains only display choices;
explicit Markdown links and the fixed retrieval policy remain authoritative.

Each notebook loads its own settings when opened. The canvas is reset on a successful notebook
transition, so a previous notebook's search filter, camera, worker and layout do not leak into it.
Text queries, positions, dragging/pinning and camera state are deliberately temporary. Opening a
notebook without settings uses the existing defaults and creates no preferences file until a
choice changes.

## Persistence and failure behavior

View changes debounce for 400 ms and write off the render thread through the existing worker I/O
gate. They neither own foreground busy nor invalidate a note refresh. A per-session sequence
rejects older writes that execute after a newer transition/exit flush. The latest value is flushed
before opening or creating another notebook and in the normal-exit fallback. Changes back to a
saved value must still flush if an older write is in flight. A save acknowledgement cannot replace
newer view input or clear a note operation's busy state.

Persisted controls are temporarily disabled during foreground operations, including notebook
transitions; canvas navigation remains available. Background preferences writes and periodic
refreshes do not disable them. A successful open creates a fresh graph session; stale receipts
from the previous session cannot acknowledge it. The existing writing/draft checkpoints still
control whether a notebook transition can complete.

Storage validates ranges, version and fields, caps reads at 16 KiB, rejects symlinks/non-regular
files and uses the notebook's root identity, advisory lock, staged write and directory sync.
The expected content revision is required even for an initially absent file. Another writer's
changed settings are retained with a visible warning; automatic replacement stops until reopening.
Lock contention can retry after the debounce interval. Invalid or future metadata leaves notes
usable with default, session-only view choices and is never rewritten automatically.

Normal exit makes a final synchronous attempt after preserving dirty note drafts. This does not
promise persistence under force-kill, power loss, an unavailable disk or persistent contention.
As with other notebook metadata, an uncooperative process can race filesystem checks; this is
not cross-process collaborative preferences. External preference changes are loaded on reopen,
not live-synchronized into the current view.

## Verification

Artifacts: `artifacts/graph-preferences-20261116T044435Z`.

Eleven new headless cases cover exact round-trip/reopen, unchanged Markdown/identities/graph revision,
competing writers, invalid/future/oversized metadata, invalid numbers, symlink/replaced/missing roots,
notebook switching and same-notebook reopening, out-of-order writes with a revert, normal-exit flush,
foreground busy/refresh isolation, newer input during saving, stale receipts, malformed-file opening,
lock contention and subsequent external edits. A real egui input test restores controls, verifies
the projected graph excludes unlinked notes, resets temporary query/camera state, and verifies that
persisted controls are frozen during foreground operations and enabled afterward.

The complete release suite passed 99 tests (56 library/controller/input, 27 core, four graph
preferences, seven outline and five startup), with one opt-in graph profile deliberately ignored.
Formatting, both release binaries, both real MCP protocol flows and strict deep codesign passed.
No dependencies or lockfile changed. The separately packaged `Note Lab.app` was launched with a
copy of the original 55-note graph fixture and pre-existing versioned preferences.

A single native screenshot checked the graph and restored Controls panel. It showed All notes,
Controls open, Hide unlinked notes on, 54 of 55 notes displayed, folder colors and arrows on,
node size 1.25, line width 0.80, spacing 150 and repulsion 1.25. The empty temporary query field
and complete control panel were visible. This was an initial arranging frame, not a settled-layout
or frame-rate measurement. There was no long native click/restart sequence: persistence, failures,
switching and normal exit were exercised headlessly. The screenshot is retained in the conversation
tool output. The new app remains open on that original test graph; older running apps were retained.

No retrieval-quality or performance comparison is introduced by this change. The broader app goal,
native VoiceOver evaluation and richer editing workflows remain open.
