# Portable startup and notebook creation

## Interface plan

Keep the writing palette: paper #F6F8FC, navigation #E8EDF5, ink #192C43,
secondary text #617287, action #3859C7 and selection #DDE6FF. Use the app's bundled
proportional sans, with a 30 px heading, 17 px explanation and 14 px controls.
The opening screen is a left-aligned, bounded column with two real actions:

```
Note Lab

A notebook of your own
Keep your notes as Markdown files in a folder you choose.

[Open a notebook…]   [Create a notebook…]

Original example notes are available when creating a notebook.
```

Creation asks for a name and parent folder, with example notes selected by default.
The resulting path is visible before creation. Keyboard focus starts in the name field;
Escape cancels the form when no filesystem operation is active. At narrow sizes the
actions wrap and content scrolls. Notebook creation is also available from the sidebar.

Review against the writing brief: this is a short entry into a Markdown folder, using the
same typography and quiet working surfaces as the editor. No account or model setup is
needed. The two actions distinguish existing content from a newly created folder; the
creation form explains where the files will live.

## Implemented behavior

- No runtime dependency on the source directory or original sample folder.
- No argument opens the welcome screen; an explicit notebook argument opens that folder.
- Example Markdown is compiled into the application and copied only when requested.
- Creation uses an existing selected parent, checks its identity again, and exclusively
  creates a new child folder. Existing folders are never repurposed by this operation.
- Switching from unsaved writing uses the existing save/draft and post-open guards.
- Filesystem and controller behavior are tested headlessly. Native review is brief and
  focused on appearance and relocated launch, following the user's testing preference.

## Verification

Evidence: `artifacts/startup-20261116T030437Z`. The full release suite passed 88 tests
(49 library/controller/input, 27 core, 7 outline, 5 startup), with one opt-in graph profile
deliberately ignored. Nine new cases cover launch parsing, exact embedded examples, blank
notebooks, collisions, invalid names, replaced/missing parents, keyboard validation, modal
cancellation and typing during a guarded notebook transition. Rust formatting passed.

Both release executables built. The bundle contains the stdio MCP server, getting-started
instructions, our MIT license, dependency declarations and available license/notice files.
All dynamic-library references are system libraries. Packaging refuses existing destinations;
a check confirmed that the existing executable hash stayed unchanged after that refusal.

The final `portable/Note Lab.app` was copied to `relocated/Note Lab.app`. From an empty working
directory its help/version commands worked and invalid arguments exited with code 2. Both MCP
protocol checks passed using the relocated bundled executable, and strict deep codesign
verification passed. Native launch from that working directory showed the new welcome screen.

CUA screenshots reviewed the welcome screen and creation form at the default window size.
Text, actions and form fields were readable and contained. Create was disabled until a location
was chosen. Cancel returned to welcome. No native folder-picker or disk-creation workflow was
repeated: those transitions are covered headlessly. One screenshot request returned
`noWindowsAvailable`; the combined accessibility/screenshot request immediately succeeded.
Screenshots remain in the conversation tool outputs. This is not native VoiceOver or narrow-window
acceptance. The relocated app remains open on welcome; the older graph app was left untouched.

The lab volume disconnected during implementation. After the SSD returned, a normal detach and
reattach of its sparsebundle restored the expected volume UUID. No forced repair was performed.
Formatting, the complete test suite and packaging ran successfully after remounting.

## Limits and remaining work

- Notebook setup is not one atomic folder transaction. A failure after exclusive creation keeps
  the partial folder and reports its location; it never deletes possibly valuable files. The
  existing narrow filesystem path-check race remains. Missing/replaced parents are rejected.
- No recent-notebook history or automatic reopening is implemented. An explicit path opens a
  notebook; no arguments show welcome. Graph preferences remain session-only.
- This is an Apple Silicon local ad-hoc signed bundle, not a notarized public release.
  The license inventory covers 246 reachable dependencies including build tools. Thirty-two
  supplementary upstream files are preserved and checked against Git blob and SHA-256 hashes.
  `block 0.1.6`, `dispatch 0.2.0` and `hexf-parse 0.2.1` had no standalone license text available
  in their crate archives or inspected upstream roots; declarations/authors are recorded.
  Some objc2 upstream notices describe licensing without containing full terms. The malloc_buf
  supplementary notice is pinned by blob hash without release-tag verification. This is an
  inventory of available notices, not a completed distribution licensing audit.
- Retrieval is unchanged: graph_fixed remains default. No new public benchmark, model-generated
  answer evaluation or POMDP/DRIFT/PageRank quality claim is part of this checkpoint.
- Richer editing, native accessibility, persistent preferences and the broader app goal remain
  open. Do not treat portable startup as product completion.
