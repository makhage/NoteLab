#!/usr/bin/env python3
"""Offline gold evaluator. Never imported by the retrieval executable."""
import argparse,collections,hashlib,json,pathlib,random,statistics
KNOWN_POLICIES=["lexical","graph_fixed","graph_adaptive","graph_adaptive_stop","graph_ppr"]

def read(path):
    with open(path) as f:return [json.loads(s) for s in f]
def sha(path):
    h=hashlib.sha256()
    with open(path,"rb") as f:
        for b in iter(lambda:f.read(1024*1024),b""):h.update(b)
    return h.hexdigest()
def evidence_scores(predicted,expected):
    p,g=set(predicted),set(expected)
    if not g: return {"precision":0.0 if p else 1.0,"recall":None,"f1":0.0 if p else 1.0,"all_support":None}
    overlap=len(p&g);precision=overlap/len(p) if p else 0.0;recall=overlap/len(g)
    return {"precision":precision,"recall":recall,"f1":2*precision*recall/(precision+recall) if precision+recall else 0.0,
            "all_support":float(g<=p)}
def mean(xs):return statistics.mean(xs) if xs else None
def bootstrap(values, seed=20261116):
    rng=random.Random(seed)
    if not values:return None
    estimates=sorted(statistics.mean(rng.choices(values,k=len(values))) for _ in range(2000))
    return [estimates[49],estimates[1949]]

