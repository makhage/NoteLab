use super::*;

#[test]
fn reader_links_keep_kind_and_external_urls_keep_original_encoding() {
    let blocks = read_blocks("[[Twin.md|wiki]] [relative](Twin.md) [[https://example.invalid|internal URL]] [web](https://example.invalid/a%20b?q=%C3%A9)");
    let ReadBlock::Text { spans, .. } = &blocks[0] else {
        panic!()
    };
    let links: Vec<_> = spans.iter().filter_map(|s| s.link.as_ref()).collect();
    assert_eq!(links.len(), 4);
    assert_eq!(links[0].provenance(), "explicit_wikilink");
    assert_eq!(links[1].provenance(), "explicit_markdown_link");
    assert!(!links[2].is_external());
    assert!(links[3].is_external());
    let mut h = Harness::new(
        "[[https://example.invalid|internal URL]] [web](https://example.invalid/a%20b?q=%C3%A9)",
        720.0,
    );
    assert_eq!(
        h.click("internal URL").as_deref(),
        Some("https://example.invalid")
    );
    assert!(!h
        .output
        .platform_output
        .commands
        .iter()
        .any(|c| matches!(c, egui::OutputCommand::OpenUrl(_))));
    assert_eq!(h.click("web"), None);
    assert!(h.output.platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::OpenUrl(url) if url.url == "https://example.invalid/a%20b?q=%C3%A9")));
}

fn text(spans: &[Inline]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}
fn paragraph(block: &ReadBlock) -> String {
    match block {
        ReadBlock::Text { spans, .. } => text(spans),
        _ => panic!("Expected paragraph: {block:?}"),
    }
}

#[test]
fn nested_ordered_lists_keep_start_continuations_and_task_state() {
    let blocks = read_blocks("3. First paragraph.\n\n   Continuation.\n\n   - Child\n     - [x] Done\n     - [ ] Open\n\n4. Last item.\n");
    let [ReadBlock::List { start, items }] = blocks.as_slice() else {
        panic!("{blocks:?}")
    };
    assert_eq!(*start, Some(3));
    assert_eq!(items.len(), 2);
    assert_eq!(paragraph(&items[0].blocks[0]), "First paragraph.");
    assert_eq!(paragraph(&items[0].blocks[1]), "Continuation.");
    let ReadBlock::List {
        start,
        items: nested,
    } = &items[0].blocks[2]
    else {
        panic!("Missing nested list")
    };
    assert_eq!(*start, None);
    assert_eq!(paragraph(&nested[0].blocks[0]), "Child");
    let ReadBlock::List { items: tasks, .. } = &nested[0].blocks[1] else {
        panic!("Missing tasks")
    };
    assert_eq!(
        tasks.iter().map(|t| t.checked).collect::<Vec<_>>(),
        [Some(true), Some(false)]
    );
    assert_eq!(paragraph(&tasks[1].blocks[0]), "Open");
    assert_eq!(paragraph(&items[1].blocks[0]), "Last item.");
}

#[test]
fn quote_children_and_code_keep_block_structure_and_literal_contents() {
    let blocks = read_blocks("> A quote.\n>\n> 8. First\n> 9. Second\n>\n> ```rust\n> fn main() {\n>     println!(\"[[literal]] **plain**\");\n> }\n> ```\n\nAfter.\n");
    let ReadBlock::Quote(quote) = &blocks[0] else {
        panic!("Missing quote")
    };
    assert_eq!(paragraph(&quote[0]), "A quote.");
    assert!(matches!(&quote[1], ReadBlock::List { start: Some(8), items } if items.len() == 2));
    let ReadBlock::Code { language, text } = &quote[2] else {
        panic!("Missing code")
    };
    assert_eq!(language, "rust");
    assert_eq!(
        text,
        "fn main() {\n    println!(\"[[literal]] **plain**\");\n}\n"
    );
    assert_eq!(paragraph(&blocks[1]), "After.");
}

#[test]
fn inline_styles_breaks_images_and_html_preserve_text_without_execution() {
    let blocks = read_blocks("**strong *nested* end** and ~~old~~ `code`\nsoft  \nhard [[Target|label]].\n\n![alt text](https://example.invalid/image.png)\n\n<script>do_not_run()</script>\n");
    let ReadBlock::Text { spans, .. } = &blocks[0] else {
        panic!()
    };
    assert_eq!(
        text(spans),
        "strong nested end and old code soft\nhard label."
    );
    assert!(spans
        .iter()
        .any(|s| s.text == "nested" && s.bold && s.italic));
    assert!(spans
        .iter()
        .any(|s| s.text == " end" && s.bold && !s.italic));
    assert!(spans.iter().any(|s| s.text == "old" && s.strike));
    assert!(spans.iter().any(|s| s.text == "code" && s.code));
    assert!(spans
        .iter()
        .any(|s| s.text == "label"
            && s.link.as_ref().map(|l| l.destination.as_str()) == Some("Target")));
    assert_eq!(paragraph(&blocks[1]), "[Image: alt text]");
    assert!(paragraph(&blocks[2]).contains("<script>do_not_run()</script>"));
}

