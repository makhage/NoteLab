#!/usr/bin/env python3
"""Run the same read-only MCP calls against two note-lab-mcp binaries on ONE notebook
copy and compare every response. Usage: mcp_identity.py BASE_BIN NEW_BIN NOTEBOOK_COPY"""
import json, subprocess, sys, select, time

def run(binary, vault, plan):
    # The concise build_context handle counter is the line count of this log; reset it per run.
    import os
    log = os.path.join(vault, '.note-lab', 'retrieval-log.jsonl')
    if os.path.exists(log): os.remove(log)
    p = subprocess.Popen([binary, vault], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.DEVNULL, text=True, bufsize=1)
    seq = [0]
    def req(method, params):
        seq[0] += 1
        p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": seq[0], "method": method, "params": params}) + "\n")
        p.stdin.flush()
        deadline = time.monotonic() + 300
        while time.monotonic() < deadline:
            r, _, _ = select.select([p.stdout], [], [], 5)
            if not r: continue
            line = p.stdout.readline()
            if not line: break
            m = json.loads(line)
            if m.get("id") == seq[0]:
                return m
        raise SystemExit("no response for " + method)
    req("initialize", {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "ident", "version": "1"}})
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
    out = []
    ctx = {}
    for label, step in plan(lambda n, a: req("tools/call", {"name": n, "arguments": a}), req, ctx):
        out.append((label, step))
    p.stdin.close(); p.wait(timeout=30)
    return out

def plan(call, req, ctx):
    def c(label, name, args):
        r = call(name, args)
        return label, r
    yield "tools/list", req("tools/list", {})
    yield c("vault_status", "vault_status", {})
    r = call("list_notes", {"limit": 100})
    yield "list_notes", r
    sc = r["result"].get("structuredContent") or json.loads(r["result"]["content"][0]["text"])
    rev = sc["graph_revision"]; notes = sc["notes"]
    ids = [n["id"] for n in notes]
    yield c("list_notes p2", "list_notes", {"offset": 100, "limit": 100, "graph_revision": rev})
    yield c("list_pins", "list_pins", {})
    for q in ["notebook", "the graph of links", "memory index", "zzzz nothing matches", "Welcome"]:
        yield c("search:" + q, "search", {"query": q, "limit": 10})
    for q in ["notebook", 'path:a -the', "tag:#x OR link", '"the" line:1']:
        yield c("find_notes:" + q, "find_notes", {"query": q, "limit": 50})
    for i in (ids[0], ids[len(ids) // 2], ids[-1]):
        f = call("fetch", {"note_id": i}); yield "fetch " + i, f
        fs = f["result"].get("structuredContent") or json.loads(f["result"]["content"][0]["text"])
        yield c("fetch2 " + i, "fetch", {"note_id": i, "offset": 2, "limit": 3, "graph_revision": rev})
        bl = fs.get("blocks") or fs.get("passages") or []
        if bl:
            bid = bl[0].get("id") or bl[0].get("block_id") or bl[0].get("citation", {}).get("block_id")
            if bid: yield c("fetch-block " + i, "fetch", {"note_id": i, "block_id": bid})
        o = call("outline", {"note_id": i, "limit": 100}); yield "outline " + i, o
        os_ = o["result"].get("structuredContent") or json.loads(o["result"]["content"][0]["text"])
        secs = os_.get("sections") or []
        for s in secs[:3]:
            yield c("read_section " + s["id"], "read_section", {"note_id": i, "section_id": s["id"], "graph_revision": os_["graph_revision"], "max_words": 400})
        for inc in (False, True):
            for compact in (False, True):
                yield c(f"neighbors in={inc} compact={compact} {i}", "neighbors", {"note_id": i, "incoming": inc, "compact": compact, "limit": 50})
    a, b = ids[0], ids[len(ids) // 3]
    for d in ("outgoing", "incoming", "both"):
        yield c("find_path " + d, "find_path", {"source_note_id": a, "target_note_id": b, "graph_revision": rev, "direction": d})
    for j in range(1, 6):
        yield c(f"find_path {j}", "find_path", {"source_note_id": ids[j], "target_note_id": ids[-j], "graph_revision": rev, "direction": "both"})
    for pol in ("graph_fixed", "graph_links", "graph_notebook", "graph_budget", "graph_adaptive"):
        for q in ["how do notes link together", "memory notebook index"]:
            for det in ("concise", "full"):
                yield c(f"build_context {pol} {det} {q}", "build_context", {"query": q, "policy": pol, "detail": det})
    r = call("build_context", {"query": "notebook links", "detail": "concise"})
    yield "ctx concise", r
    txt = json.dumps(r)
    import re
    hs = sorted(set(re.findall(r"\bc\d+\.\d+\b", txt)))[:4]
    if hs: yield c("resolve", "resolve", {"handles": hs})
    yield c("map_communities", "map_communities", {"query": "notebook links"})

if __name__ == "__main__":
    base, new, vault = sys.argv[1:4]
    A = run(base, vault, plan); B = run(new, vault, plan)
    bad = 0
    for (la, ra), (lb, rb) in zip(A, B):
        ja, jb = json.dumps(ra, sort_keys=True), json.dumps(rb, sort_keys=True)
        if ja != jb:
            bad += 1
            print("DIFF", la, len(ja), len(jb))
            for i, (x, y) in enumerate(zip(ja, jb)):
                if x != y:
                    print("  at", i, ja[max(0, i - 80):i + 80], "|||", jb[max(0, i - 80):i + 80]); break
    total_bytes = sum(len(json.dumps(r)) for _, r in A)
    errs = [l for l, r in A if (r.get("result") or {}).get("isError") or "error" in r]
    print("calls returning an error (identical in both):", errs)
    print(f"{len(A)} calls compared, {bad} different, {total_bytes} response bytes compared")
    sys.exit(1 if bad else 0)
