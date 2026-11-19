use super::*;

#[test]
fn context_keeps_labels_styles_and_literal_code() {
    let source = "| [[Target\\|Study]] | **supported** *carefully* ~~old~~ | `a|b` | a\\|b |";
    let p = preview(bounded(source));
    let text: String = p.spans.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(text, "Study · supported carefully old · a|b · a|b");
    assert!(p.spans.iter().any(|s| s.bold && s.text == "supported"));
    assert!(p.spans.iter().any(|s| s.italic && s.text == "carefully"));
    assert!(p.spans.iter().any(|s| s.strike && s.text == "old"));
    assert!(p.spans.iter().any(|s| s.code && s.text == "a|b"));
    assert!(p.spans.iter().all(|s| s.link.is_none()));
    assert_eq!(p.source, source);
    assert_eq!(
        excerpt_text("7. [x] **Ready** [[Plan|next step]]"),
        "7. [x] Ready next step"
    );
    assert_eq!(
        excerpt_text("- [ ] Review [source](https://example.invalid)"),
        "[ ] Review source"
    );
    assert_eq!(
        excerpt_text("`[[literal]] **literal**`"),
        "[[literal]] **literal**"
    );
    assert_eq!(
        excerpt_text("    **literal** [[code]]"),
        "**literal** [[code]]"
    );
}

#[test]
fn incomplete_rows_and_markup_are_not_invented_or_split_inside_links() {
    assert_eq!(
        excerpt_text("```text\n| **literal** | [[code]] |\n```"),
        "| **literal** | [[code]] |\n"
    );
    for raw in ["| [[broken | row |", "| `broken | row |", "| a | b\\|"] {
        assert_eq!(compact_row(raw), raw);
    }
    assert_eq!(excerpt_text("[[incomplete"), "[[incomplete");
    assert_eq!(
        excerpt_text("| [a|b](folder/a|b.md) | [[Target|label]] |"),
        "a|b · label"
    );
    assert_eq!(excerpt_text("| ``a`|b`` | c |"), "a`|b · c");
    assert_eq!(
        excerpt_text("![diagram](https://example.invalid/x.png)"),
        "[Image: diagram]"
    );
}

#[test]
fn previews_are_unicode_bounded_reused_and_cleared() {
    let mut cache = ExcerptCache::default();
    let source = "🌳".repeat(MAX_CHARS + 40);
    let first = cache.get(&source);
    assert_eq!(first.source.chars().count(), MAX_CHARS + 1);
    assert!(first.source.ends_with('…'));
    assert!(Arc::ptr_eq(&first, &cache.get(&source)));
    let changed = cache.get("changed");
    assert!(!Arc::ptr_eq(&first, &changed));
    for index in 0..MAX_ENTRIES * 3 {
        cache.get(&format!("Excerpt {index}"));
        assert!(cache.entries.len() <= MAX_ENTRIES);
    }
    cache.clear();
    assert!(cache.entries.is_empty());
    assert!(!Arc::ptr_eq(&first, &cache.get(&source)));
}

#[test]
fn narrow_preview_wraps_and_links_do_not_open_urls_or_take_focus() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut cache = ExcerptCache::default();
    let source = "| [Source](https://example.invalid/a%20b) | **Supported finding** with a long explanation and [[Target|another source]] |";
    let mut rect = egui::Rect::NOTHING;
    for frame in 0..5 {
        let events = if frame == 3 || frame == 4 {
            vec![
                egui::Event::PointerMoved(rect.center()),
                egui::Event::PointerButton {
                    pos: rect.center(),
                    button: egui::PointerButton::Primary,
                    pressed: frame == 3,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        } else {
            Vec::new()
        };
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(220.0, 400.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let response = cache.draw(ui, source);
                    rect = response.rect;
                    assert!(!response.has_focus());
                    assert!(ui.min_rect().right() <= 220.0);
                });
            },
        );
        assert!(rect.height() > 26.0);
        assert!(rect.right() <= 220.0);
        assert!(!output
            .platform_output
            .commands
            .iter()
            .any(|c| matches!(c, egui::OutputCommand::OpenUrl(_))));
    }
}

#[test]
fn excerpts_never_end_inside_a_formula() {
    // A line cut upstream (240 characters) in the middle of `$\lim…`.
    let line = format!(
        "{} and $x_i$ then $\\lim_{{x\\to 0}} \\frac{{\\sin x}}{{x}} = 1$ holds",
        "word ".repeat(40)
    );
    let cut: String = line.chars().take(UPSTREAM_CHARS).collect();
    assert!(cut.contains("$\\lim") && !cut.ends_with("= 1$"), "{cut:?}");
    let text = excerpt_text(&cut);
    assert!(text.ends_with("then…"), "{text:?}");
    assert!(!text.contains('$') && !text.contains("\\lim"), "{text:?}");
    // The complete formula before the cut still reads as math.
    assert!(text.contains("xᵢ"), "{text:?}");
    // Cut here, at the preview limit, inside a display formula.
    let long = format!(
        "{} $$\\sum_{{k=0}}^{{n}} {}$$",
        "a".repeat(MAX_CHARS - 20),
        "k ".repeat(30)
    );
    let short = bounded(&long);
    assert!(short.ends_with('…') && !short.contains('$'), "{short:?}");
    // Whole formulas, code spans, escapes and prices are left alone.
    for whole in [
        "costs $5 and $10 today",
        "`$\\lim` stays code",
        "an escaped \\$\\lim dollar",
        "done: $a^2$",
    ] {
        let padded = format!("{whole}{}", " x".repeat((UPSTREAM_CHARS - whole.len()) / 2));
        let padded: String = padded.chars().take(UPSTREAM_CHARS).collect();
        assert_eq!(bounded(&padded), padded, "{whole:?}");
    }
    // A short line is never treated as cut, even with a stray dollar.
    assert_eq!(bounded("price: $\\lim"), "price: $\\lim");
    assert_eq!(open_math("$a$ $$b$$ `$c` \\$d"), None);
    assert_eq!(open_math("ok $a$ then $\\lim"), Some(12));
    assert_eq!(open_math("$$x"), Some(0));
}
