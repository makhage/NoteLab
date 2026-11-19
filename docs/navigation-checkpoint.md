# Desktop navigation at larger notebook sizes

16 November 2026 UTC. The previous checkpoint added MCP section navigation; this one improves
the native writing app. Latest locally verified Apple Silicon debug bundle:

`artifacts/navigation-20261116T011650Z/Note Lab.app`

It is ad-hoc signed and still depends on the project's sample folder at its build path. It is
not a portable installer or notarized release. Earlier bundles were retained unchanged.

## Changes

Each sidebar note is a fixed-height two-line button: its title followed by its relative file
path. Identical Markdown headings no longer require hovering to identify their files. Each line
truncates independently with an ellipsis; a tooltip and the accessible button name retain the
complete title/path. The active state and unsaved marker remain available. The existing colors
and typography are retained.

The sidebar uses egui's visible-row rendering with a small overscan, rather than building a
widget for every note each frame. Rows have note-based widget IDs. Selecting a note through
search, a document link or recovery requests a minimal scroll to its row. Ordinary refreshes
do not repeatedly pull the scroll position back to the selected note.

The sidebar reserves the actual footer contents before laying out its scroll area. Open folder,
recovery drafts and the footer caption remain separate from the scrolling notes, including at
the minimum supported window size. The longer path/title text does not change row height.

Connections now shows incoming/outgoing totals and pages of at most 20 connections per direction,
with Previous/Next controls and an explicit range. Nothing is silently dropped from the list.
Changing notes or applying a changed snapshot resets the pages; an unchanged refresh preserves
them. Resolved source/destination links show their file paths, matching sidebar disambiguation.
This bounds ordinary connection-card rendering; it does not add a new adjacency index. The graph
still scans its connection vector when obtaining a note's neighbors. Ambiguous candidate lists
retain their existing behavior.

## Actual native verification

All UI actions and screenshots used CUA. The isolated notebook
`.test-work/navigation-20261116T011650Z` contains 10,000 original synthetic notes: an index, two
`Daily` headings in different folders, a deliberately long title, and 9,996 archive entries.
The index has 9,998 incoming explicit links. A separate original recovery fixture exercises the
footer and recovery dialog; no personal notebook was opened.

| Check | Observed outcome |
| --- | --- |
| Open 10,000-note notebook | Loaded through the native folder picker; note and backlink totals displayed |
| Duplicate title selection | `01 Work/Daily.md` opened its work content; `02 Home/Daily.md` opened its distinct home content |
| Long title/path | Both lines stayed within one row and truncated independently |
| Visible-row rendering | Roughly ten sidebar row widgets at the wide size and five at the narrow size, rather than 10,000 |
| Search for `09995`, Return | Opened `Archive/Entry 09995.md` and revealed the final rows in the sidebar |
| Follow return link | Opened the index and revealed the first rows again |
| Scroll and select | Scrolled to entries 00025–00029; selecting 00026 opened exactly that note |
| Backlink pagination | Next displayed 21–40 of 9998; Previous restored 1–20, with the expected source paths |
| Minimum window size | Folder button, recovery link and footer caption all remained visible; Connections hid at the existing width threshold |
| Recovery link | Opened the correct draft; Keep drafts for later closed it and retained the copy |
| Return to sample notebook | Folder picker restored the six original notes; left the new app open on Welcome in Map mode |

The fixture manifest was frozen before native testing. All 10,000 Markdown hashes and all six
sample-note hashes were unchanged afterward; the recovery fixture remains intact. No editor
writes were performed during this navigation check.

The complete existing Rust suite passes 57 tests, covering storage, retrieval, editing/recovery
controllers and MCP sections. Both real MCP protocol checks pass. Native and MCP binaries build;
the packaged app passes strict codesign verification. Source snapshot, diff, logs, fixture hashes,
bundle/executable hashes and verification notes are retained in this artifact directory.
The new navigation behavior was verified in the actual window; the 57 tests alone do not prove it.

## Measurement and coverage limits

This is a native workflow check at a specific synthetic size, not a comparative frame-rate,
startup-time, memory or whole-app performance benchmark. It does not establish superiority over
another app. A test-client bootstrap attempt timed out at 15 seconds while compilation was also
running; its process was closed and no identity ledger had completed. After compilation, an
isolated retry with a 120-second diagnostic timeout completed setup in 6.63 seconds. That setup
includes multiple operations and is not a native launch timing. Ordinary protocol checks retain
their 15-second default. A transient native-control pipe failure recovered through normal CUA
app discovery, without alternate UI automation.

Search/Return, mouse row selection, link navigation, page controls and narrow layout were checked.
A full screen-reader/keyboard-navigation audit, every connection page, arbitrary display scaling
and maximum-size note bodies were not covered. An AX click followed by Tab/Return activated the
toolbar search, so it was not counted as a successful keyboard-only sidebar navigation check.

Periodic content refresh still briefly sets a shared busy state and disables Open folder; one
folder action needed retrying after refresh. Background scanning, persistent incremental indexing,
portable packaging, richer Markdown, pins and file/history management remain open product work.
Fixed graph retrieval and all MCP bounds remain unchanged; no POMDP/DRIFT/PageRank quality claim
or public benchmark rerun is part of this checkpoint. The full product goal remains active.
