# Note Lab: first retrieval decision model

Status: retrieval-only experiment authorized by the user. Native Rust application and MCP integration
remain the product goal. No model credentials are required for this experiment.

## Question and scope

Does explicit evidence tracking and adaptive exploration improve evidence retrieval at a comparable
context cost? Start on a fixed, read-only, per-question corpus. MuSiQue-Full provides paired cases
with and without sufficient evidence. Preserve those boundaries. Later add LongMemEval for changes
over time and STaRK for larger prebuilt graphs.

## POMDP interpretation

- Hidden quantities: which unread sources satisfy the user's information need and whether enough
  evidence exists. The retrieval service knows its stored index; the agent has only returned observations.
- Observations: fetched passages, their IDs, source-backed title-mention edges and index search scores.
- Actions: read a ranked candidate, follow an observed link, revise action priorities, or stop.
- State transition: the corpus remains fixed; each read adds an observation and consumes budget.
- Working state: selected IDs, covered and unresolved query terms, discovered routes, remaining budget.
  This is a deterministic evidence record, not a calibrated Bayesian posterior.
- Costs: passage reads and whitespace-delimited context words; separately record local compute time.
- Objective for evaluation: retrieve supporting evidence under equal resource ceilings. Gold rewards
  belong exclusively to evaluation and cannot select actions.
- Stopping outcomes: read budget, context budget, corpus exhausted, no lexical/graph signal, or low
  marginal signal. None establishes semantic sufficiency or unanswerability.

## Initial comparison

1. BM25 lexical ranking.
2. BM25 with a fixed bonus for outgoing links from observed passages.
3. Adaptive ranking adding uncovered-query-term coverage.
4. Identical adaptive ranking with a low-signal stopping rule.

All policies have identical input, graph, read and word ceilings. Record every action, score,
connection source, observation state and stop reason. Freeze defaults before development evaluation.
Use a training smoke sample for pipeline checks; a fixed development sample for the first measurement.
Hold out future questions before tuning. Compare metrics per hop shape and answerability separately.
Use paired question-group resampling for uncertainty in answerable evidence-recall differences.

## What this experiment cannot establish

It cannot measure generated-answer accuracy, semantic stopping quality, real LLM tokens, generalized
agent reasoning, user-vault performance, end-to-end MCP reliability, or an advantage of optimal POMDP
planning. It can reject weak retrieval heuristics cheaply and expose graph coverage failures.
A full POMDP would also need explicit probabilistic transition/observation models and a calibrated
belief representation. Consider that only after simpler controllers show useful tradeoffs.

## Research references

- MuSiQue: https://github.com/stonybrooknlp/musique
- Context Gathering Decision Process: https://arxiv.org/abs/2605.07042
- Think-on-Graph 2.0: https://arxiv.org/abs/2407.10805
- HippoRAG 2: https://proceedings.mlr.press/v267/gutierrez25a.html
- LazyGraphRAG: https://www.microsoft.com/en-us/research/blog/lazygraphrag-setting-a-new-standard-for-quality-and-cost/

Interpretation: these motivate a testable controller; reported research gains are not Note Lab results.
