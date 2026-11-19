#!/usr/bin/env python3
"""Run a frozen authored passage diagnostic through the real MCP process.

This measures known local regression cases, not held-out answer accuracy. The
caller provides an existing isolated notebook and writes a new output file.
"""
import argparse
import hashlib
import json
from pathlib import Path

from check_mcp import Client, ROOT


def run(binary, fixture_path, vault):
    fixture = json.loads(fixture_path.read_text())
    for name, text in fixture["notes"].items():
        assert (vault / name).read_bytes() == text.encode("utf-8"), name
    client = Client(binary, vault, modern=True)
    rows = []
    try:
        revision = client.call("vault_status")["graph_revision"]
        for case in fixture["cases"]:
            result = client.call("build_context", {
                "query": case["query"], "policy": "graph_fixed",
                "graph_revision": revision,
                "budget": {"max_passages": case["passages"],
                           "max_context_words": case["words"], "max_graph_hops": 2},
            })
            observed = set()
            for evidence in result["evidence"]:
                c = evidence["citation"]
                data = (vault / c["path"]).read_bytes()
                assert data[c["byte_start"]:c["byte_end"]].decode() == evidence["text"]
                lines = data.decode().splitlines()
                assert "\n".join(lines[c["line_start"]-1:c["line_end"]]).rstrip("\n") == evidence["text"].rstrip("\n")
                fetched = client.call("fetch", {"note_id": c["note_id"],
                    "block_id": c["block_id"], "graph_revision": revision})
                assert fetched["blocks"][0]["text"] == evidence["text"]
                if evidence["via"] is not None:
                    assert evidence["via"]["source_block_id"] in observed
                observed.add(c["block_id"])
            used = result["state"]["used_context_words"]
            assert used <= case["words"] and len(result["evidence"]) <= case["passages"]
            assert used == sum(len(e["text"].split()) + len(e["citation"]["title"].split()) for e in result["evidence"])
            texts = [e["text"] for e in result["evidence"]]
            found = [any(s in text for text in texts) for s in case["support"]]
            passed = all(found) and (not case.get("expect_empty") or not texts)
            rows.append({"id": case["id"], "passed": passed,
                "support_found": sum(found), "support_total": len(found),
                "words": used, "passages": len(texts),
                "response_json_bytes": len(json.dumps(result, ensure_ascii=False).encode()),
                "result": result})
    finally:
        client.close()
    return {"scope": fixture["description"], "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "fixture_sha256": hashlib.sha256(fixture_path.read_bytes()).hexdigest(),
        "graph_revision": revision, "cases_passed": sum(r["passed"] for r in rows),
        "cases_total": len(rows), "support_found": sum(r["support_found"] for r in rows),
        "support_total": sum(r["support_total"] for r in rows),
        "total_context_words": sum(r["words"] for r in rows), "cases": rows}


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("fixture", type=Path)
    p.add_argument("vault", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    assert a.vault.resolve().is_relative_to(ROOT / ".test-work")
    assert a.output.resolve().is_relative_to(ROOT / "artifacts")
    assert not a.output.exists(), "Keep previous runs immutable"
    report = run(a.binary.resolve(), a.fixture.resolve(), a.vault.resolve())
    a.output.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    print(f"{report['cases_passed']}/{report['cases_total']} cases; "
          f"{report['support_found']}/{report['support_total']} support strings; "
          f"{report['total_context_words']} context words")
    for row in report["cases"]:
        print(f"{row['id']}: {row['support_found']}/{row['support_total']} support, "
              f"{row['passages']} passages, {row['words']} words, pass={row['passed']}")
