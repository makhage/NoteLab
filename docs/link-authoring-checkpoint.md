# Connected writing

## Design before implementation

Make explicit links easier to author. In Write mode, typing `[[` and part of a note's title or
path opens a compact suggestion list beside the caret. Reuse the notebook's title/path hierarchy,
daylight palette and selected/focus states. Show at most eight results with the total match count;
search the entire current notebook. Arrow keys select, Enter inserts, Escape dismisses, and Tab
leaves normally. Pointer/assistive activation selects an explicit destination. Keep the popup
inside the visible window and its list scrollable. Explain the trigger in Write mode.

Insert a standard Markdown link with a readable escaped title and an encoded relative file path.
This makes duplicate titles unambiguous without inventing new IDs inside Markdown. Compute paths
from the current source/target identities and reject names the existing graph cannot represent
or disambiguate, including literal `#` paths and case-folding collisions. Do not silently choose
a different target, alter the graph resolver, add filename rewriting or change retrieval policies.

Only complete a collapsed caret inside a bounded `[[query` span on one line. Preserve surrounding
text and consume the rest of an already-closed target, including its closing `]]`.
Ignore escaped openings, embeds, aliases/fragments, code spans/blocks, HTML blocks and ordinary
Markdown links. Recheck the source range and chosen note against the current snapshot before
applying. Switching notes/modes or foreground operations cancels suggestions. New typing wins
over stale selection. IME composition must retain its own Enter/arrows.

Completion is an ordinary unsaved buffer edit: no direct disk write, no evidence/retrieval change,
no autosave bypass. Keep Unicode cursor positions correct, capture an undo point, restore editor
focus and place the caret after the inserted link. Preserve conflicts and recovery. Cache matching
for an unchanged note/text/cursor/graph, and never perform file I/O from the popup.

Verify pure path/escaping and parser-context cases, then real egui input with the production theme:
typing, keyboard/pointer selection, Undo/Redo, dismissal/focus, narrow containment, duplicate titles,
Unicode, stale snapshots, normal save/reopen and graph/MCP resolution. Use original fixtures only.
Run the full release and MCP checks, package separately, and briefly review appearance through CUA.
Close the old test build normally before opening this candidate; retain at most one useful app.

## Implementation and collaboration

The shared `linking` module generates relative paths, encodes literal percent signs and Unicode,
escapes display text, and rejects target-path case collisions. Representability is checked on the
relative destination: a shared folder containing `#` can still work when that character does not
need to appear in the link. The graph resolver and graph-v3 fingerprint remain unchanged.

The writer completes exact character/byte ranges, rechecks the source and graph before activation,
and uses the native text editor's undo stack. A closed target can be edited mid-word without leaving
its trailing characters or brackets behind. Matching is cached while the text galley, character
cursor, note identity and graph revision stay the same. Source parsing protects code and existing
CommonMark links; enabling wiki syntax in this context scan would hide an enclosing Markdown label.
Escape needed an explicit focus restoration because egui releases focus before widget handling.

Five core tests cover eligibility, escaping, relative paths, rejection and save/reopen resolution.
Ten real-input cases use the production theme and 760 × 520 window, covering keyboard and pointer
selection, Undo/Redo, Unicode cursors, stale input/graph cancellation, bounded search across the
notebook, minimum-window placement, IME/selection ownership, empty/disabled results, conflicts and
long-note autoscroll. These initial checks passed before the final integrated release run.

The user explicitly requested a handoff to Claude. The concrete handoff is under
`artifacts/link-authoring-20261116T142853Z/CLAUDE-UI-HANDOFF.md`. Claude had exclusive ownership of
`src/desktop_link_popup.rs` through delivery; Codex owns insertion, state, integration and behavioral tests.
Coordination uses the user-authorized Terminal window 10997 and a local result file. Native Note Lab testing remains CUA-only and headless-first.

Claude delivered the popup and stopped editing it. Its result records the local reference ranges,
adopted interaction patterns and actual checks. Codex reviewed the source and retained eight useful
headless popup regressions, omitting a diagnostic-only glyph inventory. The final release checks
are run locally in the isolated Note Lab project; Claude's separately reported scratch build is
not substituted for them.

The popup now measures its content, fits below or above the caret, and scrolls within available
space. Title/path rows highlight query terms, retain filenames in shortened long paths, and expose
complete accessible labels. Unavailable targets have visible reasons. A compact footer gives real
counts and keyboard hints using glyphs present in the bundled fonts. Pointer movement selects a
row; a resting pointer leaves keyboard selection alone. The
implementation is original Rust with Note Lab's palette.

Limits: suggestions search existing notes only, return at most eight choices and use literal
title/path terms. They do not create notes or complete aliases, headings or block references. A
plain unfinished `[[` query is converted to a standard Markdown link after selection. Highlighting
can miss rare contextual lowercase forms (such as Greek final sigma); destination matching is
unaffected. Native VoiceOver announcements, generated answers and retrieval quality improvements
are not established by this work.

## Verified checkpoint

`artifacts/link-authoring-20261116T142853Z` contains the separately packaged Apple Silicon app,
source snapshot, manifests, diff, collaboration handoff/result and complete check logs. All 182
release tests passed: 119 library/controller/input checks and 63 integration checks. One opt-in
profiling test remains deliberately ignored. Formatting, release binaries, both bundled MCP
protocol flows (16 tools) and strict deep codesign verification passed. The 23 added checks are
five authoring-core cases, ten writer input cases and eight popup layout/accessibility cases.

Initial failures remain recorded: one malformed Markdown fixture, parser precedence around an
enclosing Markdown link, child-module visibility and Escape losing editor focus. The fixes were
covered by the final integrated release suite. Claude's scratch results are supplemental only.

Native review used one Write activation and one CUA screenshot in the new eight-note original
fixture. Three suggestions were visible below the caret, including duplicate Reading titles
distinguished by Archive/Research paths. Query highlights, selection, keyboard hints, count and
Saved status were legible; the caret remained unobscured. No native typing, insertion or scrolling
was needed. Those behaviors and minimum-window geometry were checked headlessly. The screenshot
is in the conversation's CUA output; no image was exported. The latest build is left open on this
Welcome example with suggestions visible. Earlier test processes were closed normally; their
bundles and fixtures remain intact.

All 25 protected sample/fixture Markdown files kept their
recorded hashes. Only documentation changed after the build manifest. This checkpoint changes
no storage schema, graph-v3 revision semantics, MCP contracts, retrieval policy or dependencies.
The bundle is locally ad-hoc signed, not notarized. Full product work remains active, including
richer writing, large-note responsiveness and native accessibility evaluation. Fixed graph
retrieval stays the default; no public POMDP/DRIFT/PageRank benchmark was rerun.
