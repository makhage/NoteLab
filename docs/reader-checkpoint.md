# Structured Markdown reading

## Design before implementation

The current reader flattens ordered/nested lists into bullets and table cells into text separated
by pipes. This loses sequence and hierarchy in ordinary research notes. Keep Markdown as the
source and improve reading without altering saves, the graph parser or retrieval.

Use the existing daylight palette: paper #F6F8FC, navigation #E8EDF5, ink #192C43,
secondary #617287, action #3859C7, selected #DDE6FF. Retain the app's proportional font at
17 px for reading, existing 28/23/19 px content headings and 14 px monospace code. No new fonts.
Keep the left-aligned document at at most 720 px. Numbers carry actual list order; indentation
carries nesting. Quote rules and table header/row treatments communicate structure. No cards,
decorative counters or new branding are needed.

```text
Document title

3. Review the evidence
   • Follow the source note
   ☐ Check the remaining question
4. Write the conclusion

Source          Finding             Confidence
Note A          ...                 ...
Note B          ...                 ...
```

Review against the brief: this preserves the document-first surface and makes connected research
notes readable. Keep established native link controls and focus behavior. Nested containers,
formatting, hard breaks and fenced code must retain their meaning. Large tables/code lines
scroll inside the document width. Unsupported images/HTML remain source/alt text, with no
automatic network fetch or execution. Deeply nested input should show original Markdown with
an explanation rather than silently drop content or recurse without a limit.

Test parsing and real egui layout/input headlessly, including narrow widths, link activation,
task status, nested sequences, table cells, exact code copying and pathological nesting. Review
the finished layout through brief native screenshots. Leave all older app windows and fixtures
intact. Native tests need not repeat headless behavior checks.

## Implemented contract

`desktop_reader.rs` retains block structure in a cached tree: headings/paragraphs, ordered and
unordered lists with nested children and continuation paragraphs, read-only task state, nested
quotes, code blocks, rules and tables. Numbering uses the first item's Markdown start number
and increments for following items, matching Markdown list semantics. Task items in ordered
lists retain their numbers beside the checkbox. No task status is changed by reading/clicking.

Strong/emphasis/strikethrough/code spans are retained. Soft source line breaks become spaces;
hard breaks produce real line breaks, including before a link. Native egui link widgets retain
pointer/keyboard activation. Plain table cells and cells consisting entirely of one link honor
column alignment; cells mixing links and ordinary text currently flow left-to-right. Tables
keep headers, rows and empty cells distinct. Long rows/code lines have local horizontal scroll.
Copy code copies the parser's literal code body, including indentation, Unicode and newlines;
it excludes fences and surrounding list/quote markup.

HTML remains displayed text. Images remain labeled alt text, without loading files or remote
resources. Nesting over 32 list-item/quote levels falls back to the entire original Markdown
with a visible explanation, rather than a partial tree. Parsing and rendering are still cached
on the UI thread; this is not long-note virtualization or a performance claim. Highlighting,
image rendering, footnotes, editable tasks, embeds and fragment scrolling remain future work.

## Shared escaped-alias correction

Verification found that pulldown-cmark 0.13 retains a trailing backslash in the destination of
`[[Target\|Study]]`. A pipe must be escaped to keep this alias in one table cell. The reader
displayed the alias, but both the graph and reader initially resolved `Target\` as an invalid
path. `graph::link_destination` now removes that single delimiter escape only on labeled wiki
links. The reader and graph use the same helper. Unlabeled destinations, repeated/literal
backslashes and ordinary Markdown-link destinations are not normalized this way.

This parsing correction advances the graph revision salt to `graph-v3`. Old cursors fail even
if files are unchanged; note identities and content revisions remain unchanged. The correction
does not rewrite Markdown or change retrieval ranking/stopping. Existing resolved links retain
their provenance and source locations. A new core test checks the corrected target, invalid
backslash cases, untouched source bytes and rejection of a reconstructed v2 cursor. Both MCP
flows also exercise an escaped table alias through neighbors and find_path.

The initial reader tests included an unescaped alias pipe in a table and two adjacent ordered
lists that Markdown treats as one list. Those fixture assumptions were corrected. The escaped
alias then exposed the actual destination bug described above. Earlier test/probe logs are
retained; they are not accepted verification. The final ten headless reader cases cover parsing,
real geometry at 720 and 260 pixels, keyboard/pointer links, literal code copying, nested tasks,
deep-nesting fallback, and fresh rendering of unsaved text without disk writes.


## Verification and visual review

The full release suite passed 130 tests (72 library/controller/input, 28 core, four graph
preferences, five history, seven outline, nine path navigation and five startup), with one
opt-in graph profiling test ignored. The initial core alias fixture expected a link whose
escaped closing delimiter the parser ignores; a well-formed unlabeled backslash/fragment
case corrected that assumption and passed before the complete release rerun. Earlier logs
are retained in the checkpoint.

Three native screenshots of the first release candidate showed ordered and nested items,
read-only tasks, aligned table columns, the quote rule, fenced code and a hard line break.
Only two scroll actions were used; no native save/copy/link loop was repeated. Screenshot
outputs are retained in the conversation. The review also revealed that an explicit normal
text color suppressed egui's strong-text contrast. The final adjustment leaves strong spans
and table headers to use that stronger color; ordinary spans retain the app's ink color.
All ten release reader tests passed again after this small styling change. The full 130-test
run precedes the contrast-only adjustment; source hashes distinguish the two candidates.

Remaining product work includes readable formatting in Connections excerpts (the screenshot
still shows raw table/alias separators there), complete internal-link destination/fragment
navigation, working-set organization, richer editing and native accessibility verification.
The renderer's mixed-link table-cell alignment and UI-thread parsing limitations above remain
explicit. No retrieval-quality or UI-throughput improvement is claimed from this milestone.


Final packaged build: `artifacts/reader-20261116T053351Z/contrast/Note Lab.app`. Both bundled MCP
flows and strict deep codesign verification passed again after the contrast change. One further
native screenshot confirms the final heading/table-header contrast and unchanged list/table
layout. It remains open on the original Research route fixture near the top. The first candidate
remains intact; no older user window was overwritten or closed. Four screenshots and two scrolls
were used across both candidates, with no native writes.

All three reader fixture notes, the earlier history fixture and its three retained copies, and
all six example notes remain byte-for-byte unchanged. Dependencies, storage, retrieval/research
policies and graph drawing/navigation algorithms are unchanged. The graph parser correction and
v3 revision are intentional exceptions. The checkpoint includes source/binary hashes, source ZIP,
diff, frozen fixture manifest, failed-attempt logs and accepted verification logs. Full product
completion and performance superiority remain unproven; the active goal continues.
