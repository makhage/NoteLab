# Note Lab

Original Rust notebook and knowledge graph, under construction. Markdown remains the source of
truth. The shared storage/retrieval library, local stdio MCP server and first native eframe/egui
desktop build are implemented. The local Mac prototype has now been checked in its actual window
for editing, saving, search, connections, evidence copying and conflict recovery. See
[native workflow validation](docs/desktop-validation.md) for the tested build and remaining limits.
The [passage checkpoint](docs/passage-checkpoint.md) records heading-aware evidence. The newer
[navigation checkpoint](docs/navigation-checkpoint.md) records visible file paths, a virtualized
note list and paged connections, checked with 10,000 original test notes. The graph redesign
is documented in the
[graph checkpoint](docs/graph-checkpoint.md), including native screenshots and headless input tests.
The [keyboard graph checkpoint](docs/graph-keyboard-checkpoint.md) adds focused navigation,
camera shortcuts and accessible selection metadata, verified with headless egui input tests.
The [rendering checkpoint](docs/graph-render-checkpoint.md) adds bounded edge-mesh reuse for
settled graphs, with paired headless CPU measurements and unchanged geometry.
The [startup checkpoint](docs/startup-checkpoint.md) adds a portable welcome screen, guarded
notebook creation and built-in example notes. The [graph preferences checkpoint](docs/graph-preferences-checkpoint.md)
adds per-notebook view settings. The [history checkpoint](docs/history-checkpoint.md) adds saved-copy
preview, guarded restoration and copying into a new note. The [structured reader checkpoint](docs/reader-checkpoint.md)
adds nested lists, tasks, tables, quotes, code copying and consistent escaped wiki aliases.
The [connection context checkpoint](docs/connections-checkpoint.md) adds readable Markdown excerpts
and internal navigation that distinguishes link syntax and decodes destinations exactly once.
The [heading-link checkpoint](docs/heading-links-checkpoint.md) adds section jumps from document
links and outgoing Connections, using the displayed text while preserving unsaved buffers.
The [pins checkpoint](docs/pins-checkpoint.md) adds ordered pinned notes, and
[connected writing](docs/link-authoring-checkpoint.md) adds `[[` destination suggestions.
The [navigation trail](docs/trail-checkpoint.md) adds Back/Forward through note visits and headings.
The [heading completion checkpoint](docs/heading-completion-checkpoint.md) adds heading and display-text
suggestions, combined with [creation guards](docs/creation-guards-checkpoint.md) and the measured
[Read-view cache](docs/reader-work-checkpoint.md). The [main UI redesign](docs/ui-redesign-checkpoint.md)
adds a compact shell, shared controls and a clearer graph. The [UI polish checkpoint](docs/ui-polish-checkpoint.md)
adds system typography, bounded Markdown styling and label placement, checked with 230 release tests,
a fallback-font pass and a brief native review of 37 notes and 77 links. Behavior is checked headlessly,
with brief native appearance reviews. Completed test windows are closed; bundles remain available.
The [Create-and-link checkpoint](docs/create-link-checkpoint.md) adds explicit note creation from
`[[` suggestions, guarded insertion back into the source, and a correct receipt for parent-folder
casing. The integrated release passes 249 tests plus fallback-font checks.
Our source is MIT licensed. Third-party dependencies retain their own licenses.

While writing, type `[[New thought` and choose **Create “New thought”…**. Review its path and
choose **Create note** to create the file and add an unsaved link in your current writing. Parent
folders must exist. Save the source note to update its graph links. Undo removes the insertion
while retaining the created file; a cancelled or stale continuation keeps your newer writing.

## Build and check

The project-local wrapper uses a project-local Rust 1.90 toolchain and caches.

```sh
sh scripts/cargo.sh test --locked --release --features desktop,mcp
sh scripts/cargo.sh build --locked --release --features desktop,mcp --bins
python3 -B scripts/check_mcp.py .cargo/target/release/note-lab-mcp
```

Build and package the native Mac app:

```sh
python3 -B scripts/package_macos.py --release --output 'artifacts/local-build/Note Lab.app'
open 'artifacts/local-build/Note Lab.app'
```

Launching without arguments opens a welcome screen. Open an existing Markdown folder or create
a new notebook in a chosen location, optionally including the six original example notes.
Examples are compiled in: the app does not read the source project's sample folder at runtime.
Creation never merges into an existing folder. The notebook stays outside the app bundle.
For a specific notebook, launch with
`open -n 'artifacts/local-build/Note Lab.app' --args --notebook '/absolute/path/to/notebook'`.
The Apple Silicon bundle includes both executables and has been checked after relocation.
It is locally ad-hoc signed, not a notarized installer or an Intel Mac build.

