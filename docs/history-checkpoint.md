# Saved note history

## Interface plan and review

Use the existing writing palette: paper #F6F8FC, navigation #E8EDF5, ink #192C43,
secondary #617287, action #3859C7 and selection #DDE6FF. Keep the bundled proportional
sans for controls (14 px) and the History heading (24 px); use monospace only for the
exact saved Markdown preview. Align text left and keep the dialog within the viewport.

```
Note path                       [History…] [Write] [Read] [Graph] [Save]

Saved history
Notebook / note path
Previous contents kept before Note Lab saved a change.
[Kept 2 h ago · 450 bytes]       [Previous copies] [Next copies]
[Kept 1 d ago · 380 bytes]

Saved Markdown                  Portion 1 of 2  [Previous] [Next]
+-----------------------------------------------------------+
| Exact saved contents in a bounded, scrollable preview      |
+-----------------------------------------------------------+
[Restore this version] [Create a new note from version…] [Close]
```

Review: this is a writing recovery surface, not a metrics panel. The content preview is
primary. Copy retention time and size distinguish rows without presenting hashes as names.
The modal scrolls at small sizes, the version list is paginated, and long text previews are
paged by UTF-8-safe boundaries. Restore uses the full selected version. Current unsaved
writing stays in place; copying to a new note remains available. The existing revision-checked
save pipeline also retains the current disk contents before restoration.

## Implemented storage and controller boundaries

- Existing content-addressed history files remain unchanged; no format migration or pruning.
- List metadata for one validated note ID; read only the selected version's content.
- Bound directory scans, per-note entries and selected file size; reject symlinks and invalid paths.
- Verify a selected copy's content hash on preview and again when restoring.
- Restore requires the current note revision captured when history opened, and a clean editor.
- Keep newer typing submitted while restoration runs; preserve current note bytes in history.
- Perform filesystem reads and writes in workers. Stale or dismissed preview results cannot
  reopen a dialog or change the selected note. History review suspends canonical autosave of
  editor text, while refresh can still detect external changes.
- Test behavior headlessly; use a brief native screenshot for the finished interface.

## Data and UI details

History remains a set of distinct content copies under the existing note identity and content
hash. It is not a save-event log: identical prior contents are retained once. Row times use the
copy's filesystem modification time, so copying or editing archive files can alter their apparent
age. An integrity check verifies the content before preview and restoration; timestamps are not
used as proof of integrity. The archive is neither pruned nor rewritten by this feature.

Listing scans at most 100,000 archive directory entries and accepts at most 2,048 versions for
one note, returning an error rather than a partial result beyond those limits. The UI displays
eight metadata rows per page. A selected copy is capped at 2 MiB and its preview shows portions
of about 16 KiB at UTF-8 boundaries. Restore and create-new-note use the complete saved text.
The preview is read-only. Note paths are shown separately above the editor's actions so the new
History button remains reachable at the minimum window width.

The initial minimum-window input test found the preview could push actions out of the visible
scroll area. The corrected modal reserves a fixed action footer and scrolls only its body.
The tests exercise the actual History, copy selection, restore and create buttons at 760×520.

Restore is available only when the editor is clean, unconflicted and still based on the revision
captured when history opened. The worker then re-reads and verifies the chosen copy and uses the
normal revision-checked save; the replaced bytes are retained in history. An external edit is a
conflict, not permission to refresh the precondition and retry. New typing that arrives after a
restore starts remains in the editor as unsaved writing over the restored base. A copy-to-new-note
operation does not remove or acknowledge the original buffer's recovery drafts.

The new library APIs can read retained copies for a removed note, but the desktop entry point is
the currently open note. A removed file cannot be restored in place; its contents can be copied
to a new note when that note's history is open. There is no deleted-note browser, visual diff,
event timeline, history pruning, MCP history tool or multi-file restore in this checkpoint.
The existing narrow filesystem race with programs that ignore the advisory lock remains.

## Verification

Artifacts: `artifacts/history-20261116T050014Z`.

Eleven new tests cover exact UTF-8 restoration, retained replaced bytes, stable identity,
deduplication, stale/deleted notes, corrupt/oversized copies, invalid paths, symlinks, replaced
roots and exact-content renames; real egui input and controller checks cover minimum-window
preview/restore, paused autosave during review, copy-to-new-note with dirty writing, newer input
during restore, external conflicts, dismissed/stale requests and lossless UTF-8 preview paging.
The final release suite passed 110 tests (62 library/controller/input, 27 core, four graph
preferences, five history, seven outline and five startup), with one opt-in graph profile ignored.
Formatting, both release binaries, both MCP protocol flows and strict deep codesign passed.
No dependencies, lockfile, retrieval policy or MCP tool definitions changed.

The separately packaged `Note Lab.app` was launched with an original two-note fixture and three
prepared retained copies. Native interaction was limited to opening History and selecting a copy.
One CUA screenshot confirmed readable copy rows, selection emphasis, the saved Markdown preview
and the complete fixed action footer. The preview's last line was below the inner scroll region;
the footer remained visible. This is appearance verification at the default window size, not a
native restore/keyboard/VoiceOver audit. The 760×520 interaction checks and restore/copy/failure
behavior ran headlessly. The screenshot remains in the conversation tool output.

The new app remains open on that preview. Canonical fixture notes and retained copies were not
changed by the native review; earlier running apps and bundles were kept intact. Source snapshot,
diff, hashes, fixture manifest and verification logs are retained with this checkpoint.
The full app goal remains active; richer Markdown/file organization and native accessibility are
still open, and public POMDP/DRIFT/PageRank reruns remain deferred.
