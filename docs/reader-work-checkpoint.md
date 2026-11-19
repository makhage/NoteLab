# Measuring long-note reading

## Design before implementation

Profile the actual Read view with the production theme, toolbar/footer and a 760 × 520 viewport.
Use original deterministic in-memory notes with 100, 1000 and 10000 paragraphs, bounded below the
2 MiB note ceiling. Measure cold display separately from repeated frames and include egui CPU
tessellation. Keep source bytes/words, fixture hashes and final visible geometry in every result.
No GPU, native frame-rate, retrieval or answer-quality claim follows from this harness.

Only add a rendering cache if the baseline demonstrates a meaningful cost. The candidate must
preserve document height/scroll positions, exact heading jumps, normal interactive blocks, links,
text selection/keyboard behavior and accessible content. Prefer a narrow cache for offscreen
noninteractive paragraphs, with explicit invalidation on text, width, style and scale changes.
Retain the ordinary path when measurement is unavailable. Bound retained cache memory without
truncating document content. Use headless input/geometry/accessibility tests and paired distinct
executables before claiming an improvement. Claude still owns reader parsing/heading/link files;
root changes only its separate read-view wrapper, app integration, tests/profiles and docs.

## Candidate and rejected diagnostics

The individual-placeholder cache passed geometry/selection checks but did not show a useful gain;
its diagnostic binary/logs are retained as `individual-placeholder-*` and it was replaced. The
accepted candidate groups contiguous measured offscreen plain paragraphs into one layout advance.
It preserves auto-ID advancement; headings and any block with links, code, lists, tables, quotes or
fallback Markdown always use the original renderer. Pointer-down selection also uses the ordinary
path. AccessKit activity is read from the already-created title label node; accessible rendering
uses the original reader in full, retaining all labels and text-selection metadata.

Only measured extents are reused. Keys include note ID, text revision, width, display scale and
style identity. The retained extent vector is bounded to 1 MiB; oversized documents use the full
renderer without dropping content. A text/width/style/scale change renders and measures again.
No source Markdown, graph relation or retrieval decision is altered. This targets warmed Read
frames; it does not virtualize a single enormous list/table or speed up Write mode or parsing.

The initial baseline setup failed to rename its Cargo package because both package and bin used
`name = "note-lab"`. The runner rejected the unexpected compiled identity. Those initial-unqualified
logs/binary are preserved and excluded. The corrected baseline has a distinct package identity;
paired comparisons require different executable hashes, expected compiled identities, matching
fixture/source hashes and final geometry hashes, plus actual candidate skip counts. No identical
executable comparison is accepted. The profile's precise sources and binaries are retained;
subsequent rustfmt changes only layout. Candidate cache counters are read after the timed interval.

## Accepted headless comparison

`artifacts/reader-work-20261116T154737Z/paired/comparison.json` records six alternating pairs,
three original note sizes, 6 warmup frames and 20 measured frames per case. Timings include CPU
UI generation and egui tessellation of the toolbar, footer, navigation and document at 760 × 520.
The source snapshot is already in memory; GPU/native events, file loading and indexing are excluded.

| Paragraphs | Words | Before, warm ms | After, warm ms | Median paired reduction |
| ---: | ---: | ---: | ---: | ---: |
| 100 | 1,903 | 0.113 | 0.072 | 36.1% |
| 1,000 | 19,003 | 0.853 | 0.446 | 47.1% |
| 10,000 | 190,003 | 9.076 | 4.227 | 53.3% |

At 10,000 paragraphs, all six warm reductions were positive, ranging from 48.7% to 54.3%.
The cold-display medians were 78.865 and 75.914 ms; no broad startup/first-display speedup is
claimed. An initial single post-build run was noisier; the alternating pairs are the comparison.
These are descriptive local synthetic measurements, not confidence intervals, native frame rate,
real-vault superiority or retrieval/answer-quality improvements. Accessibility mode and active
pointer-selection frames use the original rendering path, so the warm gain is not claimed there.

Five headless cases cover exact tessellated geometry across scroll positions, source/width/style/
scale/focus invalidation, same-note heading/Back, selection-and-copy parity, accessibility labels
for offscreen paragraphs, and the actual over-budget fallback. All pass. Initial private-field
compile errors led to a small read-only `ReadBlock::plain_paragraph` helper requested from Claude;
root did not change its live owned reader file. The first accessibility assertion checked only
node labels; it was corrected to inspect values too, as egui exposes text through both.

The isolated candidate uses verified old heading/link sources plus that helper, keeping concurrent
Claude work separate. The full release/package checks and final snapshot are recorded below.

## Verified isolated checkpoint

All 201 release tests passed (138 library/controller/input, 63 integration), with two deliberately
ignored opt-in profiles. Formatting, release binaries, both bundled MCP flows (16 tools), packaging
and strict deep codesign passed. The separate bundle has not been launched; one reviewed trail
build remains open. All 33 protected Markdown files retain their hashes.

This candidate uses the verified old heading/link implementation plus the read-only paragraph
helper, and therefore does not validate Claude's concurrently delivered heading-completion code.
Exact frozen sources, final ZIP, source manifests, diff, check ledger, profile sources/binaries and
paired results remain in the artifact. Only docs changed after its build manifest. Combined
release/native verification follows the heading delivery review. The full goal remains active.
