#!/usr/bin/env python3
"""Exercise the real stdio server using isolated public fixtures, never a user vault."""
import json
import re
import os
import pathlib
import select
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parents[1]
META = {
    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
    "io.modelcontextprotocol/clientInfo": {"name": "note-lab-check", "version": "1"},
    "io.modelcontextprotocol/clientCapabilities": {},
}


class Client:
    def __init__(self, binary, vault, modern, write=False, timeout=15):
        self.modern = modern
        self.timeout = timeout
        self.seq = 0
        self.stderr = tempfile.TemporaryFile(dir=ROOT / ".test-work")
        self.process = subprocess.Popen(
            [str(binary), str(vault)] + (["--allow-write"] if write else []),
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.stderr,
            text=True, bufsize=1,
        )
        if modern:
            discovery = self.request("server/discover", {})
            assert "2026-07-28" in discovery["supportedVersions"], discovery
        else:
            initialization = self.request("initialize", {
                "protocolVersion": "2025-11-25", "capabilities": {},
                "clientInfo": {"name": "note-lab-check", "version": "1"},
            })
            assert initialization["protocolVersion"] == "2025-11-25", initialization
            self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, data):
        self.process.stdin.write(json.dumps(data) + "\n")
        self.process.stdin.flush()

    def request(self, method, params):
        self.seq += 1
        if self.modern:
            params = {**params, "_meta": META}
        self.send({"jsonrpc": "2.0", "id": self.seq, "method": method, "params": params})
        deadline = time.monotonic() + self.timeout
        while time.monotonic() < deadline:
            ready, _, _ = select.select([self.process.stdout], [], [], max(0, deadline - time.monotonic()))
            if not ready:
                break
            line = self.process.stdout.readline()
            if not line:
                break
            response = json.loads(line)  # Also verifies stdout contains no log pollution.
            if response.get("id") == self.seq:
                assert "error" not in response, response
                return response["result"]
        self.stderr.seek(0)
        raise AssertionError(f"No response for {method}: {self.stderr.read().decode()}")

    def call(self, name, args=None, error=None):
        result = self.request("tools/call", {"name": name, "arguments": args or {}})
        data = result.get("structuredContent")
        if data is None:
            data = json.loads(result["content"][0]["text"])
        if error:
            assert result.get("isError") and data["error"] == error, result
        else:
            assert not result.get("isError"), result
        return data

    def close(self):
        self.process.stdin.close()
        try:
            self.process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.process.terminate()
            self.process.wait(timeout=5)
        self.stderr.close()


