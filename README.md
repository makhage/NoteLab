<h1 align="center">Note Lab</h1>

<p align="center">
  <strong>A native Markdown notebook whose knowledge graph gives AI agents the notes they need — and nothing else.</strong>
</p>

<p align="center">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-1.90-b7410e?logo=rust&logoColor=white">
  <img alt="macOS" src="https://img.shields.io/badge/macOS-Apple%20Silicon-111111?logo=apple&logoColor=white">
  <img alt="MCP" src="https://img.shields.io/badge/MCP-stdio%20server-4b5563">
  <img alt="License" src="https://img.shields.io/badge/license-MIT-2e7d32">
</p>

<p align="center">
  <a href="#why-note-lab">Why</a> ·
  <a href="#connect-an-ai-agent">Connect an agent</a> ·
  <a href="#how-it-saves-context">How it works</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="#the-app">The app</a> ·
  <a href="#build-from-source">Build</a>
</p>

---

Your notes are plain Markdown files linked with `[[wiki links]]`. Note Lab turns those links into a
knowledge graph and serves it to AI agents over the Model Context Protocol (MCP). When an agent
asks a question, Note Lab walks the graph to find the connected notes that answer it and returns
only the passages that matter, each with an exact citation. Agents spend their context on evidence
instead of on search results, metadata and whole files.

No embeddings, no model calls, no network and no API keys: every signal comes from your own notes
and the links between them.

## Why Note Lab

| | What you get |
|---|---|
| **Less context per lookup** | Compact replies use **about 70% fewer tokens** than the full reply for the same passages (783 vs 2,618 tokens on average, measured on 600 questions). |
| **Better evidence** | On a 10,000-note notebook, graph navigation found **75.9%** of the needed evidence, against **71.7%** for standard embedding search and **62.0%** for keyword search. |
| **Fast enough to call every turn** | About **15 ms** per lookup at 10,000 notes (down from 323 ms), and about 50 ms at 50,000. |
| **Exact citations, on demand** | Each passage carries a short handle like `[c41.3]`. The agent resolves it to a note ID, revision and line range only when it needs to cite. |
| **Private by design** | A local stdio server. It reads your Markdown folder, never calls a model and never opens a network connection. |

## Connect an AI agent

Note Lab ships its MCP server inside the app at `Note Lab.app/Contents/MacOS/note-lab-mcp`.
Point it at a notebook folder.

**Claude Code**

```sh
claude mcp add notelab -- "/Applications/Note Lab.app/Contents/MacOS/note-lab-mcp" "/path/to/your/notebook"
```

**Any MCP client** (Claude Desktop, Cursor and others)

```json
{
  "mcpServers": {
    "notelab": {
      "command": "/Applications/Note Lab.app/Contents/MacOS/note-lab-mcp",
      "args": ["/path/to/your/notebook"]
    }
  }
}
```

Markdown is read-only by default. Add `--allow-write` to the arguments to let an agent propose and
apply reviewed edits.

### What an agent sees

```text
[c12.1] Methods — research/Methods.md#L4-9
## Methods
We sampled 40 notebooks and measured retrieval at fixed budgets ...

[c12.2] Results — research/Results.md#L1-6
# Results
Graph navigation found more of the evidence at every budget ...

stopped: passage_budget; uncovered: latency
```

One handle per passage, the note's title and file lines, then the exact text. The last line tells
the agent why retrieval stopped and which parts of its question are still uncovered.

## How it saves context

```mermaid
flowchart LR
    A["Agent question"] --> B["build_context"]
    B --> C["Keyword match on your notes"]
    C --> D["Walk the link graph<br/>(PageRank, link routes,<br/>uncovered-term coverage)"]
    D --> E["Pick passages under<br/>a word budget"]
    E --> F["Compact reply:<br/>handle · title · lines · text"]
    F --> G{"Need a citation?"}
    G -- yes --> H["resolve → note ID,<br/>revision, byte range"]
    G -- no --> I["Answer"]
```

- **Compact replies.** Citations, scores and graph state stay on your machine in a retrieval log.
  The agent gets text plus a short handle, and asks `resolve` for the full record only when it
  needs it. Pass `detail: "full"` for the complete JSON reply.
- **Graph navigation, not just search.** Multi-step questions need notes that link to each other.
  `build_context` follows your links from the best keyword matches, so it can reach the note that
  answers the second half of a question even when that note shares no words with it.
- **Budgets the agent controls.** Every call has passage, word and link-hop limits, and reports
  why it stopped.
- **Small tool footprint.** The main retrieval tool is marked to load up front; the rest load on
  demand in hosts that support deferred tools.
- **Fresh without re-reading.** The server keeps your notebook in memory and re-reads only the
  notes that changed, including edits made outside the app.

### Retrieval policies

| Policy | What it uses | Notes |
|---|---|---|
| `graph_fixed` | Keyword match plus a link bonus | Default |
| `graph_notebook` | Links, PageRank and word statistics from your own notes | Best overall in our tests; opt-in |
| `graph_links` | Links and the text around them only | Opt-in |
| `graph_adaptive` | Tracks which question terms are still uncovered | Experimental |
| `graph_adaptive_stop` | `graph_adaptive` with an early stop | Experimental |
| `lexical` | Keyword match only | Baseline |

