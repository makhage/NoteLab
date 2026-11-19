#!/usr/bin/env python3
"""Compare bounded explicit-link routing with paginated neighbor BFS over real MCP.

Authored topology diagnostic with known endpoints, not a model/quality benchmark.
The same executable, revision, directions and traversal budgets serve both methods.
"""
import argparse
from collections import deque
import hashlib
import json
from pathlib import Path

from check_mcp import ROOT
from probe_outline import MeasuredClient


def baseline(client, source, target, revision, direction, budget):
    parent = {source: None}
    queue = deque([(source, 0)])
    examined = 0

    def result(status):
        route, steps = [], []
        if status == "path_found":
            current = target
            route.append(current)
            while parent[current] is not None:
                previous, edge = parent[current]
                steps.append(edge)
                route.append(previous)
                current = previous
            route.reverse()
            steps.reverse()
        return {"status": status, "route": route, "steps": steps,
                "shortest_hops": len(steps) if route else None,
                "visited_nodes": len(parent), "examined_connections": examined}

    if source == target:
        return result("path_found")
    while queue:
        current, depth = queue.popleft()
        if depth >= budget["max_hops"]:
            continue
        directions = [False, True] if direction == "both" else [direction == "incoming"]
        for incoming in directions:
            offset = 0
            while True:
                page = client.call("neighbors", {"note_id": current, "incoming": incoming,
                    "limit": 100, "offset": offset, "graph_revision": revision})
                for edge in page["connections"]:
                    if examined == budget["max_examined_connections"]:
                        return result("connection_limit")
                    examined += 1
                    if edge["resolution"] != "resolved":
                        continue
                    following = edge["source_id"] if incoming else edge["target_id"]
                    if following in parent:
                        continue
                    if len(parent) == budget["max_visited_nodes"]:
                        return result("node_limit")
                    parent[following] = (current, edge)
                    if following == target:
                        return result("path_found")
                    queue.append((following, depth + 1))
                if page["next_offset"] is None:
                    break
                assert page["next_offset"] > offset
                offset = page["next_offset"]
    return result("no_path_within_hops")


def measurement(client):
    return {"tool_calls": len(client.calls),
            "tool_result_json_bytes": sum(c["tool_result_json_bytes"] for c in client.calls),
            "calls": list(client.calls)}


def run(binary, fixture_path, vault):
    fixture = json.loads(fixture_path.read_text())
    for name, text in fixture["notes"].items():
        assert (vault / name).read_bytes() == text.encode(), name
    assert {str(p.relative_to(vault)) for p in vault.rglob("*.md")} == set(fixture["notes"])
    client = MeasuredClient(binary, vault, modern=True)
    rows = []
    try:
        listing = client.call("list_notes", {"limit": 100})
        revision = listing["graph_revision"]
        notes = {n["path"]: n for n in listing["notes"]}
        while listing["next_offset"] is not None:
            listing = client.call("list_notes", {"offset": listing["next_offset"],
                "limit": 100, "graph_revision": revision})
            notes.update({n["path"]: n for n in listing["notes"]})
        for case in fixture["cases"]:
            source, target = notes[case["source"]]["id"], notes[case["target"]]["id"]
            budget = {"max_hops": case["max_hops"], "max_visited_nodes": 500,
                      "max_examined_connections": 5000, "max_result_bytes": 16000}
            direction = case.get("direction", "outgoing")
            client.calls.clear()
            before = baseline(client, source, target, revision, direction, budget)
            measured_before = measurement(client)
            client.calls.clear()
            after = client.call("find_path", {"source_note_id": source, "target_note_id": target,
                "graph_revision": revision, "direction": direction, "budget": budget})
            measured_after = measurement(client)
            assert after["graph_revision"] == revision
            assert after["status"] == before["status"], case["id"]
            assert after["shortest_hops"] == before["shortest_hops"] == case["expected_hops"], case["id"]
            assert [n["id"] for n in after["nodes"]] == before["route"], case["id"]
            assert after["visited_nodes"] == before["visited_nodes"]
            assert after["examined_connections"] == before["examined_connections"]
            assert after["found"] == (case["expected_hops"] is not None)
            assert len(json.dumps(after, ensure_ascii=False, separators=(",", ":")).encode()) <= budget["max_result_bytes"]
            # Verify each location against the baseline's full Connection and the
            # frozen original source, without adding unmeasured follow-up calls.
            for step, edge in zip(after["steps"], before["steps"], strict=True):
                source_note = after["nodes"][step["source_node"]]
                target_note = after["nodes"][step["target_node"]]
                assert source_note["id"] == edge["source_id"]
                assert target_note["id"] == edge["target_id"]
                assert source_note["revision"] == edge["source_revision"]
                assert step["connection_id"] == edge["id"]
                for key in ("byte_start", "byte_end", "line", "provenance", "relation", "source_block_id"):
                    assert step[key] == edge[key]
                raw = fixture["notes"][source_note["path"]].encode()
                assert hashlib.sha256(raw).hexdigest() == source_note["revision"]
                citation = raw[step["byte_start"]:step["byte_end"]].decode()
                # Connection ranges follow the pinned parser's start-event span;
                # wiki spans can omit the final delimiter. Verify the full intended
                # link at the start and a range inside it covering its destination.
                intended = f"[[{edge['target_text']}]]".encode()
                start, end = step["byte_start"], step["byte_end"]
                assert raw[start:start + len(intended)] == intended
                assert start < end <= start + len(intended)
                assert edge["target_text"] in citation
            b, a = measured_before["tool_result_json_bytes"], measured_after["tool_result_json_bytes"]
            rows.append({"id": case["id"], "correct_route_and_citations": True,
                "status": after["status"], "shortest_hops": after["shortest_hops"],
                "visited_nodes": after["visited_nodes"], "examined_connections": after["examined_connections"],
                "neighbor_bfs": measured_before, "find_path": measured_after,
                "tool_result_byte_reduction_percent": round(100 * (1 - a / b), 2) if b else None})
    finally:
        client.close()
    return {"scope": fixture["description"],
        "measurement": "Canonical compact UTF-8 JSON of complete tools/call results, including structuredContent and compatibility content. Excludes transport envelopes, requests, schemas, initialization and shared endpoint discovery. Neighbor BFS pages at 100 records; complete returned pages count even when traversal stops mid-page. Same graph, directions and traversal budgets. No model tokens, wall-clock latency, public retrieval or generated-answer accuracy measured. Self-route needs zero baseline calls.",
        "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "fixture_sha256": hashlib.sha256(fixture_path.read_bytes()).hexdigest(),
        "graph_revision": revision, "cases": rows}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("binary", "fixture", "vault", "output"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    assert args.vault.resolve().is_relative_to(ROOT / ".test-work")
    assert args.output.resolve().is_relative_to(ROOT / "artifacts")
    assert not args.output.exists(), "Keep earlier measurements immutable"
    report = run(args.binary.resolve(), args.fixture.resolve(), args.vault.resolve())
    args.output.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    for row in report["cases"]:
        before, after = row["neighbor_bfs"], row["find_path"]
        print(f"{row['id']}: verified={row['correct_route_and_citations']}; "
              f"bytes {before['tool_result_json_bytes']} -> {after['tool_result_json_bytes']}; "
              f"calls {before['tool_calls']} -> {after['tool_calls']}")
