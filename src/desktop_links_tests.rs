use super::*;

fn snapshot(notes: &[(&str, &str, &str)]) -> Snapshot {
    Snapshot::new(
        notes
            .iter()
            .map(|(id, path, text)| Note::new((*id).into(), (*path).into(), (*text).into()))
            .collect(),
    )
}
fn at_end(text: &str) -> Option<(Trigger, Range<usize>)> {
    trigger(text, text.chars().count())
}

#[test]
fn triggers_for_embeds_blocks_and_footnotes() {
    assert_eq!(
        at_end("See ![[Pla"),
        Some((
            Trigger::Embed {
                query: "Pla".into()
            },
            4..10
        ))
    );
    assert_eq!(
        at_end("See [[Plan#^goal"),
        Some((
            Trigger::Block {
                note: "Plan".into(),
                query: "goal".into(),
                embed: false
            },
            4..16
        ))
    );
    // A closing `]]` typed by bracket pairing is replaced too.
    let paired = "x ![[Plan#^]] y";
    assert_eq!(
        trigger(paired, 11),
        Some((
            Trigger::Block {
                note: "Plan".into(),
                query: String::new(),
                embed: true
            },
            2..13
        ))
    );
    assert_eq!(
        at_end("Text[^no"),
        Some((Trigger::Footnote { query: "no".into() }, 4..8))
    );
    for none in [
        "[[Plan",
        "[[Plan#Heading",
        "`![[code",
        "```\n![[fenced",
        "[[^x",
        "[^two words",
        "plain",
    ] {
        assert_eq!(at_end(none), None, "{none}");
    }
}

#[test]
fn footnotes_are_listed_with_their_text_once() {
    let text = "One[^1] and two[^note].\nAgain[^1].\n\n[^1]: The first.\n[^note]: Second one.\n";
    assert_eq!(
        footnotes(text),
        vec![
            ("1".to_owned(), "The first.".to_owned()),
            ("note".to_owned(), "Second one.".to_owned())
        ]
    );
}

#[test]
fn links_are_found_under_the_caret_in_both_forms() {
    let text = "See [[Plan#Goals|the plan]] and [x](Other%20note.md) here.";
    let (dest, wiki, _) = link_at(text, 8).unwrap();
    assert_eq!((dest.as_str(), wiki), ("Plan#Goals", true));
    let (dest, wiki, _) = link_at(text, text.find("x]").unwrap()).unwrap();
    assert_eq!((dest.as_str(), wiki), ("Other%20note.md", false));
    assert!(link_at(text, text.len() - 2).is_none());
    assert_eq!(
        split_destination("Other%20note.md#a"),
        Some(("Other note.md".into(), Some("a".into())))
    );
}

#[test]
fn unresolved_links_create_notes_where_they_will_resolve() {
    let s = snapshot(&[
        ("src", "Journal/Today.md", "# Today"),
        ("taken", "Taken.md", ""),
    ]);
    assert_eq!(
        create_path(&s, "src", "New idea", true, "").as_deref(),
        Some("New idea.md")
    );
    assert_eq!(
        create_path(&s, "src", "New idea", true, "Inbox/").as_deref(),
        Some("Inbox/New idea.md")
    );
    assert_eq!(
        create_path(&s, "src", "Ideas/One", true, "").as_deref(),
        Some("Ideas/One.md")
    );
    assert_eq!(
        create_path(&s, "src", "Sub/Two.md", false, "").as_deref(),
        Some("Journal/Sub/Two.md")
    );
    for (bad, wiki) in [
        ("taken", true),
        ("photo.png", true),
        ("Plain", false),
        ("../../out", true),
        ("", true),
    ] {
        assert_eq!(create_path(&s, "src", bad, wiki, ""), None, "{bad}");
    }
}

