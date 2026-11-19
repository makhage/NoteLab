# Native workflow validation

This is the historical editing/recovery checkpoint. The [passage checkpoint](passage-checkpoint.md)
records subsequent evidence changes; the newer [navigation checkpoint](navigation-checkpoint.md)
records the latest bundle, inline file paths, sidebar layout and large-note-list verification.

16 November 2026 UTC (15 November local time). The user resumed implementation. Computer Use now
successfully accesses Note Lab; no permission bypass or alternative UI automation was used.

## Tested build

`artifacts/desktop-ui-20261116T002631Z/quit-fix/Note Lab.app`

This is an ad-hoc signed debug Apple Silicon build for local use. Open this bundle to try the
current candidate. The earlier bundles are historical checkpoints. The default sample folder
still uses the compile-time project path, so this is not a portable or notarized distribution.
All interactive writes used `.test-work/ui-20261116T001050Z`, copied from the six original sample
notes. No personal notebook was opened. The test app was closed cleanly after verification.

## Actual-window observations

| Workflow | Result |
| --- | --- |
| Folder opening, read layout, note browsing | Passed through the native folder picker |
| Cmd+N, name + Return, immediate typing | Passed after fixing focus-loss submission and editor focus |
| Unicode paste, Cmd+S, autosave, reopen | Passed; exact UTF-8 bytes checked on disk |
| Cmd+K, search text, Return | Passed after fixing submission |
| Rendered wiki link, source evidence link, local map node | Navigated to the expected note |
| Incoming/outgoing context | Correct source excerpts and updated links observed |
| Focus shortcut and narrow windows | Editor remained usable; Connections hides below its width threshold |
| Fixed-graph evidence and copy | Six copied passages and line ranges exactly matched source files |
| Read-only file save | Visible failure, original file preserved, local buffer retained |
| External edit while local buffer dirty | Visible conflict, both versions retained |
| Cmd+Q with conflict | Save-or-keep-drafts dialog appeared after native Quit fix |
| Save and close with unresolved conflict | Window stayed open with a useful message |
| Keep recovery drafts and close, reopen | Latest text restored, including writing added after the earlier failed save |
| Save recovery as new note | Saved exact text to a separate file; external version unchanged |
| Clean Cmd+Q | App exit observed through the running-app inventory |

The initial candidate failed the two Return actions and bypassed close protection on Cmd+Q.
These were fixed and repeated successfully. The quit fix changes the standard Mac menu's
termination action to a window-close request; this lets the existing editor guard cancel closing.
An exit callback separately attempts durable drafts for normal system termination. Its controller
regression checks pending lock contention and preservation of the external version. Dock Quit and
OS logout were not exercised through the native UI. Force-kill, power loss and missing storage
are not covered by the normal-exit guarantee.

The final Rust suite contains 45 tests: 23 library/controller cases and 22 integration cases.
Both real MCP process flows (2025-11-25 initialize and 2026-07-28 discovery) are checked separately.
Logs, a source archive, binary hashes and exact disk assertions accompany this checkpoint.

## Refresh measurement

Release-core profiling used the same generated files for full rebuild and unchanged refresh.
Each size had six alternating paired measurements, warmed first, with sizes run sequentially.
Each note had four passages and two explicit outgoing links. The changed-note observation also
matched a fresh rebuild's graph revision and fixed-policy evidence. Results are in
`artifacts/refresh-20261116T001050Z/profile-summary.json`.

| Notes | Full rebuild median | Unchanged refresh median | Reduction |
| ---: | ---: | ---: | ---: |
| 1,000 | 135.75 ms | 58.60 ms | 56.8% |
| 5,000 | 400.35 ms | 175.74 ms | 56.1% |
| 10,000 | 840.48 ms | 369.01 ms | 56.1% |

These are local synthetic timings on the mounted APFS lab image, with warm caches. They measure
refresh cost only, excluding UI/MCP end-to-end latency and snapshot destruction. A changed input
still rebuilds the complete graph/index. Two accidentally overlapping 5k/10k diagnostic runs were
retained with an exclusion record and are not used in this table. No comparison with other apps or
claim about retrieval quality follows from these measurements.

## Remaining work

- Fixed retrieval can spend slots on heading-only passages. Evaluate a small ranking improvement
  against evidence recall and context cost before changing the default. No new POMDP/PPR/DRIFT
  advantage was measured, and no generated-answer evaluation was performed.
- Note list titles can duplicate after a recovery copy retains its original Markdown heading;
  paths are visible on hover and in search, but clearer inline disambiguation would help.
- At short window heights with recovery drafts, the sidebar's decorative footer caption can clip.
  The open-folder and recovery actions remained available. Backlink keyboard/screen-reader
  coverage, map pan/zoom and full accessibility conformance need further evaluation.
- Rich Markdown, pins, rename/move UI, history browsing, portable packaging, persistent incremental
  indexing and large-list virtualization remain later milestones. The current complete product
  goal is still active; this record verifies a local editing/recovery milestone.
