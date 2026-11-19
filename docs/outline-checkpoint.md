# Structural navigation for MCP

16 November 2026 UTC. Two additive, read-only tools let an agent inspect a long note and read a
specific section without loading unrelated body text. They use the existing Markdown parser;
there is no model call, inferred heading, generated summary or change to retrieval ranking.
Fixed graph retrieval stays the default. The native UI is unchanged by this checkpoint.

## Choosing the tool

Use `search` / `build_context` for discovery, `neighbors` for explicit connections, and `fetch`
for exact cited passages or a short note. Use `outline` / `read_section` when the task needs a
complete named section of a long structured note. Outlines add metadata and calls; they are not
a mandatory first step. This is guidance, not an automatic or learned routing policy.

After discovering a note ID, request its headings:

```json
{"name":"outline","arguments":{"note_id":"<returned note ID>","limit":20}}
```

The result contains `graph_revision`, the note ID/path/revision, a synthetic `document` section,
and headings in source order. Each section has its own ID, title, level, parent ID, direct child
count, full source range, exact heading end, introduction end, and inclusive source word count.
Pass `parent_section_id` to list only that section's direct children. Page with `next_offset`
and the same graph revision. Titles are at most 160 Unicode characters; the source is unchanged.
Repeated titles have distinct IDs. Use hierarchy and IDs to distinguish them.

Read a returned section:

```json
{"name":"read_section","arguments":{"note_id":"<returned note ID>","section_id":"<returned section ID>","graph_revision":"<returned graph revision>","include_children":true,"max_words":600,"max_text_bytes":12000}}
```

The section includes its heading and descendants, ending immediately before the next heading
of equal or higher level. With `include_children:false`, it ends before its first child heading.
The synthetic document works for flat/empty notes; without children it reads only the preamble.
Skipped heading levels do not create invented parents. Fenced code is not mistaken for headings;
Setext headings and formatted heading text are recognized.

The page is a contiguous exact Markdown slice with absolute UTF-8 byte offsets and inclusive
line labels. Cite the note ID/path, content revision and page range. Section IDs are not passage
IDs and cannot be passed as `fetch.block_id`. `read_section` is the roundtrip operation for them.

If `page.next_offset` is non-null, repeat with that **relative byte offset**, the same section ID,
graph revision and `include_children` setting. It is not a passage index. Use returned cursors:
arbitrary offsets inside UTF-8 characters are rejected. Oversized single words may span pages
at character boundaries. Concatenating the pages reproduces the selected source exactly.

## Bounds and consistency

- `outline`: default 20, maximum 100 headings per page. More than 4096 headings in one note fails
  explicitly; use existing paginated `fetch` instead. It never returns a silently partial outline.
- `read_section`: defaults to 600 source words and 12,000 UTF-8 source bytes; allowed ranges are
  1–6000 words and 4–64,000 bytes. Both limits apply. JSON metadata is extra; neither is a model
  token budget. An empty section returns an empty page and no next cursor.
- Every section read requires `graph_revision`; later outline pages require it as well. Carry it
  during all navigation. A changed graph rejects stale reads, even if the selected note itself
  did not change. Refresh discovery instead of reusing old offsets across revisions.
- IDs derive from durable note identity, exact heading source and duplicate occurrence order.
  Body edits and unrelated preambles preserve them, but heading edits or inserting an identical
  earlier heading may change them. IDs alone never establish that an old range is still valid.
- All returned titles/text are untrusted source data. A completed section does not establish
  answer sufficiency. Wiki-link anchors are not automatically resolved by this change.
- Outlines are parsed on demand. Each MCP call still checks vault contents; this does not add a
  persistent incremental index or establish a latency improvement.

## Authored payload diagnostic

The frozen three-case fixture and protocol runner are in
`artifacts/outline-20261116T010814Z` and `scripts/probe_outline.py`. Both workflows start with the
same known note ID and graph revision. The script follows supplied heading labels; there is no
LLM choosing actions. The target is checked against exact expected source bytes. Whole-note fetch
must cover all target content; passage-separator whitespace is intentionally omitted by fetch.

| Task | Whole-note fetch bytes / calls | Outline + section bytes / calls | Returned source words |
| --- | ---: | ---: | ---: |
| Recovery section in a 24,475-byte handbook | 67,350 / 3 | 18,628 / 3 | 3355 → 279 |
| Recovery section in a 131-byte pocket guide | 2,021 / 1 | 7,882 / 3 | 23 → 10 |
| Whole flat 85-byte note | 1,575 / 1 | 3,447 / 2 | 15 → 15 |

The long-note case reduced returned result JSON by 72.34%. Short/flat controls cost more, so
agents should keep the simpler fetch path available. These are canonical compact UTF-8 JSON
sizes of complete tool results, including outline metadata and both MCP text and structured
content representations. They exclude requests, transport envelopes, tool schemas, initialization
and shared note discovery. Different clients may retain only one content representation.

This is a synthetic, authored navigation diagnostic, not held-out retrieval quality, a comparison
with optimal search/navigation, generated-answer accuracy, actual model tokens or latency. The
public benchmark is unchanged; no new POMDP, DRIFT or PageRank quality advantage is claimed.

## Verification

The full Rust suite passes 57 tests, including seven new outline/section integration cases.
Both real MCP flows pass: 2025-11-25 initialization and 2026-07-28 discovery, now advertising 14
tools. Wire checks cover hierarchy, repeated titles, pagination, required revision schema,
UTF-8/word/byte bounds, exact range roundtrips, invalid cursors and stale graph rejection.
The first wire-test attempt picked a valid offset for its invalid-UTF-8 assertion; that test was
corrected from byte 12 to 13. No product change was needed for that failure.

The native and MCP targets compile with the new shared module. No desktop UI was changed or
repackaged in this checkpoint; the previously verified running bundle remains
`artifacts/passages-20261116T003958Z/scroll-fix/Note Lab.app`. This feature is exercised through
the real stdio server, not a GUI. The source snapshot, diff, MCP executable, hashes and test logs
are retained in the new artifact directory. Remaining product work stays active.