#[test]
fn headings_are_found_on_the_caret_line() {
    let text =
        "---\ntitle: x\n---\n# Title ##\n\n```\n## Not a heading\n```\n  ### Deep  \nPlain\n";
    let title = text.find("Title").unwrap();
    assert_eq!(heading_range(text, title), Some("Title"));
    let deep = text.find("Deep").unwrap();
    assert_eq!(heading_range(text, deep), Some("Deep"));
    assert_eq!(heading_range(text, text.find("Not a").unwrap()), None);
    assert_eq!(heading_range(text, text.find("Plain").unwrap()), None);
    assert_eq!(heading_range(text, 5), None);
}
fn heading_range(text: &str, at: usize) -> Option<&str> {
    edit::heading_at(text, at).map(|r| &text[r])
}

#[test]
fn renaming_a_heading_rewrites_every_link_that_reached_it() {
    let plan_text = "# Plan\n\n## Next steps\n\nSee [[#Next steps]].\n\n## Later\n";
    let s = snapshot(&[
        ("plan", "Projects/Plan.md", plan_text),
        (
            "a",
            "A.md",
            "[[Plan#Next steps|go]] and [[Plan#next-steps]] and ![[Plan#Next steps]] and [[Plan#Later]]",
        ),
        ("b", "Notes/B.md", "[x](../Projects/Plan.md#next-steps) [y](../Projects/Plan.md#later)"),
    ]);
    let title = plan_text.find("Next steps").unwrap();
    let edits = edit::heading_edits(&s, "plan", title..title + 10, "First moves").unwrap();
    let plan = crate::link_rewrite::edit_plan(&s, edits).unwrap();
    let text = |id: &str| {
        plan.rewrites
            .iter()
            .find(|r| r.source_id == id)
            .map(|r| r.text.clone())
            .unwrap()
    };
    assert_eq!(
        text("plan"),
        "# Plan\n\n## First moves\n\nSee [[#First moves]].\n\n## Later\n"
    );
    assert_eq!(
        text("a"),
        "[[Plan#First moves|go]] and [[Plan#first-moves]] and ![[Plan#First moves]] and [[Plan#Later]]"
    );
    assert_eq!(
        text("b"),
        "[x](../Projects/Plan.md#first-moves) [y](../Projects/Plan.md#later)"
    );
    assert_eq!(plan.links(), 5);
    // A name another heading already has is refused.
    assert!(edit::heading_edits(&s, "plan", title..title + 10, "later").is_err());
}

#[test]
fn aliases_are_added_in_the_form_the_note_uses() {
    assert_eq!(
        add_alias("# Plan\n", "Big plan").unwrap(),
        "---\naliases:\n  - Big plan\n---\n# Plan\n"
    );
    assert_eq!(
        add_alias("---\ntags: [a]\n---\n# P\n", "x: y").unwrap(),
        "---\ntags: [a]\naliases:\n  - \"x: y\"\n---\n# P\n"
    );
    assert_eq!(
        add_alias("---\naliases: [One]\n---\n", "Two").unwrap(),
        "---\naliases: [One, Two]\n---\n"
    );
    assert_eq!(
        add_alias("---\naliases:\n    - One\ntitle: t\n---\n", "Two").unwrap(),
        "---\naliases:\n    - One\n    - Two\ntitle: t\n---\n"
    );
    assert_eq!(
        add_alias("---\nalias: Solo\n---\n", "Two").unwrap(),
        "---\naliases:\n  - Solo\n  - Two\n---\n"
    );
    assert!(add_alias("---\naliases: [One]\n---\n", "one").is_err());
    assert!(add_alias("# P", " ").is_err());
}

#[test]
fn aliases_match_every_word_exact_first() {
    let index = vec![
        Alias {
            alias: "Project plan".into(),
            note_id: "a".into(),
        },
        Alias {
            alias: "Plan".into(),
            note_id: "b".into(),
        },
        Alias {
            alias: "Holiday".into(),
            note_id: "c".into(),
        },
    ];
    let (found, total) = matching_aliases(&index, "plan", 5);
    assert_eq!(total, 2);
    assert_eq!(found[0].alias, "Plan");
    assert_eq!(found[1].alias, "Project plan");
    assert!(matching_aliases(&index, "", 5).0.is_empty());
    assert_eq!(matching_aliases(&index, "project PLAN", 5).1, 1);
}
