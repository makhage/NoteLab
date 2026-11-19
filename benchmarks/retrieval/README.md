# Note Lab retrieval experiment

This standalone Rust package is the first experiment for Note Lab's shared knowledge engine.
It does not build the desktop shell. Application/retrieval logic is Rust; Python standard-library
scripts handle public dataset preparation, offline scoring and reproducibility records.
No model API is called. The user selected retrieval benchmarking first.

## Reproduce

Use the project-local Rust toolchain. Before writing, verify the actual APFS volume UUID is
F3FA85FC-3C1A-4574-8DEB-83CD88CAC571. Never create a missing mount point.

From this directory:

```sh
export RUSTUP_HOME=<workspace>/.tools/rustup
export CARGO_HOME=<workspace>/.tools/cargo
export PATH="$CARGO_HOME/bin:$PATH"
export CARGO_TARGET_DIR=<note-lab>/.cargo/target/retrieval-bench
cargo +1.90.0 test --locked --offline
python3 -B -m unittest test_plumbing.py
cargo +1.90.0 build --release --locked --offline
python3 -B prepare.py data/musique_v1.0.download data/dev-100-pairs --split dev --pairs 100
"$CARGO_TARGET_DIR/release/note-lab-retrieval-bench" run data/dev-100-pairs/inputs.jsonl results/dev-first
python3 -B evaluate.py data/dev-100-pairs results/dev-first
```

Preparation and each run use new paths and refuse existing destinations. Frozen dataset manifests
contain archive/member provenance, sample IDs and SHA-256 hashes. Results contain source and binary
hashes, per-case traces, separate gold-only metrics and paired bootstrap intervals.
The official public archive is linked by https://github.com/stonybrooknlp/musique .
Downloaded data retains CC BY 4.0 attribution; our original implementation is MIT under ../../LICENSE.
No upstream implementation code was copied.

## What is measured

- Evidence recall and complete support retrieval on answerable examples.
- Available support retrieval separately for unanswerable variants. Retrieving all available
  evidence does NOT make those questions answerable.
- Read counts, context words, serialized traces, stop reasons and local policy compute times.
- Policy comparisons: lexical BM25; fixed graph bonus; adaptive uncovered-query-term bonus;
  the same adaptive controller plus low-signal stopping.

Default cap: six whole passages and 1,800 whitespace-delimited words, including titles.
No passage is truncated. No actual LLM-token or answer-quality claim is made.
The same case-specific corpus, index, model-free scoring parameters and resource ceilings apply.
Cases are independent; the paired variants never share retrieved memory or documents.
Four policies allow separating adaptive ranking from stopping changes. All record evidence;
the first two do not use query-term coverage to select actions.

## Graph and controller limits

An edge is an exact normalized mention of a unique candidate title in another candidate's body.
Its token span points into the source body after Unicode-aware alphanumeric tokenization.
Single-word titles shorter than five characters and ambiguous titles are excluded.
This does not infer supports/causes/contradicts relationships or perform entity disambiguation.
Only outgoing links from already retrieved documents contribute graph bonus; traversal depth is capped.

BM25 k1=1.2, b=0.75. Scores are normalized by the case maximum.
Fixed score = .75 lexical + .25 graph bonus.
Adaptive score = .60 lexical + .25 graph bonus + .15 newly covered query terms / total query terms.
Graph bonus = 1 / discovered path depth, max depth two.
Stop variant stops after at least two reads if its best fitting candidate scores below .18.
These are transparent heuristics frozen before the first dev run, not learned probabilities.
Question-term coverage is NOT semantic completeness. No-policy answerability is deliberately null.

The POMDP framing guides partial observation, state tracking, costs and stopping. This is not
a Bayesian belief filter, optimal policy, trained RL agent, or formal POMDP solver.
A reference to another paragraph is not proof that it contains an answer.

## Evaluation boundaries

MuSiQue supplies 20 paragraphs per example. These are restricted-context retrieval experiments,
not full-corpus/large-vault scores. Do not pool paired variants: doing so can restore missing evidence.
Do not expose answers, source question IDs, decompositions, support flags or answerable labels
to retrieval. Gold is loaded only by evaluate.py after a completed run.
Development results are for feasibility and diagnostics, not an official leaderboard submission.
A real MCP transport and generated-answer scoring remain later integration steps.