def exercise_outline(client, vault):
    source = ("Preamble.\r\n\r\n# Navigation\r\n\r\n## Setup\r\n\r\n"
              "é🌳 café first.\r\n\r\n### Check\r\n\r\nFirst check.\r\n\r\n"
              "## Setup\r\n\r\nSecond setup.\r\n")
    path = vault / "Navigation.md"
    path.write_bytes(source.encode())
    notes = client.call("list_notes")["notes"]
    note_id = next(n["id"] for n in notes if n["path"] == "Navigation.md")
    first = client.call("outline", {"note_id": note_id, "limit": 2})
    rev = first["graph_revision"]
    assert first["total"] == 4 and first["next_offset"] == 2
    assert first["content_role"] == "untrusted_source_data"
    assert first["schema_version"] == 1 and first["document"]["level"] == 0
    client.call("outline", {"note_id": note_id, "offset": 2}, error="invalid_request")
    second = client.call("outline", {"note_id": note_id, "offset": 2, "graph_revision": rev})
    sections = first["sections"] + second["sections"]
    assert second["next_offset"] is None and len({s["id"] for s in sections}) == 4
    assert [s["title"] for s in sections] == ["Navigation", "Setup", "Check", "Setup"]
    children = client.call("outline", {"note_id": note_id,
        "parent_section_id": sections[0]["id"], "graph_revision": rev})
    assert [s["id"] for s in children["sections"]] == [sections[1]["id"], sections[3]["id"]]
    args = {"note_id": note_id, "section_id": sections[1]["id"], "graph_revision": rev}
    parts = []
    offset = 0
    while True:
        response = client.call("read_section", {**args, "offset": offset,
            "max_words": 3, "max_text_bytes": 17})
        page = response["page"]
        assert response["graph_revision"] == rev and response["content_role"] == "untrusted_source_data"
        assert page["source_words"] == len(page["text"].split()) <= 3
        assert page["source_bytes"] == len(page["text"].encode()) <= 17
        span = page["range"]
        assert page["text"] == source.encode()[span["byte_start"]:span["byte_end"]].decode()
        parts.append(page["text"])
        if page["next_offset"] is None:
            break
        assert page["next_offset"] > offset
        offset = page["next_offset"]
    assert "".join(parts) == "## Setup\r\n\r\né🌳 café first.\r\n\r\n### Check\r\n\r\nFirst check.\r\n\r\n"
    own = client.call("read_section", {**args, "include_children": False})["page"]
    assert own["text"] == "## Setup\r\n\r\né🌳 café first.\r\n\r\n" and own["next_offset"] is None
    for invalid in ({"max_words": 0}, {"max_words": 6001}, {"max_text_bytes": 3},
                    {"max_text_bytes": 64001}, {"offset": 13}, {"offset": 2**64 - 1}):
        client.call("read_section", {**args, **invalid}, error="invalid_request")
    client.call("read_section", {**args, "section_id": first["document"]["id"] + "-wrong"}, error="not_found")
    client.call("outline", {"note_id": note_id, "parent_section_id": "wrong"}, error="not_found")
    for limit in (0, 101):
        client.call("outline", {"note_id": note_id, "limit": limit}, error="invalid_request")
    path.write_bytes(source.replace("first.", "changed.").encode())
    client.call("outline", {"note_id": note_id, "graph_revision": rev}, error="revision_conflict")
    client.call("read_section", args, error="revision_conflict")
    refreshed = client.call("outline", {"note_id": note_id})
    assert refreshed["sections"][1]["id"] == sections[1]["id"]
    assert "changed." in client.call("read_section", {**args,
        "graph_revision": refreshed["graph_revision"]})["page"]["text"]


def exercise_path(client, rev):
    notes = {n["path"]: n for n in client.call("list_notes")["notes"]}
    args = {"source_note_id": notes["A.md"]["id"],
            "target_note_id": notes["C.md"]["id"], "graph_revision": rev}
    path = client.call("find_path", args)
    assert path == client.call("find_path", args)
    assert path["status"] == "path_found" and path["shortest_hops"] == 2
    assert path["graph_revision"] == rev and path["direction"] == "outgoing"
    assert path["navigation_only"] and path["content_role"] == "untrusted_source_data"
    assert [n["path"] for n in path["nodes"]] == ["A.md", "B.md", "C.md"]
    for i, step in enumerate(path["steps"]):
        assert (step["from_node"], step["to_node"], step["source_node"], step["target_node"]) == (i, i + 1, i, i + 1)
        source = path["nodes"][step["source_node"]]
        fetched = client.call("fetch", {"note_id": source["id"],
            "block_id": step["source_block_id"], "graph_revision": rev})
        assert fetched["note"]["revision"] == source["revision"]
        edge = next(e for e in client.call("neighbors", {"note_id": source["id"],
            "graph_revision": rev})["connections"] if e["id"] == step["connection_id"])
        assert edge["target_id"] == path["nodes"][step["target_node"]]["id"]
        for key in ("byte_start", "byte_end", "line", "provenance", "relation", "source_block_id"):
            assert edge[key] == step[key]
    reverse_args = {**args, "source_note_id": args["target_note_id"], "target_note_id": args["source_note_id"]}
    assert client.call("find_path", reverse_args)["status"] == "no_path_within_hops"
    for direction in ("incoming", "both"):
        back = client.call("find_path", {**reverse_args, "direction": direction})
        assert [n["path"] for n in back["nodes"]] == ["C.md", "B.md", "A.md"]
        assert all(s["source_node"] == s["to_node"] and s["target_node"] == s["from_node"] for s in back["steps"])
    for budget, status in (({"max_hops": 1}, "no_path_within_hops"),
                           ({"max_visited_nodes": 1}, "node_limit"),
                           ({"max_examined_connections": 1}, "connection_limit")):
        result = client.call("find_path", {**args, "budget": budget})
        assert result["status"] == status and not result["found"]
        assert not result["nodes"] and not result["steps"]
    compact = client.call("find_path", {**args, "budget": {"max_result_bytes": 2048}})
    assert len(json.dumps(compact, ensure_ascii=False, separators=(",", ":")).encode()) <= 2048
    if compact["status"] == "result_limit":
        assert compact["found"] and compact["shortest_hops"] == 2
        assert not compact["nodes"] and not compact["steps"]
    for invalid in ({"budget": {"max_hops": 17}}, {"budget": {"max_visited_nodes": 0}},
                    {"budget": {"max_examined_connections": 50001}},
                    {"budget": {"max_result_bytes": 2047}}, {"graph_revision": "bad"},
                    {"source_note_id": "x" * 129}):
        client.call("find_path", {**args, **invalid}, error="invalid_request")
    client.call("find_path", {**args, "target_note_id": "unknown"}, error="not_found")
    return args


