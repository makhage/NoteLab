# Readable connection context and precise reader links

## Design and contract

Keep the established daylight palette, 15 px blue source/target title, 12 px relative path and
13 px secondary excerpt. Preserve incoming/outgoing groups and their 20-item pages. Render
Markdown labels and inline emphasis in excerpts; show pipe-delimited row fields compactly.
The title remains the navigation control. Excerpt links are passive source text, with the
original bounded excerpt available on hover. No extra badges, cards or remote fetching.

This follows the document-first brief: a connection should show readable context, while exact
source bytes, offsets and provenance remain in the shared graph/MCP contract. Display formatting
must not mutate notes, graph relationships, retrieval policies or evidence-read state.

Use a bounded preview cache for repeated frames and clear it on snapshot replacement. Search
snippets can reuse the text-only formatter because they already have a query/revision cache.
Formatting is bounded independently of source input. Incomplete markup must stay readable as
literal source rather than invent missing labels. Code and escaped pipes retain their contents.

Reader links must carry their syntax kind, not just a destination string. Percent decoding must
match graph indexing and happen exactly once. A literal percent sequence is not a second URL
escape; malformed destinations must not fall back to a different note. Normal Markdown and
wiki links with identical text can resolve differently, so match their explicit provenance too.
External HTTP(S) Markdown links retain their encoded URL; URL-shaped wiki targets remain internal.
Fragments remain carried by the graph; scrolling to target headings is separate work.

Test Unicode/percent destinations, double-encoding collisions, ambiguous/missing targets,
provenance collisions, dirty buffers, external links, excerpt markup/code/rows, cache limits and
real narrow layouts headlessly. Use a brief screenshot to review the finished Connections rail.

## Implemented behavior

Connections now formats source context with the reader's Markdown parser. Wiki aliases and
Markdown links display their labels; strong/emphasis/strike/code retain their visual meaning.
Task state and ordered starts stay visible. The title above the excerpt owns navigation;
excerpt text does not open another note or browser. Hover retains the bounded original source.
Search reuses the same text formatter within its existing query/revision cache.

Each excerpt is limited to 512 Unicode scalars plus a truncation marker before parsing. The
Connections cache holds at most 128 distinct bounded sources, reuses an unchanged parsed preview,
clears at capacity and on snapshot replacement, and does not retain old notebook previews.
This reduces repeated parsing by construction; no frame-time improvement was measured.

A single complete pipe-delimited source line is shown as fields separated by middle dots.
Escaped pipes, inline code, link labels/destinations, and indented code retain their content.
Incomplete rows remain source text. Multi-line snippets keep their Markdown context, including
fenced code and full tables. The single-line heuristic cannot establish the surrounding table
context, and partial excerpts cannot recover missing formatting outside their source bounds.
The original line remains inspectable; graph/MCP excerpts and citations are not transformed.

Reader links now carry their Markdown/wiki syntax kind. Internal navigation shares the graph's
strict UTF-8 percent decoder, applies it once, and matches the current note's outgoing connection
by decoded destination and explicit provenance. This fixes Unicode paths, encoded spaces and
literal percent-sequence collisions, as well as identical wiki/Markdown text that resolves
differently. Missing, ambiguous and malformed targets never select a guessed note. Newly typed
links still need saving before the persisted graph can resolve them. Navigation keeps dirty
buffers. Normal HTTP(S) Markdown links pass the original encoded URL to the browser; URL-shaped
wiki links remain internal. Heading fragments select their note but do not yet scroll to a heading.

Only the graph decoder's visibility/name changed; its implementation, connection records and
graph-v3 revision semantics are unchanged. Storage, retrieval ranking/stopping, evidence-read
state, path traversal, MCP contracts and dependencies are unchanged. Fixed graph remains default;
there is no POMDP/DRIFT/PageRank quality claim or public benchmark restart.

## Headless validation design

Seven added regression cases cover labels/styles/code/table rows; incomplete source and links;
Unicode limits and cache reuse/bounds/clear; narrow passive excerpts; Unicode/percent navigation
with unsaved buffers; provenance collisions, missing/ambiguous/malformed/new unsaved links; and
real internal/external link activation with original URL encoding. Existing reader, controller,
storage and graph tests remain in the suite.

The first interaction test incorrectly clicked a wrapped galley's layout rectangle, which also
includes leading space occupied by preceding text. Its result was navigation through the preceding
link. Clicks now use actual glyph bounds; alignment tests continue to use layout rectangles.
An intermediate attempt used glyph bounds for alignment too and failed on ordinary glyph side
bearings. Both failed logs are retained. The final targeted run passed all 15 reader/excerpt cases.

## Verified checkpoint

`artifacts/connections-20261116T060929Z` contains the separately packaged Apple Silicon app,
source snapshot/hashes, change diff, full check ledger and retained intermediate failure logs.
The full optimized suite passed 137 tests: 79 library/controller/input, 28 core, four graph
preferences, five history, seven outline, nine path navigation and five startup. One opt-in
performance profile remains deliberately ignored. Formatting, release binaries, both bundled
MCP flows (15 tools), and strict deep codesign verification passed. Signing is ad hoc; this is
not a notarized distribution. No remote publication occurred.

One native CUA screenshot at the app's default window size confirmed readable alias labels,
ordered context, compact table fields, stronger emphasis, and wrapping within the Connections
rail. No native clicks, typing, scrolling or behavioral test loop was used. Narrow layouts and
link behavior were tested headlessly. This is not a native VoiceOver or full accessibility audit.
The new app remains open on Research route in the copied original three-note visual fixture.
Earlier windows and bundles were left intact. All 12 protected Markdown files (new fixture,
previous reader fixture, six sample notes) retained their pre-launch hashes.

The tested code and packaged code are identical. Only README/AGENTS/checkpoint prose changed
after the build manifest. Exact source deltas and hashes are recorded in verification.json.
Heading-fragment scrolling, working sets, richer editing, long-note rendering and native
accessibility remain open. The full app goal remains active.
