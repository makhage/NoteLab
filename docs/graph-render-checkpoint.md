# Graph rendering checkpoint

The graph now shares immutable layout publications and can reuse the edge meshes of a settled
view. Nodes, labels, focus, tooltips and hit testing retain their ordinary egui paths. All matching
notes and resolved links still participate. This changes desktop rendering only: retrieval,
Markdown storage and MCP contracts are unchanged.

## What is cached

`desktop_graph_edges.rs` caches solid edge/arrow geometry after two matching view frames, for
projections with at least 512 edges. Its key includes the immutable graph and position identities,
camera, canvas and clip rectangles, hover/keyboard highlight, edge/node sizing, arrows, display
scale and tessellation options. A changing view or a running layout uses normal drawing. The
worker allocates each immutable position publication before taking the brief publication lock;
redraws clone its reference rather than copying all positions under that lock.

The retained vertex/index vector capacities have a 16 MiB limit. An oversized candidate is drawn
but not retained, and subsequent matching frames use ordinary rendering. This limits retained
mesh storage, not transient allocation or total application memory. No node or edge is dropped
to meet the cache limit. Only solid strokes enter the cache: text and circle texture coordinates
continue to follow the current font atlas, including when later text grows it.

## Headless validation and measurement

The real egui input harness still covers pointer, drag, filter, keyboard and assistive activation.
A new regression compares final tessellated geometry with caching forcibly disabled through
14 view/data states, including invalidation frames, cache hits, display scale, updated positions,
updated edges, running layouts and the memory fallback. Another test holds an old layout while
the actual worker publishes a pinned node, checking that the old publication stays unchanged.

The opt-in `profile_graph_render` test uses deterministic in-memory Markdown graphs with
1,000/5,000/10,000 notes and three outgoing links per note. Fixed grid layouts isolate UI generation
and egui tessellation from simulation. Each 1100 × 720 case warms 12 frames and measures 60.
Modes are overview, detail, hover, all labels, continuous pan, and the running-layout flag with
fixed positions. The last case tests the uncached rendering branch, not simulation throughput.

`scripts/profile_graph_render.py` alternates the two saved release executables for six pairs.
It rejects identical executable hashes, checks their compiled package identities, verifies actual
cache use, and requires identical final geometry hashes, vertex/index counts and edge counts.
The baseline renderer matches the previous keyboard checkpoint byte for byte. Its temporary
package identity differs to keep Cargo fingerprints separate; dependencies are unchanged.

Timings cover CPU work only. They exclude GPU rendering, native events, simulation, indexing and
retrieval. Fixtures are synthetic and static; results are not native FPS, real-vault usability,
answer quality or superiority to another app. Paired ranges are descriptive, not confidence
intervals. Native visual and VoiceOver acceptance of the keyboard build remain separate work.

## Rejected diagnostics

The earlier `paired` and `edge-cache-paired` directories are invalid comparisons: using identical
package identities in one Cargo target directory caused both sides to run the baseline executable.
The saved binary hashes exposed the collision. Their logs and results remain unchanged alongside
`INVALIDATED-COMPARISONS.json`; they support no before/after claim. The first diagnostic also hovered
between nodes in its 5,000-note case; that fixture was corrected before the final comparison.
An attempted label-order cache was removed; it is not part of the final implementation.

Artifacts for this follow-up are in `artifacts/graph-render-20261116T022605Z`. The existing native
window/bundle is retained. No personal notebook, client configuration or public benchmark was used.

## Accepted paired result

The final comparison is `direct-paired/comparison.json` (six alternating pairs on Mac15,12,
macOS 26.4). Both release binaries have distinct hashes and the expected compiled package paths.
All 18 cases retain identical geometry across every run. Cached views report 60/60 cache hits;
pan and running-flag cases report zero. Values below are medians of per-run median CPU times.
Reduction is the median of paired relative changes, so it need not equal the ratio of the two
aggregate medians.

| Notes | View | Before (ms) | After (ms) | Paired reduction |
| ---: | --- | ---: | ---: | ---: |
| 1,000 | overview | 0.802 | 0.517 | 35.6% |
| 1,000 | detail | 0.596 | 0.471 | 21.0% |
| 1,000 | hover | 0.394 | 0.246 | 37.8% |
| 1,000 | all_labels | 0.627 | 0.498 | 20.1% |
| 1,000 | pan | 0.597 | 0.587 | 2.3% |
| 1,000 | arranging | 0.600 | 0.600 | -0.5% |
| 5,000 | overview | 2.051 | 0.648 | 67.0% |
| 5,000 | detail | 0.828 | 0.574 | 33.0% |
| 5,000 | hover | 0.615 | 0.371 | 41.9% |
| 5,000 | all_labels | 0.879 | 0.573 | 38.2% |
| 5,000 | pan | 0.831 | 0.834 | 0.2% |
| 5,000 | arranging | 0.829 | 0.828 | 0.1% |
| 10,000 | overview | 5.065 | 2.222 | 56.2% |
| 10,000 | detail | 0.856 | 0.605 | 29.5% |
| 10,000 | hover | 0.704 | 0.461 | 34.7% |
| 10,000 | all_labels | 0.866 | 0.630 | 27.1% |
| 10,000 | pan | 0.866 | 0.872 | -0.0% |
| 10,000 | arranging | 0.866 | 0.824 | 5.3% |

Every paired settled-view reduction was positive in this local run. Uncached pan/running-flag
results vary around the baseline; their paired ranges cross zero, so no improvement is claimed
there. The 10,000-note overview fell from 5.065 to 2.223 ms (56.2% median paired reduction;
49.9–57.7% across the six pairs). This is CPU rendering work, not measured native frame rate.

`final-paired` is an earlier, valid edge-cache candidate. It exposed extra copying on misses;
the final code draws directly into the original output vector on those frames. Only `direct-paired`
describes the accepted source. The older invalid runs remain explicitly excluded.

## Final build checks

The complete release suite passes 79 tests (45 library/controller/input, 27 core, 7 outline),
plus one deliberately ignored profiling test. The profile ran separately as described above.
Both real MCP flows pass and `release/Note Lab.app` passes strict codesign verification. This
is a separate optimized Apple Silicon build, not a portable installer, and has not been launched.
The existing visually inspected graph window is retained. All 55 original graph fixture notes
and six sample notes match the previous checkpoint. Sources, diff, executable hashes, check logs
and the valid/invalid measurement records are archived alongside the bundle.
