# Headings with source content

16 November 2026 UTC. This is an incremental change to the existing fixed graph retrieval method,
prompted by the native evidence view returning bare headings in valuable passage slots. It is
not a POMDP, PageRank or DRIFT quality experiment. The frozen public benchmark is unchanged.

## Behavior

Markdown headings now introduce the following source content within the existing 160-word /
roughly 4000-byte passage boundaries. Consecutive headings stay together, Setext headings are
recognized, and code-fence text is not mistaken for a heading. Standalone trailing headings
remain available. Main passages are non-overlapping exact UTF-8 source slices.

When a complete passage cannot fit the remaining word budget, retrieval may select an exact
heading fragment instead. The evidence marks `granularity: heading_fragment`; it does not claim
that the section body has been read. `fetch` accepts that fragment's ID and returns the exact
same text and offsets. Ordinary search and paginated whole-note fetch use the main passages.
Fragments from a passage already selected or excluded as previously observed are suppressed.
All four policy options retain their existing weights; fixed graph remains the default.

Only links physically inside the selected source slice open graph routes. A route originating
in a heading fragment identifies that observed fragment in `via.source_block_id`, while the
ordinary neighbor listing identifies its enclosing main passage. Both refer to the same exact
link span. Reading a heading does not expose links buried in its unread body.

The graph revision salt is now `graph-v2`, invalidating old passage/pagination cursors even if
note bytes are unchanged. Durable note IDs and note content revisions remain unchanged. Clients
must refresh `graph_revision` and citation IDs after upgrading; a real MCP migration check
confirmed stale pagination fails rather than mixing old and new passage boundaries.

## Local diagnostic, not a general quality score

Before implementation, twelve original diagnostic cases and their expected source snippets were
frozen in `artifacts/passages-20261116T003958Z/fixture.json`. The copied baseline MCP executable
and the candidate used the same notebook, queries and per-query passage/word limits. These cases
were deliberately authored around the known failure and edge cases; they are not held-out data.
The runner validates exact bytes, line ranges, fetch roundtrips, observed-link provenance and
budget accounting as well as matching the authored support strings.

| Measurement across these cases | Baseline | Candidate |
| --- | ---: | ---: |
| Required source snippets found | 5 / 12 | 11 / 12 |
| Cases satisfying all expectations | 6 / 12 | 11 / 12 |
| Returned passages | 14 | 13 |
| Returned context words | 74 | 183 |

More words are returned because headings now carry useful source content. Every individual word
and passage limit is still respected. This is not evidence of lower total model token cost or
generated-answer accuracy. JSON metadata is outside the word budget. The remaining miss is the
ambiguous query `Temperature`, which selects the ocean-temperature note instead of the authored
target heading in another note; it already missed that source in the baseline.

The first joined-heading candidate lost a previously successful 12-word-budget case because the
enclosing paragraph was too large. The heading-fragment fallback fixed that regression. All
intermediate outputs are retained (`baseline.json`, `heading-joined.json`, `heading-fallback.json`,
and subsequent verification outputs); no historical scores were overwritten.

## Verification and app

Latest native bundle: `artifacts/passages-20261116T003958Z/scroll-fix/Note Lab.app`.
It is a local debug Apple Silicon build, ad-hoc signed, with the same project-path packaging
limitation as the prior build. The actual window was checked using CUA with original sample notes.

- The complete Rust suite passed 50 tests: 23 library/controller and 27 core integration cases.
  The five added integration cases cover structural heading boundaries, exact small-budget
  fragments across policies, observed fragment links, old revision rejection and research-session
  deduplication. The prior content-identity regression still checks identity after an unrelated
  insertion, now selecting the cited passage by its content rather than an obsolete block index.
- Both real MCP protocol flows passed, including the new heading-fragment fetch roundtrip.
- The native `Reading` query returns the introductory paragraph at lines 1–3 and the source-card
  heading plus checklist at lines 5–9. The six returned passages total 194 source words in the
  unmodified six-note sample notebook.
- Larger passages exposed an evidence-window overflow. The final build bounds the scroll area,
  truncates long query display with a full-text tooltip and visibly colors source links. It was
  checked at wide and near-minimum window sizes, scrolled to the last passage, then navigated to
  Idea garden. All controls and the explanatory footer remained visible. The app was left open
  on that sample note, with no editing performed during this check.

The final source archive, diff, executable hashes, diagnostic output and verification manifest
are retained beside the bundle. The full Rust/MCP suite preceded the final UI-only scroll fix;
that fix was compiled and checked in the actual window. The earlier refresh timings describe the
previous passage implementation; this turn did not rerun a performance profile or public dataset.

Remaining work includes clearer duplicate-title navigation, short-window sidebar layout, portable
packaging, larger-vault UI performance, richer Markdown, more capable agent navigation and broader
retrieval evaluation. No reliable POMDP/DRIFT/PPR advantage has been established, and the complete
product goal remains active.
