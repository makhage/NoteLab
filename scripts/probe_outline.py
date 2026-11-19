#!/usr/bin/env python3
"""Measure scripted known-section navigation on frozen authored notes over real MCP.

This is a payload diagnostic, not a model navigation/answer-quality benchmark.
Both workflows start with the same known note ID and current graph revision.
"""
import argparse
import hashlib
import json
from pathlib import Path

from check_mcp import Client, ROOT


class MeasuredClient(Client):
    def __init__(self, *args, **kwargs):
        self.calls = []
        super().__init__(*args, **kwargs)

    def request(self, method, params):
        result = super().request(method, params)
        if method == "tools/call":
            self.calls.append({
                "tool": params["name"], "arguments": params["arguments"],
                "tool_result_json_bytes": len(json.dumps(result, ensure_ascii=False,
                    separators=(",", ":")).encode()),
            })
        return result

    def measured(self, words, source_bytes):
        return {"tool_calls": len(self.calls), "returned_source_words": words,
                "returned_source_bytes": source_bytes,
                "tool_result_json_bytes": sum(c["tool_result_json_bytes"] for c in self.calls),
                "calls": list(self.calls)}


def run(binary, fixture_path, vault):
    fixture = json.loads(fixture_path.read_text())
    for name, text in fixture["notes"].items():
        assert (vault / name).read_bytes() == text.encode(), name
    client = MeasuredClient(binary, vault, modern=True)
    rows = []
    try:
        listing = client.call("list_notes")
        rev = listing["graph_revision"]
        notes = {n["path"]: n for n in listing["notes"]}
        for case in fixture["cases"]:
            note = notes[case["path"]]
            raw = fixture["notes"][case["path"]].encode()
            expected = case["expected_source"].encode()
            start = raw.index(expected)
            assert raw.count(expected) == 1
            client.calls.clear()
            offset = 0
            covered = bytearray(len(raw))
            words = source_bytes = 0
            while True:
                result = client.call("fetch", {"note_id": note["id"], "offset": offset,
                    "limit": 20, "graph_revision": rev})
                for block in result["blocks"]:
                    lo, hi = block["byte_start"], block["byte_end"]
                    assert raw[lo:hi].decode() == block["text"]
                    covered[lo:hi] = b"\x01" * (hi - lo)
                    words += len(block["text"].split())
                    source_bytes += len(block["text"].encode())
                if result["next_offset"] is None:
                    break
                assert result["next_offset"] > offset
                offset = result["next_offset"]
            # Fetch deliberately omits separator whitespace between passages.
            assert all(covered[i] or chr(raw[i]).isspace()
                       for i in range(start, start + len(expected)))
            full = client.measured(words, source_bytes)

            client.calls.clear()
            first = client.call("outline", {"note_id": note["id"], "limit": 1,
                "graph_revision": rev})
            section = first["document"]
            for depth, title in enumerate(case["heading_path"]):
                # Reuse the first top-level heading when the first response contains it.
                available = first["sections"] if depth == 0 else []
                candidates = [s for s in available if s["title"] == title
                              and s["parent_id"] == section["id"]]
                offset = 0
                while not candidates:
                    children = client.call("outline", {"note_id": note["id"],
                        "parent_section_id": section["id"], "offset": offset,
                        "limit": 20, "graph_revision": rev})
                    candidates = [s for s in children["sections"] if s["title"] == title]
                    if children["next_offset"] is None:
                        break
                    offset = children["next_offset"]
                assert len(candidates) == 1, (case["id"], title)
                section = candidates[0]
            parts = []
            offset = words = source_bytes = 0
            while True:
                result = client.call("read_section", {"note_id": note["id"],
                    "section_id": section["id"], "graph_revision": rev, "offset": offset,
                    "include_children": True, "max_words": 600, "max_text_bytes": 12000})
                page = result["page"]
                assert page["source_words"] <= 600 and page["source_bytes"] <= 12000
                span = page["range"]
                assert raw[span["byte_start"]:span["byte_end"]].decode() == page["text"]
                parts.append(page["text"])
                words += page["source_words"]
                source_bytes += page["source_bytes"]
                if page["next_offset"] is None:
                    break
                assert page["next_offset"] > offset
                offset = page["next_offset"]
            assert "".join(parts).encode() == expected, case["id"]
            outline = client.measured(words, source_bytes)
            rows.append({"id": case["id"], "target_exact": True,
                "fetch_all": full, "outline_then_section": outline,
                "tool_result_byte_reduction_percent": round(100 * (1 -
                    outline["tool_result_json_bytes"] / full["tool_result_json_bytes"]), 2)})
    finally:
        client.close()
    return {"scope": fixture["description"],
        "measurement": "Canonical compact UTF-8 JSON of complete tools/call results, including content and structuredContent plus outline metadata; excludes transport envelopes, requests, schemas, initialization and shared note discovery. Source words count only returned body text. Not model tokens, latency, answer accuracy or a search-policy comparison.",
        "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "fixture_sha256": hashlib.sha256(fixture_path.read_bytes()).hexdigest(),
        "graph_revision": rev, "cases": rows}


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("binary", "fixture", "vault", "output"):
        p.add_argument(name, type=Path)
    a = p.parse_args()
    assert a.vault.resolve().is_relative_to(ROOT / ".test-work")
    assert a.output.resolve().is_relative_to(ROOT / "artifacts")
    assert not a.output.exists(), "Keep earlier measurements immutable"
    report = run(a.binary.resolve(), a.fixture.resolve(), a.vault.resolve())
    a.output.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    for row in report["cases"]:
        f, o = row["fetch_all"], row["outline_then_section"]
        print(f"{row['id']}: exact={row['target_exact']}; "
              f"result bytes {f['tool_result_json_bytes']} -> {o['tool_result_json_bytes']}; "
              f"calls {f['tool_calls']} -> {o['tool_calls']}; "
              f"source words {f['returned_source_words']} -> {o['returned_source_words']}")