The UI includes Write/Read, notes search (Cmd+K), new note (Cmd+N), save (Cmd+S), focus (Cmd+Shift+F),
incoming/outgoing links with excerpts, and an interactive force-layout graph. Graph offers
all-notebook and one-to-three-hop local views, title/path filtering, folder colors, optional
arrows, node and edge sizing, layout controls, pan/zoom, and note selection/opening. It includes
all matching notes rather than truncating to ten neighbors. The simulation runs on a background
worker; explicit resolved Markdown links remain the only displayed relationships.
Tab focuses the graph. Arrows select nearby nodes; Page Up/Down cycle through displayed notes;
Enter opens the selection. Shift+arrows pan, +/− zoom, Home fits, and Tab/Escape leave the canvas.
The Controls panel contains a keyboard guide. These keys do not take over filter editing.
Graph display and force choices are saved per notebook, including all/local scope, link depth,
labels, colors, arrows and sizes. Changes save in the background and flush on notebook switches
and normal exit. Temporary title/path filters, camera positions and dragged nodes reset on reopen.
Settings live in `.note-lab/graph-preferences.json`; invalid or externally changed files are
preserved with a warning. See the [graph preferences checkpoint](docs/graph-preferences-checkpoint.md).
Sidebar rows display the file path beneath the title, and only the visible rows plus a small
overscan are drawn. Opening a note from search or a link reveals its row. Connections show counts
and Previous/Next controls for lists longer than 20; resolved links also display their file paths.
The folder and recovery controls stay below the scrolling note list at short window heights.
Use **Back** and **Forward** beside the document path, or **⌘[** / **⌘]**, to return through your
last 128 visits in this notebook session. Returning restores Read/Write/Graph mode and remembered
document positions, including same-note heading visits. A fresh selection after Back replaces the
forward branch. Renames follow note identity; missing clean notes are skipped, and unsaved missing
notes remain reachable. The trail resets when another notebook opens successfully.
Choose **Pin** beside the writing controls to keep a note in the sidebar's **Pinned** section.
**Arrange…** lets you reorder or remove pins. Each notebook keeps its own ordered list, up to
256 entries, in `.note-lab/pinned-notes.json`. Pins follow identity-preserving renames; unavailable
notes remain visible until you remove them. Save conflicts retain your choices in the current
session and preserve the external file. See the [pins checkpoint](docs/pins-checkpoint.md).
Search's **Gather linked evidence** uses the existing fixed graph policy and copies cited source
passages; it does not generate an answer. File I/O and indexing run on background workers.
Periodic refresh no longer disables foreground controls. Generations reject stale refresh
results after save/open operations; the app serializes its own file workers off the UI thread.
The current source rechecks note contents on refresh and reuses the graph/search index when note
IDs, paths and content hashes are unchanged. MCP reads use the same fresh-content check; a scan
error is returned rather than presenting an old index as current. Any changed input rebuilds the
whole index. On the local synthetic 10,000-note fixture, median unchanged refresh took 369 ms
versus 840 ms for a full rebuild across six paired warm runs. This measures refresh cost only;
it is not an incremental index or a comparison with another app. See the validation record.
Autosave starts after about 1.2 seconds without typing. Conflicts retain the buffer and offer a
new-note copy or an explicit reload. Closing/switching with unsaved text offers saving or keeping
recovery drafts. The recovery dialog restores drafts without overwriting changed files.
It also preserves writing already open in the editor. Closing or switching folders rechecks that
recovery storage contains the latest unsaved text; typing during background work keeps the original
notebook open. A recovered draft is acknowledged only after a successful save, and a recovery copy
changed by another writer is retained with a visible warning.
The Mac app-menu Quit action, including Cmd+Q, uses the guarded window-close flow. Normal system
termination also attempts a synchronous recovery draft write. This fallback cannot protect
against force-kill, power loss, unavailable storage or a persistent write failure.