### MCP tools

| Tool | Use it to |
|---|---|
| `vault_status` | See the notebook's size, limits and current graph revision |
| `build_context` | Get cited passages for a question, under a budget |
| `resolve` | Turn handles into full citations, marked current or stale |
| `search` | Rank notes by keyword match |
| `fetch` | Read a note or passage by ID |
| `outline` · `read_section` | Read one section of a long note |
| `neighbors` · `find_path` | Inspect links around a note, or the shortest link route between two |
| `list_notes` · `list_pins` | Page through notes or the user's pinned starting points |
| `map_communities` | See clusters of closely linked notes |
| `research_start` · `research_follow_up` · `research_status` | Run a multi-step research session with a shared budget |
| `propose_changes` · `apply_changes` | Prepare and apply reviewed edits (with `--allow-write`) |

## Benchmarks

Measured on 600 multi-hop questions from three public datasets (MuSiQue, HotpotQA and 2Wiki),
with notebooks built from their source paragraphs and linked wherever a note mentions another
note's title. Six passages per question.

**Evidence found, 10,000-note notebook**

| Method | Evidence recall | All evidence found |
|---|---:|---:|
| Embeddings + links (reference, needs an embedding model) | 78.5% | 63.3% |
| **Note Lab `graph_notebook`** | **75.9%** | **60.0%** |
| Note Lab `graph_links` | 74.4% | 59.3% |
| Note Lab `graph_adaptive` | 73.1% | 54.2% |
| Standard embedding search (reference) | 71.7% | 48.7% |
| Keyword search | 62.0% | — |

**Speed per lookup** (mean over all policies, warm server)

| Notebook size | Before | Now |
|---:|---:|---:|
| 2,600 notes | 92 ms | 12 ms |
| 6,000 notes | 185 ms | 12 ms |
| 10,000 notes | 323 ms | 15 ms |
| 50,000 notes | — | 50 ms |

<details>
<summary>How these were measured, and what they don't show</summary>

- Recall measures whether the evidence reached the agent, not whether the agent then answered
  correctly. End-to-end answer accuracy with a model reading the replies is not yet published.
- The test notebooks are built from Wikipedia paragraphs with automatic title-mention links, so
  they are sparser than a hand-linked notebook. Most of the loss from tiny to large notebooks
  appears by about 2,000 notes.
- Token counts use the cl100k tokenizer as a proxy; Claude's tokenizer counts this kind of text
  about 1.4–1.6 times higher, and the savings ratio holds.
- Timings were taken on an Apple Silicon laptop with the notebook on an external SSD.

</details>

## The app

A fast native notebook for writing and reading connected Markdown — no Electron, no web view.

- **Write and Read** with Live Preview, autosave, conflict-safe saving and full version history.
- **Linking that keeps up with you:** type `[[` for notes and headings, create a note from a link,
  and see incoming and outgoing links with readable excerpts.
- **Interactive graph** of your whole notebook or a note's neighborhood, with filters, folder
  colors and full keyboard control.
- **Rich Markdown:** tables, tasks, callouts, code, math and Mermaid diagrams (flowcharts,
  sequence, class, state, ER, Gantt, mindmaps and more).
- **Navigation:** search (⌘K), command palette (⌘P), Back/Forward (⌘[ / ⌘]), pins and outlines.
- **Your files stay yours:** plain `.md` files in any folder. Note Lab adds a small `.note-lab`
  folder for identities, history and settings, and never writes IDs into your notes.

## Build from source

Requires Rust 1.90 or newer.

```sh
cargo test  --locked --release --features desktop,mcp
cargo build --locked --release --features desktop,mcp --bins
python3 -B scripts/check_mcp.py target/release/note-lab-mcp
```

Package the Mac app:

```sh
python3 -B scripts/package_macos.py --release --output 'build/Note Lab.app'
open 'build/Note Lab.app'
```

The bundle is ad-hoc signed for local use (Apple Silicon). Launching without arguments opens a
welcome screen where you can open a folder or create a notebook with example notes.

## Storage and safety

- Back up `.note-lab/identities.json` with your Markdown; it keeps note identities stable across
  renames.
- Saves are atomic: the previous version goes to `.note-lab/history`, the revision is rechecked,
  then the file is replaced.
- The server and app skip hidden folders and symlinks and fail visibly on unreadable notes.
- Limits: 10,000 notes in the app and 100,000 through the MCP server, 2 MiB per note, 128 MiB of
  Markdown in total.

## Documentation

- [Core architecture and limits](docs/core-architecture.md)
- [Retrieval decision model](docs/retrieval-pomdp-model.md)
- [Public benchmark checkpoint](docs/benchmark-checkpoint.md)
- [Section navigation](docs/outline-checkpoint.md) · [Path navigation](docs/path-navigation-checkpoint.md)
- [Native workflow validation](docs/desktop-validation.md)

## License

MIT. Third-party dependencies keep their own licenses.