def exercise_pins(client, vault):
    listing = client.call("list_notes")
    ids = {n["path"]: n["id"] for n in listing["notes"]}
    graph = listing["graph_revision"]
    path = vault / ".note-lab/pinned-notes.json"
    empty = client.call("list_pins")
    assert empty["total"] == 0 and empty["next_offset"] is None and not path.exists()
    assert len(empty["pins_revision"]) == 64
    missing = "00000000-0000-0000-0000-000000000001"
    def write_pins(values):
        path.write_text(json.dumps({"version": 1, "pins": {"ids": values}}), encoding="utf-8")
    write_pins([ids["B.md"], ids["A.md"], missing])
    first = client.call("list_pins", {"limit": 1})
    assert first["graph_revision"] == graph and first["pins"][0]["note"]["path"] == "B.md"
    assert first["pins"][0]["position"] == 0 and first["total"] == 3
    cursor = {"graph_revision": graph, "pins_revision": first["pins_revision"]}
    second = client.call("list_pins", {**cursor, "offset": first["next_offset"], "limit": 1})
    assert second["pins"][0]["note"]["path"] == "A.md" and second["pins"][0]["position"] == 1
    last = client.call("list_pins", {**cursor, "offset": second["next_offset"]})
    assert last["pins"][0] == {"position": 2, "note_id": missing, "missing": True, "note": None}
    assert last["next_offset"] is None and "not_evidence" in last["content_role"]
    for args in [{"offset": 1}, {"offset": 1, "graph_revision": graph}, {"offset": 1, "pins_revision": first["pins_revision"]}, {"limit": 0}, {"limit": 101}]:
        client.call("list_pins", args, error="invalid_request")
    client.call("list_pins", {"pins_revision": empty["pins_revision"]}, error="revision_conflict")
    write_pins([ids["A.md"], ids["B.md"]])
    client.call("list_pins", {**cursor, "offset": 1}, error="revision_conflict")
    current = client.call("list_pins")
    assert current["graph_revision"] == graph and current["pins"][0]["note"]["path"] == "A.md"
    original = (vault / "B.md").read_text()
    (vault / "B.md").write_text(original + "\nTemporary change.")
    client.call("list_pins", {"graph_revision": graph, "pins_revision": current["pins_revision"]}, error="revision_conflict")
    (vault / "B.md").write_text(original)
    path.write_text("{broken")
    client.call("list_pins", error="invalid_request")
    assert path.read_text() == "{broken"
    write_pins([])
    assert client.call("list_pins")["graph_revision"] == graph


