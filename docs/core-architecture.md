# Shared core checkpoint

The shared Rust core and stdio MCP adapter now exist. A first desktop build is now implemented;
the later [desktop checkpoint](desktop-checkpoint.md) records its verification status.
This checkpoint extends, rather than replaces, the frozen public benchmark results.

## Data and graph

`storage::Vault` opens only an existing root. On Unix it remembers the directory's device/inode and
rejects a replaced/remounted root. It does not recreate a missing vault. Symlinks are not traversed.
Each operation takes an advisory vault lock. Atomic same-directory staging, content hashes,
revision preconditions, previous-content history and separate recovery drafts support safe editing.
The UI must keep its buffer until a save is confirmed, surface conflicts, and offer recovery drafts.

The versioned identity ledger is human-readable JSON, separate from Markdown. It is durable metadata,
not a disposable cache. Preserve it during backup/export. Missing ledger data cannot reconstruct old
UUIDs; corrupt/unsupported ledger data is rejected. Exact unique renames can be recognized between
scans, but edited renames and ambiguous duplicates cannot be inferred reliably.

`graph::Snapshot` contains notes, bounded exact-text passages and directed `references` relationships.
Links come from pulldown-cmark's wiki/Markdown parsing, excluding code. Each relationship records
source revision, span, source passage, source excerpt, link syntax, and resolution state. It does
not infer support, contradiction, entailment or semantic equivalence from a reference. Anchors are
retained but not resolved to target blocks. Ambiguous candidate lists expose up to 20 IDs plus the
full candidate count. Destinations longer than 4096 bytes are not indexed as links.

Snapshot-owned incoming/outgoing connection indices preserve original source order, duplicates,
self-links and unresolved records. `neighbors` uses these indices. `find_path` runs deterministic
bounded BFS through resolved explicit references, returning the complete shortest route and source
locations. Incoming/both traversal retains actual link direction; it does not infer a reverse
reference. This topology map does not mark passages as observed by the retrieval controller.
Its limits exclude the fresh vault scan and index construction. See
[path navigation](path-navigation-checkpoint.md) for the full contract and measured tradeoffs.

A graph revision hashes sorted note identities, paths, content revisions and the graph-schema
version. It changes on content/path/add/remove changes. A snapshot is a bounded scan of disk, not a
transactional snapshot across arbitrary external editors. Every source citation retains its exact
observed content revision. Calls with an expected graph revision fail if the next scan differs.

## Retrieval contract

The in-memory inverted index uses BM25 (k1=1.2, b=0.75). A passage has at most roughly 160 words or
4000 bytes (a UTF-8 character may extend the byte threshold by up to three bytes). Titles are bounded
to 160 characters. Results retain exact source slices, so source offsets are reproducible.
Headings now stay with the following source content inside those bounds. Exact heading fragments
are indexed as budget fallbacks, with explicit `granularity` and fetchable IDs. Main paginated
passages do not overlap. The current `graph-v3` revision salt rejects older cursors; v2 changed
passage layout, and v3 also normalizes the escaped wiki alias separator used inside tables.
See [passage checkpoint](passage-checkpoint.md) for the contract, local diagnostic and limitations.

The pinned Markdown parser retains a backslash before an escaped wiki alias pipe in `dest_url`.
Graph resolution and the reader share a narrow correction for one delimiter escape on a labeled
wiki link. Other Markdown destinations, unlabeled wiki targets and repeated path backslashes keep
their existing handling. Original Markdown, source byte ranges and excerpts are retained. See
[structured reading](reader-checkpoint.md) for the reader and alias regression coverage.

Default budgets are six passages, 1800 context words and two graph hops. Public API ceilings are
40 passages, 6000 words and three hops. Whole passages must fit. Text cost includes each passage's
title; it excludes JSON/citations and is not an LLM tokenizer measurement. JSON responses also carry
bounded citations and state traces; a token-aware packer should be measured before claiming model
context optimization.

Only edges inside an already selected passage open a graph route. Merely indexing a link elsewhere
in the note does not make it an observed action. Lexical relevance can introduce new root passages.
Graph-fixed uses 0.75 normalized BM25 + 0.25 observed-route bonus. Adaptive uses 0.60 lexical + 0.25
graph + 0.15 newly covered query-term fraction. Adaptive-stop uses the same ranking and stops below
0.18 after at least two observations. These are transparent inherited experimental constants, not
learned probabilities or optimal policies. Ranking ties follow deterministic path/passage order.

Each selected passage returns evidence state: selected block IDs, covered/unresolved query terms,
words used, words remaining, actions remaining, route provenance and stop reason. This is serializable
state within a retrieval run. The server does not yet resume that state across separate requests.