def main():
    p=argparse.ArgumentParser();p.add_argument("dataset",type=pathlib.Path);p.add_argument("run",type=pathlib.Path)
    a=p.parse_args()
    manifest=json.loads((a.dataset/"manifest.json").read_text())
    if sha(a.dataset/"inputs.jsonl")!=manifest["inputs_sha256"] or sha(a.dataset/"gold.jsonl")!=manifest["gold_sha256"]:
        raise ValueError("frozen dataset hash mismatch")
    inputs={r["case_id"]:r for r in read(a.dataset/"inputs.jsonl")}
    gold={r["case_id"]:r for r in read(a.dataset/"gold.jsonl")}
    traces=read(a.run/"traces.jsonl");run=json.loads((a.run/"run.json").read_text())
    policies=run["policies"]
    if not policies or len(set(policies))!=len(policies) or not set(policies)<=set(KNOWN_POLICIES):
        raise ValueError("unsupported policy set")
    if pathlib.Path(run["input_path"]).resolve()!=(a.dataset/"inputs.jsonl").resolve():
        raise ValueError("run belongs to a different dataset")
    expected={(i,p) for i in gold for p in policies}
    actual=[(t["case_id"],t["policy"]) for t in traces]
    if len(actual)!=len(set(actual)) or set(actual)!=expected:raise ValueError("missing, duplicate, or unexpected trace")
    rows=[]
    for t in traces:
        c=inputs[t["case_id"]];g=gold[t["case_id"]];docs={d["id"]:d for d in c["documents"]}
        chosen=t["selected"]
        if len(set(chosen))!=len(chosen) or not set(chosen)<=set(docs):raise ValueError("invalid selected IDs")
        words=sum(len(docs[i]["title"].split())+len(docs[i]["text"].split()) for i in chosen)
        if words!=t["context_words"] or words>t["config"]["max_context_words"] or len(chosen)>t["config"]["max_reads"]:
            raise ValueError("budget/accounting mismatch")
        if t["answer"] is not None or t["predicted_answerable"] is not None:raise ValueError("unexpected model claims")
        scores=evidence_scores(chosen,g["support_ids"])
        rows.append({"case_id":t["case_id"],"group_id":g["group_id"],"policy":t["policy"],
            "answerable":g["answerable"],"hop_type":g["hop_type"],**scores,
            "reads":len(chosen),"context_words":words,"policy_us":t["policy_us"],
            "stop_reason":t["stop_reason"],"graph_edges":t["graph_edges"]})
    summaries={}
    for policy in policies:
        rs=[r for r in rows if r["policy"]==policy]
        def aggregate(sub):
            return {"cases":len(sub),"available_support_recall":mean([r["recall"] for r in sub if r["recall"] is not None]),
                "selected_set_precision":mean([r["precision"] for r in sub]),
                "selected_set_f1":mean([r["f1"] for r in sub]),
                "all_available_support":mean([r["all_support"] for r in sub if r["all_support"] is not None]),
                "mean_reads":mean([r["reads"] for r in sub]),
                "mean_context_words":mean([r["context_words"] for r in sub]),
                "median_policy_us":statistics.median([r["policy_us"] for r in sub]) if sub else None,
                "stop_counts":dict(collections.Counter(r["stop_reason"] for r in sub))}
        summaries[policy]={"all_cases":aggregate(rs),"answerable":aggregate([r for r in rs if r["answerable"]]),
            "unanswerable_available_evidence_only":aggregate([r for r in rs if not r["answerable"]]),
            "by_hop_shape_answerable":{h:aggregate([r for r in rs if r["answerable"] and r["hop_type"]==h]) for h in sorted({r["hop_type"] for r in rs})}}
    paired={}
    comparisons=[("lexical","graph_fixed"),("graph_fixed","graph_adaptive"),("graph_adaptive","graph_adaptive_stop"),("graph_fixed","graph_ppr")]
    for baseline,candidate in comparisons:
        if baseline not in policies or candidate not in policies:continue
        deltas=[]
        for group in sorted({r["group_id"] for r in rows}):
            # One answerable case per group. Do not treat paired unanswerable variants as independent trials.
            b=next(r for r in rows if r["policy"]==baseline and r["group_id"]==group and r["answerable"])
            c=next(r for r in rows if r["policy"]==candidate and r["group_id"]==group and r["answerable"])
            deltas.append(c["recall"]-b["recall"])
        paired[f"{candidate}_minus_{baseline}"]={"answerable_recall_delta":mean(deltas),
            "paired_group_bootstrap_95_percentile_interval":bootstrap(deltas),"groups":len(deltas)}
    # Hash executable and original implementation for auditable comparisons.
    bench=pathlib.Path(__file__).resolve().parent
    binary=bench.parents[1]/".cargo/target/retrieval-bench/release/note-lab-retrieval-bench"
    project=bench.parents[1]
    source_paths=[bench/"Cargo.toml",bench/"Cargo.lock",bench/"prepare.py",bench/"evaluate.py",*sorted((bench/"src").glob("*.rs")),project/"src/graph_algorithms.rs",project/"Cargo.toml",project/"Cargo.lock"]
    output={"kind":"retrieval-only development experiment","dataset":manifest,"config":run["config"],
        "policies":summaries,"paired_comparisons":paired,
        "graph_cases_with_edges":sum(1 for r in rows if r["policy"]==policies[0] and r["graph_edges"]>0),
        "artifact_sha256":{str(p.relative_to(project)):sha(p) for p in source_paths if p.exists()},
        "binary_sha256":sha(binary) if binary.exists() else None,
        "trace_sha256":sha(a.run/"traces.jsonl"),
        "answer_accuracy":None,"answerability_accuracy":None,"llm_tokens":None,
        "limitations":["No LLM; no generated-answer or sufficiency evaluation.",
            "Context uses whitespace words, not model tokens; excludes transport/serialization overhead.",
            "Candidate paragraphs are supplied per example; not open-domain large-vault retrieval.",
            "Title-mention graph is a lexical proxy, not a verified semantic knowledge graph.",
            "Adaptive scores and stopping threshold are hand-set heuristics, not calibrated belief probabilities.",
            "PPR uses preindexed outgoing title links, BM25 seeds, damping .85 and up to 64 iterations on the within-two-hop induced subgraph; it is not full HippoRAG 2 or DRIFT.",
            "Development sample; frozen configuration, no held-out test-set claim.",
            "Per-policy timing is local compute only and excludes indexing; no API latency."]}
    with (a.run/"evaluation.json").open("x") as f:json.dump(output,f,indent=2)
    with (a.run/"per_case_metrics.jsonl").open("x") as f:
        for r in rows:f.write(json.dumps(r)+"\n")
    lines=["# Note Lab retrieval experiment","",
        "Measured evidence retrieval only. No model was invoked; answer accuracy and LLM-token savings are unmeasured.","",
        f"Dataset: MuSiQue-Full v1.0 {manifest['split']}; {manifest['pair_count']} question groups / {manifest['case_count']} cases.",
        "Each case retains its own original candidate paragraphs. Gold labels are evaluator-only.","",
        "| Policy | Evidence recall, answerable | All required evidence, answerable | Mean passages, all | Mean context words, all |",
        "|---|---:|---:|---:|---:|"]
    for policy,s in summaries.items():
        an=s["answerable"];al=s["all_cases"]
        lines.append(f"| {policy} | {an['available_support_recall']:.3f} | {an['all_available_support']:.3f} | {al['mean_reads']:.2f} | {al['mean_context_words']:.1f} |")
    lines+=["","## Paired comparisons",""]
    for name,v in paired.items():
        lo,hi=v["paired_group_bootstrap_95_percentile_interval"]
        lines.append(f"- {name}: answerable evidence recall difference {v['answerable_recall_delta']:+.3f}; paired bootstrap 95% interval [{lo:+.3f}, {hi:+.3f}].")
    lines+=["","## Scope and limitations",""]+["- "+x for x in output["limitations"]]
    lines+=["","See evaluation.json for full metrics, configuration and artifact hashes; traces.jsonl for each action and evidence state.",""]
    (a.run/"REPORT.md").write_text("\n".join(lines))
    print("\n".join(lines[:13]))
if __name__=="__main__":main()