#[test]
fn tables_keep_header_rows_alignment_empty_cells_and_links() {
    let blocks = read_blocks("| Source | Finding | Count |\n| :--- | :---: | ---: |\n| [[Target\\|Study]] | **supported** | 12 |\n| Other | a\\|b | |\n");
    let [ReadBlock::Table(table)] = blocks.as_slice() else {
        panic!("{blocks:?}")
    };
    assert_eq!(
        table.alignments,
        [Alignment::Left, Alignment::Center, Alignment::Right]
    );
    assert_eq!(
        table.header.iter().map(|c| text(c)).collect::<Vec<_>>(),
        ["Source", "Finding", "Count"]
    );
    assert_eq!(table.rows.len(), 2);
    assert_eq!(text(&table.rows[0][0]), "Study");
    assert_eq!(
        table.rows[0][0][0]
            .link
            .as_ref()
            .map(|l| l.destination.as_str()),
        Some("Target")
    );
    assert!(table.rows[0][1][0].bold);
    assert_eq!(text(&table.rows[1][1]), "a|b");
    assert_eq!(text(&table.rows[1][2]), "");
}

#[test]
fn extreme_nesting_preserves_the_entire_original_instead_of_partial_output() {
    let source = format!(
        "# Kept\n\n{}deep 🌳\n\nTail.\n",
        "> ".repeat(MAX_CONTAINER_DEPTH + 2)
    );
    let blocks = read_blocks(&source);
    assert!(matches!(blocks.as_slice(), [ReadBlock::OriginalMarkdown(text)] if text == &source));
    let supported = read_blocks(&format!(
        "{}still formatted",
        "> ".repeat(MAX_CONTAINER_DEPTH)
    ));
    assert!(matches!(supported.as_slice(), [ReadBlock::Quote(_)]));
}

struct Harness {
    ctx: egui::Context,
    blocks: Vec<ReadBlock>,
    width: f32,
    output: egui::FullOutput,
    bounds: egui::Rect,
}
impl Harness {
    fn new(source: &str, width: f32) -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut h = Self {
            ctx,
            blocks: read_blocks(source),
            width,
            output: Default::default(),
            bounds: egui::Rect::NOTHING,
        };
        for _ in 0..3 {
            h.frame(Vec::new());
        }
        h
    }
    fn frame(&mut self, events: Vec<egui::Event>) -> Option<String> {
        let mut clicked = None;
        self.output = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(self.width, 1400.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.inner_margin(8))
                    .show(ctx, |ui| {
                        clicked = children(ui, &self.blocks, &mut ReadNavigation::default())
                            .map(|link| link.destination);
                        self.bounds = ui.min_rect();
                    });
            },
        );
        clicked
    }
    fn texts(&self) -> Vec<(String, egui::Rect)> {
        self.text_bounds(false)
    }
    fn text_bounds(&self, ink: bool) -> Vec<(String, egui::Rect)> {
        fn visit(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>, ink: bool) {
            match shape {
                egui::Shape::Text(t) => out.push((
                    t.galley.job.text.clone(),
                    if ink {
                        t.galley.mesh_bounds
                    } else {
                        t.galley.rect
                    }
                    .translate(t.pos.to_vec2()),
                )),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        visit(shape, out, ink);
                    }
                }
                _ => {}
            }
        }
        let mut found = Vec::new();
        for shape in &self.output.shapes {
            visit(&shape.shape, &mut found, ink);
        }
        found
    }
    fn rect(&self, text: &str) -> egui::Rect {
        self.texts()
            .into_iter()
            .find(|(s, _)| s == text)
            .unwrap_or_else(|| panic!("Missing {text:?}: {:?}", self.texts()))
            .1
    }
    fn click(&mut self, text: &str) -> Option<String> {
        // Wrapped inline galleys include preceding whitespace in their layout
        // rect. Click actual glyph bounds, keeping layout assertions separate.
        let pos = self
            .text_bounds(true)
            .into_iter()
            .find(|(s, _)| s == text)
            .unwrap()
            .1
            .center();
        self.frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        self.frame(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }])
    }
}

#[test]
fn actual_list_layout_indents_children_keeps_continuations_and_ordered_tasks() {
    let h = Harness::new("3. First paragraph.\n\n   Continuation.\n\n   - Child\n\n4. Last item.\n\nTasks.\n\n8. [x] Completed\n9. [ ] Pending\n", 720.0);
    let parent = h.rect("First paragraph.");
    assert!((parent.left() - h.rect("Continuation.").left()).abs() < 1.0);
    assert!((parent.left() - h.rect("Last item.").left()).abs() < 1.0);
    assert!(h.rect("Child").left() > parent.left() + 15.0);
    for marker in ["3.", "4.", "8.", "9."] {
        assert!(h.rect(marker).left() < h.rect("Completed").left());
    }
    assert!(h.bounds.right() <= 720.0);
}