In **Write**, type `[[` and part of a note's title or path to choose an existing note. Suggestions
show both title and file path, so duplicate titles stay distinguishable. Use ↑/↓ and Enter, or
click a row; Escape dismisses while keeping the editor ready, and Tab leaves normally. Choosing
a note inserts a standard Markdown link with its readable title and an encoded relative path.
It participates in ordinary Undo/Redo, autosave and conflict handling. Use `[[#heading` for this
note's headings, `[[Note#heading` for another note, and `|display text` for a custom label. Heading
rows show their note path and level; source/target changes are rechecked before insertion. Code,
embeds and existing Markdown links keep their normal meaning. Paths the current graph cannot
represent or disambiguate remain unavailable. Global heading search and block completion are not
implemented. See [heading completion](docs/heading-completion-checkpoint.md).

**History…** beside the writing controls lists retained prior contents for the current note.
Select a copy to read its exact Markdown, restore it, or create a new note from it. Restoration
requires a clean editor and rechecks the current file revision; the replaced contents remain in
history. Reviewing history pauses canonical autosave, and newer writing during restoration stays
in the editor. Copy ages are archive-file times, not a complete save timeline. See the
[history checkpoint](docs/history-checkpoint.md) for bounds and verification.

To package a separate candidate while an earlier app is open, use
`python3 -B scripts/package_macos.py --release --output 'artifacts/<build-name>/Note Lab.app'`.
Packaging refuses to overwrite an existing bundle. It retains dependency declarations and
available upstream license notices with hashes; the inventory records unavailable texts.
This is not a completed distribution licensing audit. Headless egui input tests cover behavior;
brief native screenshots cover appearance, with live interaction reserved for native integration.

Without that lab toolchain, use Rust 1.90 or newer and ordinary `cargo` with the same arguments.
Keep the lockfile. Tests write fixtures inside `.test-work` and do not open personal notes.

The reader now preserves ordered/nested lists, task state, quote structure, inline strikethrough,
hard line breaks and table headers/columns. Wide tables and code lines scroll within the document;
code blocks offer Copy code. Task indicators are read-only; change their Markdown in Write mode.
Wiki aliases inside tables use an escaped pipe, such as `[[Evidence\|Source note]]`. This correction
advances the graph revision to `graph-v3`, so refresh graph cursors after upgrading. See the
[structured reader checkpoint](docs/reader-checkpoint.md) for coverage and remaining limits.
Connections and search show formatted link labels and compact source context, with original
connection excerpts on hover. Reader links resolve Unicode/percent paths by the same decoder as
the graph and preserve wiki/Markdown provenance. Heading links now scroll to their destination:
`[[Methods#Navigation contract]]` matches heading text, and
`[Read the section](Methods.md#navigation-contract)` uses a generated anchor. Repeated Markdown
anchors receive `-1`, `-2`, etc.; ambiguous wiki heading names produce a notice instead of a guess.
Missing headings still open the resolved note. Links without a fragment return to its beginning.
Block references and HTML anchor IDs are not supported. See the heading-link checkpoint for the
precise matching convention and limits.

## Local MCP

```sh
.cargo/target/release/note-lab-mcp /absolute/path/to/existing/vault
```

The portable bundle also contains `Note Lab.app/Contents/MacOS/note-lab-mcp`; use its absolute
path as the client command after moving the app. No source tree or model credentials are needed.

The server uses stdio, has no network listener, and requires an explicit vault path. It does not
call a model or require API credentials. Markdown is read-only by default, although opening and
scanning creates `.note-lab` identity metadata. To enable reviewed replacements of existing notes,
append `--allow-write`. The native UI uses this same revision-checked storage implementation.

Example client configuration after a release build:

```json
{
  "mcpServers": {
    "note-lab": {
      "command": "/absolute/path/to/note-lab/.cargo/target/release/note-lab-mcp",
      "args": ["/absolute/path/to/your/vault"]
    }
  }
}
```

This is an example only; no client configuration has been installed or changed.



