# Graph research experiment, frozen before new development evaluation

15 November 2026. The user requested DRIFT and other research, while questioning whether POMDP
adds real value. Keep fixed graph expansion as default. Do not conflate a reusable algorithm with
a full reproduction of a model-dependent research system.

## Next measured hypothesis

Can query-seeded Personalized PageRank improve evidence recall over fixed observed-link expansion
at identical six-passage / 1800-word ceilings? Use the same case boundaries, title-mention graph,
input fields and BM25 settings. The PPR kernel is shared with the application library.

Freeze: raw BM25 seeds; directed unique title links; candidate subgraph within two hops of positive
seeds; damping .85; 64 iterations maximum; L1 tolerance 1e-10; dangling mass returned to seeds;
ranking .75 max-normalized BM25 + .25 max-normalized PPR. PPR can use the preindexed graph before
reading passages. This differs from the existing policies' observed-edge navigation, and must be
disclosed, with graph scope/iterations recorded. No gold field selects actions or graph edges.

Run the existing 10-pair training smoke sample first. Then sample 500 fresh development pairs with
seed 20261117, excluding every group in data/dev-100-pairs/manifest.json. Freeze the new manifest
and source before evaluation. This is an independent development subset relative to our earlier
sample, not the dataset's official held-out test set. Do not tune and rerun on it as fresh evidence.

Primary comparison: answerable evidence recall, graph_ppr minus graph_fixed, paired by question
group. Report 95% paired bootstrap interval (2000 replicates), all-required-evidence success,
precision, context words, and regressions as well as gains. Record compute timing separately from
indexing; single fixed-order timing is diagnostic, not proof of a runtime advantage. Promotion
requires a positive recall interval, no loss in all-required-evidence success, and an acceptable
cost on application-scale tests. One small per-case benchmark cannot establish a general advantage.

## DRIFT scope

Full DRIFT includes semantically selected community reports, an LLM primer, model-generated
follow-ups/local answers and final synthesis. No model endpoint is configured or authorized for
generated-answer benchmarking. Build original community navigation and an agent-driven bounded
follow-up/evidence tree via MCP; label it DRIFT-inspired. Do not publish a DRIFT quality score for
deterministic summaries or scripted follow-ups. Test state, provenance and budgets now; evaluate
model-generated follow-ups and answer quality later with explicit model accounting.

References: [DRIFT](https://microsoft.github.io/graphrag/query/drift_search/),
[HippoRAG 2](https://proceedings.mlr.press/v267/gutierrez25a.html),
[Louvain](https://arxiv.org/abs/0803.0476),
[LazyGraphRAG](https://www.microsoft.com/en-us/research/blog/lazygraphrag-setting-a-new-standard-for-quality-and-cost/).
