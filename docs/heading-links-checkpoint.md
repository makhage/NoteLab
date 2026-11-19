# Heading links in the reader

## Design and contract before implementation

Keep the current reading layout and palette. Following a reference to a heading should reveal
that heading in the existing document scroll area. Do not add a modal or decorative highlight.
Links without a fragment and empty fragments return to the beginning; sidebar selection can
retain each note's reading position. Keep source notes, graph citations and unsaved writing intact.

Match the current rendered Markdown tree, including unsaved target text and nested headings.
Wiki fragments first match heading text after lowercasing and whitespace normalization; repeated
matches are ambiguous. Markdown fragments first match generated anchors: lowercase alphanumeric
characters, underscores and hyphens, whitespace changed to hyphens, other punctuation removed.
Empty anchors use section; collisions get -1, -2, etc. in document order. Each syntax can use the
other form as a fallback only when its preferred form does not match. Unicode normalization forms
are not merged. This is Note Lab's documented convention, not universal Markdown compatibility.

Use the graph's already decoded fragment; do not decode it again. Percent signs can be literal
heading characters. Missing, ambiguous and unsupported/deep fallback destinations open their
resolved note with a visible explanation but do not jump to a guessed heading. More than 4096
headings disables fragment matching explicitly. Block IDs and HTML id attributes remain unsupported.

Queue navigation for one render of the selected note, cancel it on unrelated selection/notebook
or mode changes, and let normal user scrolling resume afterward. Resolve against the latest
buffer at rendering time. A hidden leading H1 maps to the beginning of the reader. No graph schema,
MCP contract, retrieval/evidence policy, model endpoint or benchmark changes belong in this step.

Test parser matching, duplicate/collision rules, nested headings, Unicode and literal percent,
real egui scrolling, repeated same-note jumps, top links, stale requests, dirty target/source
buffers and missing headings headlessly. Use only a brief native screenshot if needed for final
integration. Preserve prior apps and artifacts.

Outgoing Connections titles and explicitly selected ambiguous-note candidates use the same
fragment navigation as document links. Incoming titles open their source note; the connection's
target fragment must never be mistaken for a heading in its source. Sidebar selection remains
independent. Reference navigation switches to Read, while retaining all edit buffers.

## Implementation and headless coverage

The renderer carries one heading counter through top-level, quote and list blocks. It uses each
heading's actual egui response rectangle to request scrolling, keeping the fixed note title and
existing styles. The omitted leading H1 counts as a heading and maps to the start of the content.
Pending targets are consumed once; ordinary frames and user scrolling are not forced back to them.
Reference clicks enter Read mode, retaining source and target edit buffers. Matching happens after
the reader refreshes its content-hash cache, so it never uses stale saved heading geometry for an
unsaved displayed buffer. Empty and absent fragments return to the beginning. Other selections
continue to use their existing per-note scroll state.

Two parser/anchor cases cover syntax precedence, duplicate headings and natural suffix collisions,
Unicode/literal percent, Markdown formatting, setext/nested headings, exclusion of code, deep-tree
fallback, and the 4096-heading boundary. Eight real egui controller/input cases cover a pointer
click to a distant heading, same-note repeat/top/nested jumps, encoded Unicode/percent links,
missing/ambiguous headings, latest unsaved text without writes, selection/mode cancellation,
outgoing versus incoming Connections, and explicit selection of an ambiguous-note candidate.
All targeted runs passed. Frames advance the normal scroll animation clock; no native click loop
or screenshot test is used to establish these behaviors.

Anchor matching is performed on demand. Per-base suffix counters avoid restarting duplicate
anchor numbering from zero. This is not long-note virtualization, a measured performance change,
source block navigation or an MCP fragment-resolution API. Graph connections still retain
unvalidated fragments, and agents continue to use outline/section reads with revisions for source
navigation. No POMDP/DRIFT/PageRank benchmark or retrieval policy changed.

## Verified release and native check

The separate `artifacts/heading-links-20261116T062941Z/Note Lab.app` passed all 147 release tests:
89 library/controller/input, 28 core, four graph preferences, five history, seven outline, nine
path navigation and five startup. One opt-in performance profile remains ignored. Formatting,
release desktop/MCP binaries, both bundled MCP protocol flows (15 tools), and strict deep codesign
verification passed. The package is ad hoc signed, not notarized; nothing was published remotely.

One native CUA activation of “Read the navigation contract” was followed by one screenshot.
The long destination note opened with “Navigation contract” at the start of the visible reader,
beneath the fixed note title; its earlier 16 review paragraphs were scrolled past. The new app is
left open there. No native typing, source writes, manual scrolling or repeated behavior loop was
used. Headless tests provide edge-case and narrow-layout coverage; this is not a VoiceOver audit.

All 11 protected Markdown files (two new fixture notes, the previous three-note Connections
fixture, six samples) retained their pre-launch hashes. Older bundles and windows were untouched.
The immutable source snapshot, hashes, baseline diff, fixture manifest, targeted logs and complete
check ledger are retained in the same artifact directory. Only README/AGENTS/checkpoint prose
changed after the tested build manifest; packaged code matches the fully tested source.

Remaining work includes working sets/pinned notes, richer editing, long-note performance and
native accessibility. Block references, custom HTML anchors and complete cross-application slug
compatibility are not implemented. The complete application goal remains active.