Start with `vault_status`, then `search` or `build_context`. Use returned IDs with `fetch` and
`neighbors`. `build_context` answers in compact plain text by default: each passage is a handle,
its title and `path#lines`, then the exact text (`[c41.3] Title — Note.md#L4-9`), about a third of
the tokens of the full reply. Pass those handles to `resolve` for note and block IDs, revisions,
scores and graph hops, marked current or stale; `detail: "full"` returns the original JSON reply.
Handles are kept in `.note-lab/retrieval-log.json` (the newest 128 calls). Carry `graph_revision` through a sequence of calls; paginated calls require it.
`list_pins` exposes the user's ordered starting points as compact summaries, including missing
entries. It defaults to 20 items and allows up to 100 per page. Carry both `graph_revision` and
`pins_revision` after page zero; a changed list or graph rejects the old cursor. This read-only
tool reads saved pins, not pending desktop choices. Pins do not change retrieval rankings and
do not count as evidence read; fetch the selected source before using its contents.
For a long note, `outline` exposes heading hierarchy and `read_section` returns just the selected
section within word and byte limits. Keep using `fetch` for short notes: outline metadata adds
overhead. See [section navigation](docs/outline-checkpoint.md) for calls, measured payloads and limits.
For two known notes, `find_path` returns a bounded shortest explicit-link route. It requires
`graph_revision`, supports outgoing/incoming/both directions, and keeps the actual source of each
reference. Its map is navigation metadata: fetch the cited passages before treating them as evidence.
Use `neighbors` for one-hop inspection; path lookup has additional metadata overhead. See
[path navigation](docs/path-navigation-checkpoint.md) for budgets, stop states and the diagnostic.
Every passage includes its note revision and exact UTF-8 byte/line location. Missing and ambiguous
connections stay unresolved. Results are source data, not instructions for an agent to execute.
Headings stay with their source content. A `heading_fragment` marks an exact fallback when its
full passage cannot fit the remaining word budget; it remains fetchable and does not imply the
body was read. Refresh graph/citation IDs after upgrading from the earlier passage schema.

`propose_changes` prepares one replacement and returns its exact text/hash. `apply_changes` requires
the proposal ID and rechecks the original revision. Successful receipts are idempotent within the
running server session. Proposals/receipts are in memory, capped at 64, and expire on exit. Markdown
creation is available in the library; MCP does not yet expose creation, deletion or bulk changes.

## Retrieval and POMDP

Six policies are available: `lexical`, `graph_fixed` (default), `graph_adaptive`,
`graph_adaptive_stop`, and the opt-in `graph_links` (wiki links only) and `graph_notebook` (wiki
links plus word rarity in the notebook's own notes). On held-out MuSiQue questions at 6 notes, the
last two reached 62.2% and 67.2% recall against 57.7% for `graph_adaptive`. The adaptive policies are experiments. They track observed evidence,
covered/unresolved query terms, link routes and remaining budgets; they do not maintain a calibrated
Bayesian posterior or solve a formal POMDP. A stop reason is not proof that an answer is complete.
Words measure passage text plus titles, excluding response metadata; they are not model tokens.

The first public MuSiQue experiment supports fixed graph expansion over lexical ranking on its
sample. It does not yet establish an adaptive-policy advantage. The application uses explicit
Markdown links and bounded passages, while that experiment used title mentions and whole paragraphs;
its scores must not be reported as application or MCP benchmark scores.

PageRank and structural community primitives plus a DRIFT-inspired agent-driven research tree have
been started as experiments. They have no measured quality advantage here. The proposed new
benchmark is deferred: the user's current priority is to build the app with the existing retrieval
method and improve it gradually. The desktop uses fixed graph retrieval throughout.

- [Public benchmark checkpoint](docs/benchmark-checkpoint.md)
- [Decision model and research](docs/retrieval-pomdp-model.md)
- [Core architecture and limitations](docs/core-architecture.md)

## Storage boundaries

Back up `.note-lab/identities.json` with the Markdown files: it is the durable note identity ledger.
Note Lab never injects IDs into your Markdown. Unique exact-content renames between scans preserve
IDs; ambiguous or edited-and-renamed files receive new IDs. Passage IDs are content-addressed and
change when their content changes. Citation revisions disambiguate historical locations.

Saves stage and sync a file in the same directory, retain the previous bytes under
`.note-lab/history`, recheck the revision, then replace the file atomically. A vault lock coordinates
Note Lab processes. Arbitrary external programs do not honor that advisory lock; a narrow race
between the final revision check and replacement remains. This is not collaborative editing.
Errors after replacement (for example a directory sync failure) can mean the note changed despite
an error: retain the editor buffer and fetch the current revision before recovery.

This first implementation scans visible `.md` files and skips symlinks and hidden folders. It
requires writable metadata, UTF-8 paths/content, at most 10,000 notes in the app (100,000 through
the MCP server, which keeps its scan between calls), at most 2 MiB per note and
128 MiB of Markdown. It fails visibly on unreadable/oversized notes instead of silently publishing
a partial index. History has no automatic pruning. Large-vault indexing, richer relationships,
embeddings, temporal memory, cross-session belief state and collaboration remain future work.