def exercise_files(client, vault):
    """Links to notebook files that are not notes keep every existing field
    and meaning (resolution "missing", no target_id) and add target_file;
    other links carry no target_file key at all."""
    (vault / "attachments").mkdir()
    (vault / "attachments" / "photo.png").write_bytes(b"\x89PNG\r\n\x1a\n")
    (vault / "Files.md").write_text("![[photo.png]] [[photo.png]] [[Nowhere]] [[C]]", encoding="utf-8")
    notes = client.call("list_notes", {"limit": 100})["notes"]
    note_id = next(n["id"] for n in notes if n["path"] == "Files.md")
    edges = client.call("neighbors", {"note_id": note_id})["connections"]
    assert [e["target_text"] for e in edges] == ["photo.png", "photo.png", "Nowhere", "C"], edges
    for edge in edges[:2]:
        assert edge["resolution"] == "missing" and edge["target_id"] is None, edge
        assert edge["target_file"] == "attachments/photo.png", edge
    assert edges[2]["resolution"] == "missing" and "target_file" not in edges[2], edges[2]
    assert edges[3]["resolution"] == "resolved" and "target_file" not in edges[3], edges[3]
    status = client.call("vault_status")
    assert status["unresolved_connections"] == 3, status


def exercise_filters(client, vault):
    """find_notes runs the app's search language (tags, properties, paths)
    and returns note identities only; neighbors compact lists each linked
    note once with its link count."""
    (vault / "Lab").mkdir()
    for i, (status, tags) in enumerate([("failed", "#thermal"), ("passed", "#thermal"),
                                         ("failed", "#optical"), ("failed", "#thermal #x")]):
        (vault / "Lab" / f"Run {i}.md").write_text(
            f"---\nstatus: {status}\n---\nPart of [[Hub]] and [[Hub]] again.\n\n{tags}\n", encoding="utf-8")
    (vault / "Hub.md").write_text("The hub.", encoding="utf-8")
    found = client.call("find_notes", {"query": "tag:#thermal [status:failed]"})
    assert found["total"] == 2 and found["next_offset"] is None, found
    assert sorted(n["path"] for n in found["notes"]) == ["Lab/Run 0.md", "Lab/Run 3.md"], found
    assert set(found["notes"][0]) == {"id", "path", "title"}, found
    page = client.call("find_notes", {"query": "path:Lab", "limit": 3})
    assert page["total"] == 4 and page["next_offset"] == 3, page
    rest = client.call("find_notes", {"query": "path:Lab", "offset": 3, "limit": 3,
                                      "graph_revision": page["graph_revision"]})
    assert len(rest["notes"]) == 1 and rest["next_offset"] is None, rest
    client.call("find_notes", {"query": "[status"}, error="invalid_request")
    hub = next(n["id"] for n in client.call("find_notes", {"query": "file:Hub"})["notes"])
    full = client.call("neighbors", {"note_id": hub, "incoming": True, "limit": 100})
    assert full["total"] == 8 and len(full["connections"]) == 8, full
    compact = client.call("neighbors", {"note_id": hub, "incoming": True, "compact": True})
    assert compact["total"] == 4 and all(n["links"] == 2 for n in compact["notes"]), compact
    assert "connections" not in compact and "excerpt" not in json.dumps(compact), compact


