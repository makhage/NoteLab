# Pinned working notes

## Design before implementation

Add a notebook-local, ordered pinned-note list above All notes. Reuse the existing title/path
rows, daylight palette, selected state and 50 px row height. Preserve list virtualization and
fixed Open/New/recovery footer controls. Show the pinned section only when pins exist. A Pin /
Pinned button in the document toolbar makes the action visible; Arrange opens a compact window
with Move up, Move down and Remove controls. The window's Done action stays outside its scroll
area. No decorative cards, metrics or inferred priorities.

A pin is a human-chosen navigation starting point. It is not evidence read, semantic truth,
retrieval relevance or an instruction to an agent. Do not change graph_fixed or other ranking.
One ordered list is the initial working set; named collections remain separate product work.

Store canonical UUIDs in versioned .note-lab/pinned-notes.json, independently of Markdown and
graph preferences. Cap at 256 unique pins and 16 KiB metadata. Preserve missing IDs explicitly;
do not silently drop, remap or replace them. Display current titles/paths from the snapshot so
identity-preserving renames keep pins. Missing metadata means empty without creating a file.
Reject invalid/future/oversized/symlink/replaced-root data without overwriting it. Use expected
file revisions, existing locking and staged atomic writes. Keep graph revisions/source bytes intact.

Share the existing debounced sequence-checked preference writer with graph settings. Maintain
separate sessions/files, frozen mutation controls during foreground transitions, worker-only I/O,
late-receipt guards, explicit unsaved errors, and flush-before-open/create/normal-exit behavior.
A late older write must not undo a newer reorder/removal. Draft protection remains higher priority.

Expose read-only list_pins through MCP, returning ordered compact note summaries and explicit
missing entries. Paginate at most 100 items (default 20), require graph AND pins revisions after
the first page, and re-read persisted metadata each call. No note bodies or hidden evidence updates.
Do not expose mutation tools in this milestone. Navigation metadata is untrusted source data.

Test persistence/reopen/reorder, duplicate/invalid/bounded metadata, conflicts, symlink/root safety,
renames/missing IDs, worker ordering and switching, dirty buffers, real narrow UI input/layout,
virtualized selection and both MCP flows headlessly. Use a brief screenshot for appearance only.
Preserve older bundles and fixtures; package to a new artifact directory. The user's latest
direction supersedes the earlier practice of leaving all test windows open: close finished
test apps normally and keep at most one useful current build open.

## Implementation

The shared core stores the ordered UUID list independently from note content and graph settings.
The desktop uses the existing preference writer with separate typed sessions for graph settings
and pins. Sequence checks, session identities and expected file revisions cover late writes and
receipts. Open/create/normal exit flush pending choices; typing and draft protections are retained.
Invalid loaded metadata leaves a clearly reported session-only list and is never repaired silently.
External metadata changes require reopening the notebook in the desktop; MCP re-reads every call.

The sidebar includes pinned and ordinary rows in one virtualized list. Selecting a pin reveals
its section controls too when both fit. Arrange keeps per-note action rows beneath the title/path
so the app's actual text sizes and padding cannot push Remove out of the window. Done and save
status sit below the scroll area. Missing entries can be removed here.

Five storage/pagination tests and seven controller/real-input cases cover the new contract.
The headless UI uses the production theme, toolbar and footer at 760 × 520, and checks glyphs
against their clip rectangles. It caught a hidden Arrange header and clipped Remove controls;
both initial failures and fixes are retained in `artifacts/pins-20261116T064938Z`.
Full release, bundled MCP and native appearance verification are recorded below.

The external REA-Lab volume disappeared during an interrupted build. A normal detach/reattach
finished successfully; the original volume UUID was verified before work continued. No forced
detach, filesystem repair or substitute mount directory was used. Previously running Note Lab
test processes were confirmed closed before this candidate was launched.

This is one ordered list, not named collections or semantic memory. No graph-v3 source schema,
retrieval policy, model configuration or dependency change is included. Generated answers,
native VoiceOver coverage, long-note rendering and the deferred public research benchmark remain
outside this checkpoint. The overall product goal is still unfinished.

## Verification

Completed checkpoint: `artifacts/pins-20261116T064938Z`. Its separate `Note Lab.app` contains the
release desktop and MCP executables. All 159 Rust tests passed: 96 library/controller/input,
28 core, 4 graph preferences, 5 history, 7 outline, 9 path navigation, 5 pins and 5 startup.
One opt-in rendering profile remains ignored. Formatting, the release build, both real bundled
MCP flows (2025-11-25 and 2026-07-28, now 16 tools), and strict deep codesign verification passed.

Native CUA review used two screenshots: the sidebar/document and Arrange window, plus two clicks
to open and close Arrange. Both pinned title/path rows, All notes, the document toggle, arrangement
actions, save status and fixed footer were visible. No native typing, reordering, pin writes or
manual scroll loop was used; those behavior checks ran headlessly. Accessible action names include
the note title, but native VoiceOver announcements were not tested. The current build is left on
the copied sample Welcome note with Arrange closed; all older Note Lab processes remain closed.

All 17 protected sample/new/previous fixture Markdown hashes and the visual fixture's prepared
pin metadata stayed unchanged. The artifact retains failed diagnostic logs, the complete passing
logs, build/final source manifests, source ZIP and a diff against the heading-links checkpoint.
Only documentation changed after the tested build manifest. Source, packaged executable hashes
and the checks are summarized in `verification.json`. No public retrieval or performance score
is claimed for this feature.
