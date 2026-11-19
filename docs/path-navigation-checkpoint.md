# Bounded explicit-link route navigation

## Contract

The read-only MCP `find_path` tool accepts two already-discovered note IDs. It returns a shortest
unweighted route through resolved explicit Markdown/wiki references. Default traversal follows
outgoing references; incoming and both-direction traversal are explicit choices. Each step keeps
the real source/target direction and exact source location even when traversed backward.

This is a topology map, not semantic evidence, a support/entailment claim or a new retrieval policy.
The route does not count surrounding passages as read. Agents use returned source passage IDs
with `fetch`, or outline/read_section, when they need the actual evidence. Fragments are carried
without claiming that a target heading/block was resolved.

- Require a current graph revision through MCP; stale requests fail.
- Bound hops, discovered nodes, examined connection records and serialized structured output.
- Return explicit exhaustion states; never label a budget-stopped search disconnected.
- Return a complete route or no route payload if the result-byte limit cannot fit it.
- Use deterministic BFS over snapshot-owned incoming/outgoing connection indexes.
- Preserve existing neighbor ordering, unresolved links and duplicate provenance records.
- Test route correctness, direction, ambiguity, UTF-8 source locations, cycles and budget edges.
- Compare complete MCP payloads and call counts with scripted paginated neighbor traversal on
  authored fixtures, starting with the same known endpoints and revision. This is a navigation
  diagnostic, not public retrieval accuracy, model tokens, latency or generated-answer quality.

## Agent workflow

Discover endpoints with `search`, `list_notes`, or existing citations. Keep the returned
`graph_revision`. For a one-hop inspection, `neighbors` remains appropriate. For a route:

```json
{
  "source_note_id": "<discovered ID>",
  "target_note_id": "<discovered ID>",
  "graph_revision": "<current 64-digit hash>",
  "direction": "outgoing",
  "budget": {
    "max_hops": 6,
    "max_visited_nodes": 500,
    "max_examined_connections": 5000,
    "max_result_bytes": 16000
  }
}
```

Direction and budget are optional; individual budget fields also default. Ceilings are 16 hops,
10,000 discovered nodes, 50,000 examined adjacency records and 64,000 structured JSON bytes.
Zero hops permits the identical-endpoint case. Node/connection minima are one and result bytes
must be at least 2,048. IDs are bounded to 128 bytes. Requests at a stale graph revision fail
with `revision_conflict`, never with a result from the older cached snapshot.

`nodes` is the ordered route of compact note summaries. Each `steps` entry gives `from_node`
and `to_node` indices into that array, plus `source_node` and `target_node` for the actual
reference. These pairs differ when traversing a backlink. Source note revision is in
`nodes[source_node].revision`; source link bytes, line, connection ID, provenance and
`source_block_id` are on the step. Fetch with the **source** note ID, passage ID and graph revision.
Ranges preserve the existing connection parser's start-event spans. In the pinned parser, a wiki
span can omit the final closing bracket; it identifies the source reference but is not guaranteed
to contain every syntax delimiter. The diagnostic verifies the complete intended link at the
reported start and a range within it covering the destination. No parser behavior changed here.
The passage contains the link's start; unusually long link syntax can extend beyond that passage.
Use section reads when more source context is needed. No source passage text is returned here.

| Status | Meaning and next action |
| --- | --- |
| `path_found` | Complete shortest route returned. Read its source passages if evidence is needed. |
| `no_path_within_hops` | Exhausted the permitted depth for this direction; no route within that depth. Not a claim about all depths. |
| `node_limit` | A new node would exceed the discovery budget. Search incomplete; raising that budget may help. |
| `connection_limit` | An adjacency record could not be inspected within the work budget. Search incomplete. |
| `result_limit` | Entire route omitted because it cannot fit the byte budget. `found` and `shortest_hops` still describe the search. Retry with more result bytes at the same revision, or use paginated neighbors at the ceiling. |

No path arrays are returned for a budget stop. Found routes are all-or-nothing, including metadata;
byte-limit handling never truncates an individual step. Titles retain the existing 160-character summary limit. The byte limit counts
compact UTF-8 serialization of the complete structured payload, including budgets/status and source
metadata. MCP's outer wrapper and compatibility text copy are extra; this is not a tokenizer bound.
The protocol diagnostic measures both copies separately from this API limit.

Traversal visits each discovered note once. Ties follow outgoing source order and then incoming
source order, independent of UUID allocation. Every examined record counts, even an unresolved
reference, duplicate or cycle. In both-direction mode, a self-link appears in both adjacency lists
and counts twice if both are examined. Reaching an exact budget is not itself exhaustion: the
search returns a limit only if additional work is required. Nodes at the hop boundary are not
expanded. BFS state allocates arrays for the snapshot's notes (at most 10,000), independent of a
smaller discovery budget. Index construction/storage and fresh content scanning are outside
traversal limits; no end-to-end time or memory ceiling is claimed.

