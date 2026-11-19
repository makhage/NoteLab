# First native desktop build

**Latest status, 16 November 2026 UTC:** Computer Use access is working. The later build has
completed the native editing, search, evidence, graph and conflict-recovery workflow checks.
See [native workflow validation](desktop-validation.md). The approval gate and unverified-build
statements below are historical checkpoints, not the current state.

15 November 2026. The user asked to stop expanding the research effort and build the app with the
current retrieval method, then improve it slowly. Fixed graph retrieval remains the default.

## Implemented and built

- Native Rust eframe/egui, wgpu/Metal, with AccessKit enabled. No Electron or JavaScript UI.
- Note navigation, new Markdown notes, Write/Read modes, headings/emphasis/lists/code/link preview.
- Search by title/path or BM25 passage hits; a fixed-graph evidence collector with cited copying.
- Incoming/outgoing link excerpts and a local clickable graph centered on the current note, capped
  at ten displayed neighbors with pan/zoom. The connections list retains all edges.
- Background file/index work; text buffers survive navigation and typing during a pending save.
- Revision checks, prior-content history, staged writes, autosave, explicit external-change
  conflicts, copy-as-new-note recovery and separate recovery drafts.
- Close/folder-switch handling offers saving or keeping drafts; failures keep the editor open.
- Packaged local Apple Silicon bundle at `artifacts/Note Lab.app`, ad-hoc signed. This is a debug
  build for local validation, not a notarized distribution or portable installer.

Implementation: `src/desktop.rs`, `src/desktop_views.rs`, `src/editing.rs`, and the shared storage core.

## Evidence and current gate

`cargo check --locked --features desktop --bin note-lab` and the native debug build succeeded.
27 Rust tests passed: 19 core integration checks, four editor-state checks, four graph primitive
checks. The actual MCP process passed the 2025-11-25 initialization and 2026-07-28 discovery flows,
including the existing retrieval/write tests, compact context output and a minimal research-session
roundtrip. This is not a comprehensive evaluation of the experimental research workflow.

The app was launched with an isolated copy of the original six sample notes:
`.test-work/desktop-20261115T233958Z/Note Lab demo`. A process check confirmed the executable running.
That is not proof that its visual layout or interactive workflow is correct.

Computer use returned **"Computer Use was not approved to use Note Lab"** when selecting the app
by its bundle path. No native window, screenshot or click flow was inspected. The user was asked
to enable Note Lab in computer-use app permissions. Do not work around this gate with AppleScript,
screen capture, accessibility automation or another application. The app is concrete and reviewable,
but visual acceptance remains open.

After access is enabled, check the actual app: opening/read layout; writing and save/reopen UTF-8;
new note; search; link/backlink navigation; map navigation; focus; collected evidence; an external
edit conflict; recovery draft close/reopen; narrow layout; and keyboard operation. Fix any observed
issues before calling the desktop workflow verified.

## Limits and next work

Markdown rendering is a deliberate subset, not full rich editing. Ordered list
numbering, nested list layout, images, full tables and anchor scrolling need further work. The
identity ledger remains important durable metadata. Arbitrary external writers do not obey the
advisory lock, so the documented final-check/replacement race remains.

Disk snapshots are rebuilt in workers; a persistent incremental index and virtualization for very
large note lists are pending. No UI latency, memory, accessibility conformance or superiority claim
has been established. The bundle currently locates its sample vault using the build-time project
path. Pins, rename/move UI, history browsing, semantic embeddings and a full global graph are not
delivered by this first desktop build.

The shared PageRank/community primitives and agent-driven research tools are experimental. No fresh
500-pair benchmark was run and no DRIFT/PPR quality score exists. Do not resume that experiment in
place of completing the app workflow. The earlier frozen MuSiQue results remain unchanged.

## Save and recovery follow-up

The next revision fixes data-preservation problems found during source review while native window
access remains pending:

- Opening another folder cannot clear writing entered while its snapshot was loading.
- Keeping drafts before closing or switching records the exact text and base revision submitted to
  storage. The controller rechecks all dirty buffers after the write, and again after loading a new
  folder. Newer typing keeps the original notebook open.
- A successful "Keep recovery drafts and close" does not queue an idle canonical autosave or accept
  another frame of editor input after deciding to close.
- Recovering an older draft cannot replace dirty writing or a buffer involved in pending work.
  Saving the draft as a separate note remains available.
- A recovered draft retains its original content fingerprint. Editing it and saving successfully
  acknowledges that original copy; cleanup failures retain the copy and show a warning. A failed
  canonical save preserves both the original recovery copy and the newly submitted writing.
- Creating a new note from a recovered version preserves typing entered after submission.

Ten desktop controller regressions pass with real files in isolated temporary notebooks. The
earlier full `--features desktop,mcp` run passed 36 tests (27 existing and nine new); the final
targeted rerun passes all ten desktop cases, including the added idle-autosave regression. Logs
and the source diff are under `artifacts/desktop-recovery-20261115T235544Z`. These tests exercise
the controller and storage, not the native window or visual layout. The Computer Use approval
gate remains unresolved. Fixed graph retrieval stays the product default.

Both debug binaries built successfully after the final changes. The MCP process again passed
2025-11-25 initialization and 2026-07-28 discovery checks. A separate arm64 candidate is packaged at
`artifacts/desktop-recovery-20261115T235544Z/Note Lab.app`; its ad-hoc signature verifies. This
candidate was not launched. The earlier demo bundle remains unchanged and its process was observed
running during this follow-up. Source hashes, source archive, build/test logs and candidate binary
are retained together in that artifact directory.

## Pause checkpoint: index reuse in source

The user requested pausing at a clean checkpoint. Current source adds a full-content refresh check
that avoids reparsing Markdown and rebuilding the graph/search index when IDs, paths and content
hashes are unchanged. Desktop refresh retains the same snapshot and search state. MCP reads share
an immutable snapshot but validate current content before each call and return errors on failed
scans. Any changed input still rebuilds the whole index. Exact-content renames also refresh the
editor path/title while preserving dirty writing.

The complete Rust suite passes 42 tests, including unchanged-index reuse, edits with unchanged size
and modification time, identity metadata changes/failures, link ambiguity after file changes,
equivalence to a full rebuild across all retrieval policies, and renamed dirty buffers. Verification
and source are retained in `artifacts/pause-20261116T000318Z`. This source change has not been
performance-profiled or included in a new packaged app. The recovery candidate remains the latest
package. Performance measurement, packaging and actual-window testing wait for an explicit resume.
