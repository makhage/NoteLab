# Integration checkpoint — 16 November 2026 (Claude, after the Codex handoff)

The candidate is `artifacts/integrated-20261116T2305Z/Note Lab.app`. Its base is the 249-test Create-and-link checkpoint, plus the unreleased capacity guard Codex handed over and Claude's UI passes 3–8.

## What changed for users

- **Dialogs and first-run.** Every dialog shares one design: header and close button, roomy fields, right-aligned actions with the main action in blue. The welcome screen is a centred card with two clear choices. Search results are compact rows; Up/Down choose and Return opens the highlighted one.
- **Sidebar.** All notes form a folder outline: folders first and closed by default, each with a count. The open note's folder opens automatically, and a header button collapses everything. Virtualization and the pinned section are unchanged.
- **Write view.**
  - **Live Preview** folds heading marks, link brackets and targets, and emphasis/code/strike/highlight marks on every line except the one being edited. The text is never changed.
  - **Source mode** (status bar or palette) shows every mark.
- **Command palette (⌘P).** Every action is available by name with its shortcut. Unavailable actions say why.
- **"On this page".** The Connections rail lists the note's headings; clicking one jumps to it in Read view.
- **Notices** float above the status bar instead of pushing the window down. They stay until dismissed, and a later save no longer erases them.
- **Storage** rejects over-limit creates and saves before writing anything: 10,000 notes, 2 MiB per note, 128 MiB in total.

## Verified

| Check | Result |
| --- | --- |
| Release tests | 193 library, 4 capacity and 64 integration passed, 0 failed |
| Built-in-font release library tests | 193 passed |
| Other gates | fmt, release build, package, both MCP flows, 128 MiB MCP capacity on both protocols, strict codesign |

Logs, hashes, the source snapshot, a diff against the 249 baseline and four review images are in the artifact folder.

## Open

- Native review of this candidate. The user's 249-test app is still open; switch only with the user's go-ahead.
- VoiceOver and keyboard acceptance.
- The user's visual acceptance.
- Current-build Graph and Write profiling.

## Follow-up candidate, 17 November: `artifacts/integrated-dark-20261117T0410Z`

- **Dark appearance.** Note Lab follows the macOS light/dark setting and switches live.
  - Every color comes from one palette in `desktop_theme.rs`. A per-thread flag is set at the start of each frame from `ctx.theme()`.
  - Both egui styles are registered. When the system appearance is unknown (headless checks), light is used, so tests stay deterministic.
  - The graph's edge cache keys on the appearance, and the reader cache is dropped when it changes.
  - Light values are the originals, pinned by a test. A contrast test checks ink, muted, accent and red against every ground, plus primary-button text and selected fills, in both appearances: 7:1 for ink, 4.5:1 for the others.
- **New note dialog** restyled on the shared dialog pieces, with every guarded Create-and-link behaviour preserved.
- **Drive dropout.** The REA-Lab volume dropped at about 23:09 UTC while this pass was in progress, and the Mac slept until about 03:45 UTC. The user's notebook had no drafts and no changed notes. The verified 23:05 candidate was intact, matching its hashes. A few source writes from the last minute before the dropout were lost and were re-applied by comparing against that candidate.
