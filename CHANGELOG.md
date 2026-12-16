# What's new in Note Lab

## Wave 5: a clearer graph, your own app icon and a see-through window

- **Graph labels that read:**
  - Labels never overlap each other, never cover a dot or a panel, and never run off the edge. They stay put while you pan and zoom.
  - Long names wrap onto two lines, and a `graph-label:` or `short:` property sets a note's own graph label.
  - Labels sit on a soft backing so links never cross the text.
  - **Text size** and **Label density** are in the graph's Controls.
- **Big notes, made readable:**
  - Clicking a note with many links frames its neighbourhood and fans the linked notes out by folder, with every name readable.
  - A side list shows its links in and out, grouped by folder.
  - Links in and out are drawn differently.
- **Text at every zoom:** folder names when zoomed out, subfolders halfway, note names close in.
- **Also on the graph:** rest the pointer on a link to see the sentence it comes from; right-click ▸ **Path from here…** shows the shortest path between two notes; right-click ▸ **Always label** keeps a note's name visible.
- **A Note Lab app icon** in the Dock and Finder.
- **Translucent window** (Settings ▸ Appearance ▸ Window): the sidebars, header and status bar take on the macOS frosted-glass look, with a strength slider. The page stays solid. It follows the system's Reduce transparency setting.
- **Smaller answers for AI agents:** over MCP, `build_context` now replies in compact text (about 70% fewer tokens), with a new `resolve` tool for full citations. `detail: "full"` gives the original reply. Two new opt-in context policies, `graph_links` and `graph_notebook`, find related passages by following your wiki links, the second also weighting words by how rare they are in your own notebook. No model or service is involved. AI agents' calls are also much faster on big notebooks: Note Lab keeps its index between calls instead of re-reading every note (about 15 ms per call at 10,000 notes, down from about 320 ms), and the MCP server now opens notebooks of up to 100,000 notes. A new opt-in `graph_budget` policy fills a token budget sentence by sentence while following your links; on a 50,000-note test notebook it found more of the right notes than `graph_notebook` with the same reply size, in about half the time.
- **Mermaid, finished:**
  - a diagram's chosen font carries into PDF and HTML export;
  - folded subgraphs open and close with a click;
  - wide diagrams scroll sideways instead of shrinking their text;
  - every documented spacing and size option takes effect.

## Wave 4: PDF, Vim, graph navigation, media, the editing toolbar and every Mermaid diagram

- **Every Mermaid diagram type** in Mermaid's documentation is drawn by Note Lab itself, with no scripts and nothing downloaded: the familiar flowcharts, sequence, class, state, ER, Gantt, pie, journey, timeline, mind map, git, quadrant, XY, Sankey and requirement diagrams, and now also C4, architecture, block, packet, use case, swimlanes, ZenUML, event modeling, agentflow, kanban, radar, treemap, Venn, Ishikawa, Wardley, Cynefin and tree views. They show in Read view, Live Preview, HTML export and PDF.
- **Mermaid options:** themes (default, neutral, dark, forest, base, and the hand-drawn look), theme colours, front matter and `%%{init}%%` settings, bold and italic labels, line breaks, icons, coloured and animated links, the full set of newer flowchart shapes, and `internal-link` nodes that open your notes.
- **PDF export:** File ▸ Export to PDF… writes a searchable PDF with an outline, links, math and diagrams.
- **Vim key bindings**, switched on in Settings ▸ Writing.
- **Graph navigation:** click to lock a note's neighbourhood, double-click to look closer, readable labels (Auto, All or None), find with ⌘F, cluster bubbles, a minimap and a folder legend.
- **The editing toolbar:** at the top, following your selection, or floating; text and background colours, a format brush and alignment; arrange it in Settings ▸ Toolbar.
- **Pictures, sound and video:** animated GIF, WebP and PNG; WebP, HEIC, AVIF and TIFF pictures; PDF page previews and a PDF viewer with search; sound and video players right in the note.

## Wave 3: links, files, workflow, tabs and the shell around your notes

- **The menu bar** now lists Note Lab's commands, with the shortcut each one has (including ones you chose), and greys out what cannot run right now.
- **Links from other apps:** `notelab://` links open, create and search notes, open today's note or make a unique note, and can call back the app that sent them. Links that would create a note while Note Lab is in the background ask first.
- **Markdown files from anywhere** open in their own tab, from Finder, the File menu or by dropping them on the window, and save back to their own place.
- **Help** is built in, with these release notes and a "Copy debug info" command that holds no note text.
- **Settings search** finds any option by name or description. **Features** turns optional parts on and off without deleting anything.
- **Your own look:** a notebook theme file, any accent colour, interface and code fonts chosen among your Mac's fonts, and commands (or ⌘-scroll) for text size.
- **Notebooks** can be renamed, moved, revealed and forgotten from the opening screen and File ▸ Manage notebooks.
- **Shortcuts:** a command can have several, and the Hotkeys page can show only assigned, unassigned, changed or conflicting ones.
- **A command line,** `note-lab-cli`, reads, searches and changes a notebook from the shell, through the same safe writes as the app.
- **Tabs, panes and windows:** the last notebook and its tabs come back at launch; tabs can hold any view, be pinned and reordered; panes split right or down; a note can move to its own window.
- **Links:** choose wikilinks or Markdown links; block links and embeds; suggestions for headings, aliases and attachments; renaming a heading updates its links.
- **Files:** a file tree with every kind of file, more sort orders, move and rename for folders and attachments, excluded files and a notebook trash you can restore from.
- **Workflow:** template dates, unique notes, the note composer, file recovery, pinned palette commands and a workspace manager; canvas and Bases follow-ups.
- **Editing:** a right-click menu in the editor, table editing, pasting web pages as Markdown, coloured highlights, line numbers and indentation guides.

## Wave 2: settings, graph, slides and boards

- **Settings** per notebook: appearance, writing, files, daily notes, templates and custom shortcuts.
- **The graph** was redrawn, with filters, groups and attachments.
- **Slides:** present a note, and fold headings while writing.
- **Bases and Canvas:** filtered tables of notes and boards of cards.

## Wave 1: writing, pictures, math and search

- **Writing keys:** smart lists, bracket and quote pairing, several carets.
- **Pictures and attachments** in notes, by drop or paste.
- **Math** is typeset in the Read view.
- **Search** gained a query language: tags, names, phrases, exclusions and patterns.

Every change since the first version keeps the same promise: your notes stay plain Markdown files in your folder, and Note Lab never writes over a note that changed elsewhere.