#[test]
fn actual_tables_align_columns_and_wide_content_stays_inside_narrow_reader() {
    let source = "| Name | Middle | Count |\n| :--- | :---: | ---: |\n| Alpha | center | 12 |\n| Beta | mid | 900 |\n\n```text\n    VERY_LONG_LINE_abcdefghijklmnopqrstuvwxyz_abcdefghijklmnopqrstuvwxyz_abcdefghijklmnopqrstuvwxyz\n```\n\nAfter content.\n";
    let wide = Harness::new(source, 720.0);
    assert!((wide.rect("Alpha").left() - wide.rect("Beta").left()).abs() < 1.0);
    assert!((wide.rect("center").center().x - wide.rect("mid").center().x).abs() < 1.0);
    assert!((wide.rect("12").right() - wide.rect("900").right()).abs() < 1.0);
    assert!(wide.rect("12").left() > wide.rect("center").right());
    let narrow = Harness::new(source, 260.0);
    assert!(narrow.bounds.right() <= 260.0, "{:?}", narrow.bounds);
    assert!(narrow.rect("After content.").right() <= 260.0);
    assert!(narrow
        .output
        .shapes
        .iter()
        .all(|s| s.clip_rect.right() <= 260.0));
}

#[test]
fn native_link_widgets_activate_in_nested_blocks_and_code_copy_is_literal() {
    let mut h = Harness::new("> - [[Target|Follow source]]\n\n| Link | Detail |\n| --- | --- |\n| [[Other\\|Open other]] | hello |\n\n```rust\n\tlet text = \"🌳 [[literal]]\";\n```\n", 720.0);
    assert_eq!(h.click("Follow source").as_deref(), Some("Target"));
    assert_eq!(h.click("Open other").as_deref(), Some("Other"));
    h.click("Copy code");
    assert!(h.output.platform_output.commands.iter().any(|c| matches!(c,
        egui::OutputCommand::CopyText(text) if text == "\tlet text = \"🌳 [[literal]]\";\n")));
    assert!(!h
        .output
        .platform_output
        .commands
        .iter()
        .any(|c| matches!(c, egui::OutputCommand::OpenUrl(_))));
}

#[test]
fn hard_break_before_link_moves_to_new_line_and_link_remains_keyboard_accessible() {
    let mut h = Harness::new("First line  \n[[Target|Second line]]", 400.0);
    assert!(h.rect("Second line").top() > h.rect("First line").top() + 10.0);
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    h.frame(vec![key(egui::Key::Tab)]);
    h.frame(Vec::new());
    assert_eq!(
        h.frame(vec![key(egui::Key::Enter)]).as_deref(),
        Some("Target")
    );
}

#[test]
fn reader_updates_from_unsaved_text_without_writing_markdown_or_dropping_buffers() {
    use super::super::NoteLabApp;
    use std::fs;
    let parent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    assert!(parent.is_dir());
    let dir = tempfile::tempdir_in(parent).unwrap();
    let original = "# A\n\nOriginal.\n";
    fs::write(dir.path().join("A.md"), original).unwrap();
    let vault = crate::Vault::open(dir.path()).unwrap();
    let snapshot = vault.snapshot().unwrap();
    let id = snapshot.notes[0].id.clone();
    let mut app = NoteLabApp::empty();
    app.vault = Some(vault);
    app.apply_snapshot(snapshot);
    app.select(&id);
    let ctx = egui::Context::default();
    for new_text in [
        "# A\n\n3. Unsaved\n4. Change\n",
        "# A\n\n| New | Table |\n| --- | --- |\n| still | unsaved |\n",
    ] {
        app.buffers.get_mut(&id).unwrap().text = new_text.into();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(760.0, 520.0),
                )),
                ..Default::default()
            },
            |ctx| app.document(ctx),
        );
        assert_eq!(
            app.reader_cache.as_ref().unwrap().0,
            crate::revision(new_text)
        );
        assert!(app.buffers[&id].dirty());
        assert_eq!(app.buffers[&id].text, new_text);
        assert_eq!(
            fs::read_to_string(dir.path().join("A.md")).unwrap(),
            original
        );
    }
    assert!(matches!(
        app.reader_cache.as_ref().unwrap().1[1],
        ReadBlock::Table(_)
    ));
}