There is no weighted/semantic path cost, explanation generation, resumable cursor, POMDP update,
read-evidence state mutation or alternate-path enumeration. The existing `graph_fixed` retrieval
default and public benchmark results remain unchanged. These are explicit-reference routes only.

## Validation coverage

Core regressions cover existing neighbor semantics, shortest paths, deterministic ties, outgoing/
incoming/mixed directions, unresolved and code-excluded links, UTF-8 spans, source passage fetch,
cycles, exact work limits, zero-hop routes, invalid input and all-or-nothing byte limits. An
independent Floyd–Warshall matrix oracle checks all ordered pairs in eight seven-node fixtures
for each of three directions (1,176 comparisons). MCP checks exercise the real stdio protocol,
required schema, idempotent results, partial budget defaults, citations and stale revisions.

`scripts/probe_paths.py` compares a paginated `neighbors` BFS with `find_path` using the same
binary, snapshot, known endpoints, direction and traversal limits. All returned neighbor pages
count in payload cost, including unused records when the target is found mid-page. Baseline page
size is 100. Shared endpoint discovery, tool schemas, requests, initialization and transport
envelopes are excluded; both structured and compatibility result content are counted. The
identical-endpoint baseline needs no call. Fixtures include inexpensive cases as well as deeper
and branching graphs. This authored diagnostic does not measure model navigation or answer quality.


## Recorded results

Checkpoint: `artifacts/path-navigation-20261116T051505Z`. All 119 release tests passed
(62 library/controller/input, 27 core, four graph preferences, five history, seven outline,
nine path navigation and five startup), with one opt-in graph profiling test intentionally
ignored. Formatting, release desktop/MCP builds, both real MCP flows (2025-11-25 initialization
and 2026-07-28 discovery), packaging and strict deep codesign verification passed. The server
now advertises 15 tools. The new bundle is separate and has not been launched; the previous
history window and older user windows remain intact. No native automation was needed: UI
source and appearance did not change.

The frozen 136-note fixture and eight diagnostic cases produced:

| Case | Neighbor calls → path calls | Complete result bytes, neighbors → path | Byte reduction |
| --- | ---: | ---: | ---: |
| direct_link | 1 → 1 | 1,652 → 2,992 | -81.11% |
| eight_hop_chain | 8 → 1 | 13,216 → 10,664 | 19.31% |
| paginated_fanout | 122 → 1 | 199,712 → 4,096 | 97.95% |
| cycle_to_unreachable | 3 → 1 | 4,878 → 1,556 | 68.10% |
| same_endpoint | 0 → 1 | 0 → 1,898 | N/A (zero-cost baseline) |
| hop_limited | 4 → 1 | 6,608 → 1,554 | 76.48% |
| incoming_chain | 9 → 1 | 14,844 → 10,666 | 28.15% |
| mixed_directions | 18 → 1 | 28,432 → 11,762 | 58.63% |

All eight cases matched the expected route length/exhaustion result and the baseline's ordered
route, work counts and source citations. The benchmark keeps full per-call arguments and result
byte counts, the fixture hash and the exact bundled binary hash. A negative reduction means more
bytes. The direct-link case adds 81.11% and an identical endpoint needs no lookup in the baseline.
Do not route every one-hop request through this tool. A branching authored fixture is especially
favorable to server-side traversal; its 97.95% reduction is not a general expected improvement.
No aggregate success score, model token savings, wall-clock speedup or answer-quality benefit
is inferred. The baseline includes source excerpts and extra neighboring edges; the path result
provides topology and source locations only. Reading passages afterward adds costs to either
workflow and was outside this navigation-only comparison.

The initial focused test run passed eight tests and failed one fixture assertion: invalid UTF-8
link destinations are skipped by the existing parser. The fixture was corrected to include a
retained invalid path while still checking the skipped destination; the full suite passed after
that change. The first protocol diagnostic stopped on an incorrect assumption that a wiki
start-event span includes both closing brackets. The source-location check was corrected as
described above; `probe.log` preserves that failed attempt and `probe-validated.log` plus
`payload-results.json` contain the accepted run. There was no parser or retrieval change.

The artifact also retains source snapshots/diff, built-source hashes, all check logs, a check
ledger, and verification metadata. Cargo dependencies, retrieval/research policies, graph
algorithms, desktop/storage code, dependency notices and the six example notes are unchanged.
The two-note history fixture and its three saved copies are unchanged. The user-facing app goal
remains active: richer editing, working-set organization, native accessibility and further
measured retrieval improvements are still broader product work. No model endpoint or client
configuration was added, and deferred public PPR/DRIFT/POMDP comparisons remain deferred.
