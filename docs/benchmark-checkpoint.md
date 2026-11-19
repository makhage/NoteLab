# Note Lab benchmark checkpoint

Measured 15 November 2026. This checkpoint supplements the earlier handoff; it does not replace
the independent Electron recovery project. The broader Note Lab application goal remains active.

## Completed work

- A standalone Rust retrieval benchmark in benchmarks/retrieval, with a locked dependency set.
- A one-page model in docs/retrieval-pomdp-model.md.
- Public MuSiQue-Full v1.0 downloaded from the official repository's linked archive.
- Gold-separated, paired, deterministic sampling with SHA-256 dataset manifests.
- 9 Rust tests and 5 Python dataset/evaluator tests passed.
- Training smoke run: 10 paired groups / 20 cases.
- Development run: 100 paired groups / 200 cases, all four policies.
- No model API calls; the user selected retrieval-only evaluation.
- Original source snapshots, binary and artifact hashes retained with each run.

Development report:
../benchmarks/retrieval/results/dev-20261115T224039Z/REPORT.md

## Interpretation

On 100 answerable development cases:
- Lexical BM25 retrieved 53.83% of required supporting paragraphs on average; all support in 12%.
- Fixed graph expansion retrieved 58.42%; all support in 22%.
- Adaptive ranking retrieved 59.42%; all support in 23%.
- Adaptive ranking with stopping retrieved 59.17%; all support in 22%.

Fixed graph expansion versus lexical: +4.58 percentage points evidence recall;
paired group bootstrap 95% interval +2.25 to +7.17 points.
Fourteen answerable cases improved, one worsened, 85 were unchanged.

Adaptive ranking versus fixed graph: +1.00 point; interval -0.17 to +2.33 points.
Five cases improved, one worsened. Additional benefit is not established by this sample.

Stopping versus adaptive ranking: -0.25 point recall, with one answerable case losing a required
passage (case-00143). Across all 200 cases it reduced mean retrieved words from 532.715 to 510.92,
a 4.09% reduction. This is a context-word measurement, not an LLM-token or answer-quality result.

Recommendation: use fixed graph expansion as the conservative prototype reference; retain adaptive
ranking and stopping as experimental alternatives. Do not tune thresholds on these same dev cases
and then describe their scores as independent validation.

## Limits and next steps

This is a 20-candidate-paragraph-per-case experiment, stratified across reasoning shapes. It does
not establish performance on a large open corpus, general agents, current user notes or semantic
knowledge graphs. The graph uses exact title mentions. Policy timing is a single local pass in
fixed policy order, so do not claim relative runtime speedups from its microsecond measurements.
No answer correctness, semantic answerability, model confidence or actual LLM tokens were measured.
The controller is a deterministic POMDP-inspired heuristic, not a formal POMDP solver.

Next: preserve these measurements; connect the original Rust retrieval logic to a shared vault
model and a small MCP interface; use new held-out questions before promoting adaptive policies.
Continue with native editor/storage milestones and add LongMemEval after temporal data ingestion.
No desktop application, MCP server, semantic embeddings, collaboration or public release exists yet.