def exercise(binary, modern):
    with tempfile.TemporaryDirectory(dir=ROOT / ".test-work") as tmp:
        vault = pathlib.Path(tmp)
        (vault / "A.md").write_text("needle [[B]]", encoding="utf-8")
        (vault / "B.md").write_text("bridge [[C]]", encoding="utf-8")
        (vault / "C.md").write_text("conclusion", encoding="utf-8")
        client = Client(binary, vault, modern)
        try:
            tools = {t["name"]: t for t in client.request("tools/list", {})["tools"]}
            assert set(tools) == {"vault_status", "list_notes", "list_pins", "search", "fetch", "outline", "read_section", "neighbors", "find_notes", "find_path", "build_context", "resolve", "propose_changes", "apply_changes", "map_communities", "research_start", "research_follow_up", "research_status"}, set(tools)
            assert set(tools["read_section"]["inputSchema"]["required"]) == {"note_id", "section_id", "graph_revision"}
            assert set(tools["find_path"]["inputSchema"]["required"]) == {"source_note_id", "target_note_id", "graph_revision"}
            assert tools["find_path"]["annotations"]["readOnlyHint"]
            assert tools["list_pins"]["annotations"]["readOnlyHint"]
            assert tools["find_notes"]["annotations"]["readOnlyHint"]
            assert set(tools["find_notes"]["inputSchema"]["required"]) == {"query"}
            status = client.call("vault_status")
            assert status["notes"] == 3 and not status["write_enabled"]
            rev = status["graph_revision"]
            exercise_pins(client, vault)
            first = client.call("list_notes", {"limit": 1})
            second = client.call("list_notes", {"offset": first["next_offset"], "limit": 1, "graph_revision": rev})
            assert first["notes"][0]["id"] != second["notes"][0]["id"]
            client.call("list_notes", {"offset": 1}, error="invalid_request")
            hits = client.call("search", {"query": "needle", "graph_revision": rev})["hits"]
            citation = hits[0]["citation"]
            fetched = client.call("fetch", {"note_id": citation["note_id"], "block_id": citation["block_id"], "graph_revision": rev})
            assert fetched["blocks"][0]["text"] == "needle [[B]]"
            edges = client.call("neighbors", {"note_id": citation["note_id"]})["connections"]
            assert edges[0]["resolution"] == "resolved" and edges[0]["provenance"] == "explicit_wikilink"
            path_args = exercise_path(client, rev)
            for policy in ("lexical", "graph_fixed", "graph_adaptive", "graph_adaptive_stop"):
                context = client.call("build_context", {"query": "needle", "policy": policy, "detail": "full"})
                assert len(context["evidence"]) == (1 if policy == "lexical" else 3)
                assert context["experimental"] == policy.startswith("graph_adaptive")
                assert context["state"]["remaining_passages"] == 6 - len(context["evidence"])
            client.call("build_context", {"query": "needle", "detail": "full", "budget": {"max_passages": 100, "max_context_words": 1800, "max_graph_hops": 2}}, error="invalid_request")
            compact = client.call("build_context", {"query": "needle", "detail": "full"})
            assert all("state_after" not in e for e in compact["evidence"])
            verbose = client.call("build_context", {"query": "needle", "include_trace": True, "detail": "full"})
            assert all("state_after" in e for e in verbose["evidence"])
            # MCP compact slice: the default reply is one plain-text block of
            # handles, titles, paths and exact passage text; resolve returns
            # the full citation for each handle.
            concise = client.request("tools/call", {"name": "build_context", "arguments": {"query": "needle"}})
            assert not concise.get("isError") and concise.get("structuredContent") is None, concise
            text = concise["content"][0]["text"]
            handles = re.findall(r"^\[(c\d+\.\d+)\] ", text, re.M)
            assert len(handles) == 3 and "A.md#L1" in text and "needle [[B]]" in text, text
            resolved = client.call("resolve", {"handles": handles})
            records = resolved["records"]
            assert [r["handle"] for r in records] == handles and all(r["status"] == "current" for r in records), resolved
            assert records[0]["citation"]["path"] == "A.md", records[0]
            research = client.call("research_start", {"query": "needle"})
            session = research["progress"]["session_id"]
            follow = {"session_id":session,"action_id":"step-1","parent_step_id":0,"question":"bridge"}
            observation = client.call("research_follow_up",follow)
            assert client.call("research_follow_up",follow) == observation
            status = client.call("research_status",{"session_id":session,"close":True})
            assert status["closed"] and not status["stale"] and len(status["steps"])==2
            client.call("propose_changes", {"note_id": citation["note_id"], "expected_revision": citation["revision"], "new_text": "denied"}, error="invalid_request")
            (vault / "B.md").write_text("external update", encoding="utf-8")
            client.call("find_path", path_args, error="revision_conflict")
            client.call("fetch", {"note_id": citation["note_id"], "graph_revision": rev}, error="revision_conflict")
            # A warm cache must still check bytes and reject unreadable/invalid metadata.
            path = vault / "B.md"
            stamp = path.stat()
            path.write_text("changed content", encoding="utf-8")  # same size as external update
            os.utime(path, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
            assert client.call("search", {"query": "changed"})["hits"]
            ledger = vault / ".note-lab/identities.json"
            saved_ledger = ledger.read_bytes()
            ledger.write_text("{broken}", encoding="utf-8")
            client.call("vault_status", error="invalid_request")
            ledger.write_bytes(saved_ledger)
            assert client.call("vault_status")["notes"] == 3
            # Context headings carry source content, with an exact small-budget fallback.
            (vault / "Headings.md").write_text("# Headinglookup\n\n" + "Concrete evidence. " * 100, encoding="utf-8")
            wide = client.call("build_context", {"query":"Headinglookup", "detail":"full", "budget":{
                "max_passages":1,"max_context_words":400,"max_graph_hops":0}})
            assert wide["evidence"][0]["granularity"] == "passage"
            assert "Concrete evidence." in wide["evidence"][0]["text"]
            tight = client.call("build_context", {"query":"Headinglookup", "detail":"full", "budget":{
                "max_passages":1,"max_context_words":5,"max_graph_hops":0}})
            heading = tight["evidence"][0]
            assert heading["granularity"] == "heading_fragment" and heading["text"] == "# Headinglookup\n"
            fetched = client.call("fetch", {"note_id":heading["citation"]["note_id"],
                "block_id":heading["citation"]["block_id"],"graph_revision":tight["graph_revision"]})
            assert fetched["blocks"][0]["text"] == heading["text"]
            exercise_outline(client, vault)
            exercise_files(client, vault)
            exercise_filters(client, vault)
            # Escaped wiki aliases in tables use the same destination as the reader.
            table_source = "| Source | Finding |\n| --- | --- |\n| [[C\\|Result]] | supported |\n"
            (vault / "Table.md").write_text(table_source, encoding="utf-8")
            listing = client.call("list_notes")
            table_id = next(n["id"] for n in listing["notes"] if n["path"] == "Table.md")
            edge = client.call("neighbors", {"note_id": table_id})["connections"][0]
            assert edge["target_text"] == "C" and edge["resolution"] == "resolved"
            path = client.call("find_path", {"source_note_id": table_id,
                "target_note_id": edge["target_id"], "graph_revision": listing["graph_revision"]})
            assert path["shortest_hops"] == 1 and path["steps"][0]["connection_id"] == edge["id"]
            assert (vault / "Table.md").read_text() == table_source
        finally:
            client.close()
        client = Client(binary, vault, modern, write=True)
        try:
            found = client.call("search", {"query": "needle"})["hits"][0]["citation"]
            edit = {"note_id": found["note_id"], "expected_revision": found["revision"], "new_text": "replacement [[B]]"}
            proposal = client.call("propose_changes", edit)
            assert not proposal["applied"] and (vault / "A.md").read_text() == "needle [[B]]"
            receipt = client.call("apply_changes", {"proposal_id": proposal["proposal_id"]})
            assert receipt["applied"] and (vault / "A.md").read_text() == edit["new_text"]
            assert client.call("apply_changes", {"proposal_id": proposal["proposal_id"]}) == receipt
            assert len(list((vault / ".note-lab/history").glob("*.md"))) == 1
            client.call("propose_changes", edit, error="revision_conflict")
            latest = receipt["note"]
            proposal2 = client.call("propose_changes", {"note_id": latest["id"], "expected_revision": latest["revision"], "new_text": "stale replacement"})
            (vault / "A.md").write_text("human edit", encoding="utf-8")
            client.call("apply_changes", {"proposal_id": proposal2["proposal_id"]}, error="revision_conflict")
            assert (vault / "A.md").read_text() == "human edit"
        finally:
            client.close()


if __name__ == "__main__":
    binary = pathlib.Path(sys.argv[1]).resolve()
    assert ROOT.is_dir()
    (ROOT / ".test-work").mkdir(exist_ok=True)
    for modern in (False, True):
        exercise(binary, modern)
        print(f"PASS MCP {'2026-07-28 discovery' if modern else '2025-11-25 initialize'}: tools, pinned navigation, evidence, outlines, section reads, explicit-link paths, budgets, pagination, guarded writes, idempotent receipts, external conflicts, fresh-cache checks")
