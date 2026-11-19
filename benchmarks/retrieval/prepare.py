#!/usr/bin/env python3
"""Dataset plumbing only. Original retrieval algorithms live in Rust.
Split raw labels from allowed inputs BEFORE retrieval; preserve MuSiQue-Full pairs.
"""
import argparse, collections, hashlib, json, pathlib, random, zipfile

def digest(path):
    h=hashlib.sha256()
    with open(path,"rb") as f:
        for b in iter(lambda:f.read(1024*1024),b""): h.update(b)
    return h.hexdigest()

def sanitize(rows, seed):
    inputs, gold = [], []
    for n,row in enumerate(rows):
        case_id=f"case-{n:05d}"
        docs=list(row["paragraphs"])
        rng=random.Random(f"{seed}:{row['id']}:{row['answerable']}")
        rng.shuffle(docs)
        public=[]; supports=[]; source_indices={}
        for i,d in enumerate(docs):
            doc_id=f"doc-{i:03d}"
            public.append({"id":doc_id,"title":d["title"],"text":d["paragraph_text"]})
            source_indices[doc_id]=d["idx"]
            if d["is_supporting"]: supports.append(doc_id)
        inputs.append({"case_id":case_id,"question":row["question"],"documents":public})
        gold.append({"case_id":case_id,"group_id":row["id"],"answerable":row["answerable"],
            "support_ids":supports,"answer":row["answer"],"answer_aliases":row["answer_aliases"],
            "hop_type":row["id"].split("__")[0],"source_indices":source_indices})
    return inputs,gold

def select_keys(keys, pair_count, seed):
    strata=collections.defaultdict(list)
    for key in keys:
        strata[key.split("__")[0]].append(key)
    for keys in strata.values():
        keys.sort(key=lambda k:hashlib.sha256(f"{seed}:{k}".encode()).hexdigest())
    selected=[]
    # Round-robin strata gives coverage of rare reasoning shapes without gold-dependent policy tuning.
    while len(selected)<pair_count:
        progress=False
        for shape in sorted(strata):
            if strata[shape] and len(selected)<pair_count:
                selected.append(strata[shape].pop(0));progress=True
        if not progress: raise ValueError("not enough question groups")
    return selected

def select_groups(groups, pair_count, seed):
    rows=[]
    for key in select_keys(groups, pair_count, seed):
        pair=groups[key]
        if len(pair)!=2 or {r["answerable"] for r in pair}!={True,False}:
            raise ValueError(f"not an answerable/unanswerable pair: {key}")
        rows.extend(sorted(pair,key=lambda r:r["answerable"]))
    return rows

def main():
    p=argparse.ArgumentParser()
    p.add_argument("archive",type=pathlib.Path);p.add_argument("output",type=pathlib.Path)
    p.add_argument("--split",choices=["train","dev"],required=True)
    p.add_argument("--pairs",type=int,required=True);p.add_argument("--seed",type=int,default=20261116)
    p.add_argument("--exclude-manifest",type=pathlib.Path,action="append",default=[],help="Exclude every source group already used in these frozen manifests")
    a=p.parse_args()
    if a.pairs<1: p.error("--pairs must be positive")
    # Read only a known member; no archive path extraction.
    member=f"data/musique_full_v1.0_{a.split}.jsonl"
    groups=collections.defaultdict(list)
    exclusions=set()
    for path in a.exclude_manifest:
        prior=json.loads(path.read_text())
        if prior["dataset"]!="MuSiQue-Full v1.0" or prior["split"]!=a.split:
            raise ValueError("exclusion manifest must describe the same dataset and split")
        exclusions.update(prior["source_groups"])
    with zipfile.ZipFile(a.archive) as z:
        with z.open(member) as f:
            keys={json.loads(line)["id"] for line in f}
        wanted=set(select_keys(keys-exclusions,a.pairs,a.seed))
        assert not wanted&exclusions
        with z.open(member) as f:
            for line in f:
                row=json.loads(line)
                if row["id"] in wanted: groups[row["id"]].append(row)
    rows=select_groups(groups,a.pairs,a.seed)
    inputs,gold=sanitize(rows,a.seed)
    a.output.mkdir() # exclusive: never silently replace a frozen dataset
    for name,records in (("inputs.jsonl",inputs),("gold.jsonl",gold)):
        with (a.output/name).open("x") as f:
            for row in records:f.write(json.dumps(row,ensure_ascii=False,sort_keys=True)+"\n")
    manifest={"schema_version":1,"dataset":"MuSiQue-Full v1.0","split":a.split,
        "archive_source":"https://drive.google.com/file/d/1tGdADlNjWFaHLeZZGShh2IRcpO6Lv24h/view",
        "upstream":"https://github.com/stonybrooknlp/musique",
        "license":"CC BY 4.0","archive_sha256":digest(a.archive),"archive_member":member,
        "sample_seed":a.seed,"selection":"SHA256 order within hop-shape strata; round-robin",
        "pair_count":a.pairs,"case_count":len(inputs),
        "hop_shape_pair_counts":dict(collections.Counter(r["id"].split("__")[0] for r in rows[::2])),
        "source_groups":[r["id"] for r in rows[::2]],
        "inputs_sha256":digest(a.output/"inputs.jsonl"),"gold_sha256":digest(a.output/"gold.jsonl"),
        "boundary":"Each case keeps its original 20 candidate paragraphs; no pooled corpus.",
        "planner_fields":["case_id","question","documents.id","documents.title","documents.text"],
        "sampling_status":"development subset; not an official leaderboard score"}
    manifest["excluded_manifests"]=[{"path":str(path.resolve()),"sha256":digest(path)} for path in a.exclude_manifest]
    manifest["excluded_group_count"]=len(exclusions)
    with (a.output/"manifest.json").open("x") as f:json.dump(manifest,f,indent=2)
    print(json.dumps({"cases":len(inputs),"pairs":a.pairs,"output":str(a.output)}))
if __name__=="__main__":main()
