# Native graph redesign and headless interaction checks

16 November 2026 UTC. This checkpoint replaces the ten-neighbor box diagram with an original
Rust graph canvas.

The graph uses small degree-sized circles, thin links, folder colors, selected-node rings,
neighbor emphasis and label collision suppression. Small graphs keep labels readable at fit;
larger graphs fade ordinary labels with zoom. All notes and local one-to-three-hop views share
the resolved explicit-link graph. Missing/ambiguous references are counted in Controls and
omitted from the canvas. No semantic edges are invented by the layout.

Controls provide title/path filters, unlinked-note visibility, optional arrow direction,
label display, node/edge sizing, spacing and repulsion. The canvas supports selection, double
click to Read, node dragging, background panning, cursor-centered zoom and Fit. Graph mode
hides the Connections rail and uses more of the window. There is no ten-node limit.

An original Barnes–Hut simulation runs on a worker, preserves positions by stable note ID,
cools to a stop and accepts pin/release and force updates. Graph projection is still performed
when the snapshot or filters change; drawing still visits all projected edges/nodes. This is
not a general frame-rate, memory, startup or superiority claim. The 10,000-node test checks
finite positions after three steps without truncation, not a full native scaling benchmark.

## Native appearance and interaction evidence

CUA screenshots checked the actual native window with the six-note sample and a separate
55-note original fixture, containing three linked folders, 144 directed note pairs and one
unlinked scratchpad. The first visual pass exposed excessive transparency and clipped slider
labels; subsequent candidates fixed contrast and panel sizing. Folder palette assignment was
also changed to distinct ordered slots, preventing the three fixture folders from colliding
on one hash color. More than six folders reuse the palette; colors are not semantic communities.

The final visual candidate showed readable nodes/edges, three folder colors, all 55 notes,
and an 18-note/45-link local view around Engineering atlas. Hide unlinked notes produced
54 of 55 notes while retaining 144 links. Typing MCP into Filter produced the single MCP tools
node with no visible edges. Controls and optional arrows were toggled successfully. All notes
remain ordinary original fixture Markdown; no personal notebook was used.

The hidden `.test-work` folder initially disabled Open in the macOS folder picker; showing
hidden files enabled it. CUA then intermittently reported timeout/noWindowsAvailable and a
ScreenCaptureKit failure. The user confirmed that the app itself responded normally. A process
sample showed the app's event loop running and the cooled graph worker waiting for commands;
this is diagnostic evidence, not a complete hang analysis. A name-only reconnect accidentally
launched an older bundle; it had no notebook open and was closed immediately through CUA.
Only full bundle paths should be used while multiple local candidate apps exist.

Do not count unsuccessful AX SetValue attempts on sliders or the graph filter as passing
tests: they did not change the values. Clicking the filter and pasting text did work. Native
pointer-only drag/zoom/double-click and minimum-window verification remain incomplete in this
checkpoint because of the control connection. The user explicitly requested headless behavior
tests and screenshots for appearance instead of repeated computer-use attempts.

## Headless graph input harness

`src/desktop_graph_tests.rs` drives the actual egui graph view with RawInput events and inspects
navigation actions, worker commands, camera state, projected notes and rendered bounds. It
uses deterministic worker frames for camera/drag tests and tiny original in-memory notes.
It does not launch a window, automate the desktop, need a GPU, or access a user notebook.

Five cases cover:

- Single-click selection and double-click opening with the correct stable note ID.
- Rapid node dragging, exact pin/release commands, and absence of accidental canvas panning.
- Background drag, no cumulative motion when the pointer stops, and invariant cursor zoom.
- Actual controls for local/all views, unlinked-note visibility, text filtering and empty results.
- A narrow graph canvas, contained filter control, and gestures over controls not zooming the graph.

The initial run passed four cases and failed fast node dragging: a 95x60-point first movement
panned the canvas instead of dragging the pressed node. The graph now captures its drag target
on pointer press, before the drag threshold is crossed. All five passed after the fix in
0.04 seconds after compilation. This timing describes these five headless tests only.

Use this fast loop for graph behavior changes:

```sh
sh scripts/cargo.sh test --locked --features desktop,mcp --lib desktop::graph_view::interaction_tests
```

Screenshots remain the appearance check. Headless tests cannot prove macOS dialog behavior,
GPU rendering, display scaling or accessibility integration. The graph canvas still needs
complete keyboard/screen-reader node navigation and persisted display preferences.

## Background refresh

Foreground busy state is now separate from periodic refresh. Refresh no longer disables Open
folder or Save; a shared worker gate serializes this app's file operations off the render thread.
Generation tickets invalidate old scans before and after work and prevent late refresh events
from clearing foreground busy state, reverting a save, or replacing a different notebook.
Four new controller tests exercise queued saves with newer typing, stale refresh after save,
notebook switching, and external changes/conflicting local writing. Storage revisions and
recovery guards remain intact; this does not claim cancellation of an in-progress filesystem read.

Fixed graph retrieval remains the product default. POMDP/DRIFT/PageRank public benchmarks,
generated answers, portable packaging and the larger product roadmap remain separate work.

## Final checkpoint

Artifacts: `artifacts/graph-20261116T014432Z`.

- Latest source/build, including the headless-discovered drag fix:
  `artifacts/graph-20261116T014432Z/headless-fix/Note Lab.app`.
- Actual window inspected: `artifacts/graph-20261116T014432Z/verified/Note Lab.app`.
  It remains running for the user. The later drag fix changes input targeting, not appearance,
  and is checked headlessly; restart into the newer bundle to load it. Do not overwrite the
  running bundle or imply that the later package was launched.
- Final Rust suite: 70 passing tests (36 library/controller/input, 27 core, 7 outline).
- Both real MCP wire flows pass; the new bundle passes strict codesign verification.
- All 55 fixture Markdown hashes remain unchanged. Source snapshot, diff against the prior
  navigation checkpoint, reference hashes, check logs and executable hashes are retained.
- This is still a local Apple Silicon debug bundle with a build-path sample notebook dependency,
  not a portable/notarized distribution. The full product goal remains active.