#[test]
fn callouts_footnotes_highlights_and_note_embeds_render_as_their_kind() {
    let source = "> [!tip] Keep it *short*\n> First line of the body.\n> Second.\n\n> [!WARNING]\n> Careful.\n\n> [!note]- Folded title\n\n> A plain quote.\n\nA claim[^1] with ==marked words== and == unpaired.\n\n[^1]: The source.\n\n![[Idea garden]] and ![[photo.png]]\n";
    let blocks = read_blocks(source);
    let ReadBlock::Callout {
        kind,
        title,
        blocks: body,
        ..
    } = &blocks[0]
    else {
        panic!("{:?}", blocks[0]);
    };
    assert_eq!(kind, "tip");
    assert_eq!(text(title), "Keep it short");
    assert!(title.iter().any(|s| s.italic && s.text == "short"));
    assert_eq!(paragraph(&body[0]), "First line of the body. Second.");
    let ReadBlock::Callout {
        kind,
        title,
        blocks: body,
        ..
    } = &blocks[1]
    else {
        panic!("{:?}", blocks[1]);
    };
    assert_eq!((kind.as_str(), title.len()), ("warning", 0));
    assert_eq!(paragraph(&body[0]), "Careful.");
    let ReadBlock::Callout {
        title,
        blocks: body,
        ..
    } = &blocks[2]
    else {
        panic!("{:?}", blocks[2]);
    };
    assert_eq!(text(title), "Folded title");
    assert!(body.is_empty());
    assert!(matches!(&blocks[3], ReadBlock::Quote(_)));
    let ReadBlock::Text { spans, .. } = &blocks[4] else {
        panic!("{:?}", blocks[4]);
    };
    assert!(spans.iter().any(|s| s.footnote && s.text == "[1]"));
    let marked: String = spans
        .iter()
        .filter(|s| s.highlight)
        .map(|s| s.text.as_str())
        .collect();
    assert_eq!(marked, "marked words");
    assert!(text(spans).contains(" and == unpaired."));
    let ReadBlock::Footnote {
        label,
        blocks: note,
    } = &blocks[5]
    else {
        panic!("{:?}", blocks[5]);
    };
    assert_eq!(label, "1");
    assert_eq!(paragraph(&note[0]), "The source.");
    let ReadBlock::Text { spans, .. } = &blocks[6] else {
        panic!("{:?}", blocks[6]);
    };
    let embed = spans.iter().find(|s| s.link.is_some()).unwrap();
    assert_eq!(embed.link.as_ref().unwrap().destination, "Idea garden");
    assert!(text(spans).starts_with("Embedded: Idea garden"));
    assert!(text(spans).contains("[Image: photo.png]"));
    // Each kind draws without panicking, light and dark.
    let mut h = Harness::new(source, 720.0);
    assert_eq!(h.frame(vec![]), None);
}

#[test]
fn front_matter_shows_as_properties_not_markdown() {
    let source = "---\ntitle: \"Garden plan\"\ntags: [garden, 'plans']\naliases:\n  - Plot\n  - Beds\n---\n# Garden\n\nBody.\n";
    let blocks = read_blocks(source);
    // The title stays first (the view hides it under its own heading).
    assert!(blocks[0].is_title());
    let ReadBlock::Properties(rows) = &blocks[1] else {
        panic!("{:?}", blocks[1]);
    };
    assert_eq!(
        rows,
        &[
            ("title".to_owned(), "Garden plan".to_owned()),
            ("tags".to_owned(), "garden, plans".to_owned()),
            ("aliases".to_owned(), "Plot, Beds".to_owned()),
        ]
    );
    assert_eq!(paragraph(&blocks[2]), "Body.");
    assert!(matches!(
        read_blocks("---\na: b\n---\nNo title.")[0],
        ReadBlock::Properties(_)
    ));
    let mut h = Harness::new(source, 720.0);
    assert_eq!(h.frame(vec![]), None);
}

#[test]
fn math_reads_as_unicode_and_dollar_amounts_stay_text() {
    let blocks =
        read_blocks("Energy $E = mc^2$ costs $5 and $10 today.\n\n$$\\sum_{i=1}^{n} x_i$$\n");
    let ReadBlock::Text { spans, .. } = &blocks[0] else {
        panic!("{:?}", blocks[0]);
    };
    assert!(spans.iter().any(|s| s.italic && s.text == "E = mc²"));
    assert!(
        text(spans).ends_with("costs $5 and $10 today."),
        "{}",
        text(spans)
    );
    // Display math alone in its paragraph is a centred formula block.
    assert!(
        matches!(&blocks[1], ReadBlock::Math { text, tex } if text == "∑ᵢ₌₁ⁿ xᵢ" && tex == &["\\sum_{i=1}^{n} x_i"]),
        "{:?}",
        blocks[1]
    );
    let mut h = Harness::new("Before.\n\n$$a^2 + b^2 = c^2$$\n", 720.0);
    assert_eq!(h.frame(vec![]), None);
}