## Where the POMDP work goes next

Decision after the first measurement: do not build a full POMDP solver now. The adaptive controller
has not demonstrated a reliable benefit. Its extra 1.00 percentage point of evidence recall over
fixed graph expansion had a paired 95% interval from -0.17 to +2.33 points. Early stopping reduced
context words but lost required evidence on one answerable case. Keep the implementation as a cheap
experimental comparator, not a product feature justified by its name.

1. Keep the fixed policy as a measured reference and retain both adaptive variants for ablation.
2. Freeze an adapter that benchmarks this same core on fresh public questions, separately from the
   original title-mention experiment. Add retrieval failures, distractors and insufficient-evidence cases.
3. Only if fresh results justify more complexity, define task hypotheses (required facts, candidate sources, whether evidence may be absent) and
   estimate observation likelihoods on training data only. Evaluate calibration on untouched data.
4. Compare cost-aware belief updates and one-step value-of-information selection against the current
   simpler policy under equal read and context budgets. Include a no-belief-state ablation.
5. Promote stopping only if held-out evidence coverage and eventual answer-quality measurements
   justify it. Generated-answer testing remains deferred until a model endpoint is authorized.

CGDP motivates explicit context-gathering state; it does not establish that a full Bayesian POMDP
will improve this app. Source: [Context Gathering Decision Process](https://arxiv.org/abs/2605.07042).

## MCP and validation

The adapter uses pinned [official RMCP 3.10.0](https://github.com/modelcontextprotocol/rust-sdk).
It supports stdio discovery for MCP 2026-07-28 and legacy initialization for 2025-11-25; the local
wire-level smoke check exercises both. No server was registered in a user's MCP client.

Read tools are `vault_status`, `list_notes`, `search`, `fetch`, `neighbors`, `build_context` and `resolve` (full citations for `build_context`'s compact handles).
Write mode requires the explicit `--allow-write` launch argument; `propose_changes` and
`apply_changes` support a revision-checked replacement of one existing note. No bulk/delete surface.
The RPC work runs on blocking workers, not an async executor thread. Errors are structured tool
results. Pagination rejects absent/stale revision preconditions. Successful repeated proposal IDs
return the original receipt; fetch again to discover changes since that receipt.

18 core integration tests exercise storage roundtrips, competing writers, stale/deleted files,
symlinks, missing/replaced roots, read-only notes, corrupted metadata, identity behavior, exact
Unicode spans, title bounds, observed-edge traversal, budgets and citation revisions. The real
stdio tests check negotiation, schemas/tool discovery, reads, all policies, paging, write mode,
proposal preparation, repeated application and external-edit conflicts.

The current source reads and validates all note contents and identity metadata per MCP read,
then reuses an immutable snapshot when sorted IDs, paths and content hashes match. Desktop
refreshes use the same check and keep search state on an unchanged result. A changed input
rebuilds the complete snapshot; errors are returned rather than serving the cached snapshot as
fresh. Equal size or modification times do not substitute for reading content. This change has
now been profiled on paired synthetic fixtures: unchanged refresh at 10,000 notes measured
369 ms median versus 840 ms for full rebuilding. See [native workflow validation](desktop-validation.md)
for the six-run method and limits. A durable incremental index/file watcher remains subsequent work.

## Recorded local verification

Release checkpoint: `artifacts/core-verified-20261115T231020Z/`. It contains the original-source ZIP,
release MCP executable, source/binary hashes, actual protocol-check output and synthetic profiles.
The release process passed both protocol flows after the storage optimization. The 18 core tests
passed before the release build. No model calls or personal vault reads were involved.

The generated scaling fixture has four passages and two explicit outgoing links per note. A single
5,000-note diagnostic run exposed quadratic identity reconciliation. Replacing repeated scans with
maps retained all identity tests and reduced the measured warm snapshot time from 6067.66 ms to
756.85 ms. At 1,000 notes the corresponding observations were 478.22 ms and 143.89 ms. These are
separate single local runs with warm OS caches, not a controlled general speedup claim. The final
5,000-note run measured in-memory lexical search at 0.087 ms and fixed-policy gathering at 3.60 ms;
both exclude snapshot construction. First-index construction remained about 1.41 seconds.

Pre-fix diagnostics remain in `artifacts/core-20261115T230406Z/`. Do not rewrite historical results.
The actionable conclusion is to keep disk scanning/indexing off the UI thread. These synthetic
timings say nothing about POMDP quality, real answer correctness or superiority to another app.
