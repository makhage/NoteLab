use super::*;
use crate::graph::Note;

fn snapshot(notes: &[(&str, &str, &str)]) -> Snapshot {
    Snapshot::new(
        notes
            .iter()
            .map(|(id, path, text)| Note::new((*id).into(), (*path).into(), (*text).into()))
            .collect(),
    )
}
fn style(wiki: bool, format: PathFormat) -> LinkStyle {
    LinkStyle { wiki, format }
}
fn link(s: &Snapshot, from: &str, to: &str, st: LinkStyle, fragment: Fragment) -> String {
    note_link(
        s,
        from,
        st,
        &LinkRequest {
            target_id: to,
            fragment,
            label: None,
            embed: false,
        },
    )
    .unwrap()
}
/// The written link reaches exactly the wanted note through the real graph.
fn reaches(s: &Snapshot, from: &str, written: &str, to: &str) {
    let notes: Vec<_> = s
        .notes
        .iter()
        .map(|n| {
            let text = if n.id == from {
                written.to_owned()
            } else {
                n.text.to_string()
            };
            Note::new(n.id.clone(), n.path.clone(), text)
        })
        .collect();
    let again = Snapshot::new(notes);
    let c = &again.neighbors(from, false).unwrap()[0];
    assert_eq!(c.target_id.as_deref(), Some(to), "{written}");
}

#[test]
fn every_format_writes_a_link_that_reaches_the_note() {
    let s = snapshot(&[
        ("src", "Journal/Today.md", "# Today"),
        (
            "plan",
            "Projects/Big plan.md",
            "# Big plan\n\n## Next steps",
        ),
        ("dup1", "A/Same.md", "# Same"),
        ("dup2", "B/Same.md", "# Same"),
    ]);
    let none = Fragment::None;
    let cases = [
        (style(true, PathFormat::Shortest), "plan", "[[Big plan]]"),
        (
            style(true, PathFormat::Relative),
            "plan",
            "[[../Projects/Big plan]]",
        ),
        (
            style(true, PathFormat::Absolute),
            "plan",
            "[[Projects/Big plan]]",
        ),
        (style(true, PathFormat::Shortest), "dup1", "[[A/Same]]"),
        (
            style(false, PathFormat::Shortest),
            "plan",
            "[Big plan](Big%20plan.md)",
        ),
        (
            style(false, PathFormat::Relative),
            "plan",
            "[Big plan](../Projects/Big%20plan.md)",
        ),
        (
            style(false, PathFormat::Absolute),
            "plan",
            "[Big plan](Projects/Big%20plan.md)",
        ),
        (
            style(false, PathFormat::Shortest),
            "dup2",
            "[Same](B/Same.md)",
        ),
    ];
    for (st, to, want) in cases {
        let written = link(&s, "src", to, st, none);
        assert_eq!(written, want, "{st:?}");
        reaches(&s, "src", &written, to);
    }
}

#[test]
fn headings_blocks_labels_and_embeds_keep_their_parts() {
    let s = snapshot(&[
        ("src", "Today.md", "# Today\n\n## Here"),
        ("plan", "Plan.md", "# Plan\n\n## Next steps"),
    ]);
    let heading = Fragment::Heading {
        title: "Next  steps",
        anchor: "next-steps",
    };
    let wiki = style(true, PathFormat::Shortest);
    assert_eq!(
        link(&s, "src", "plan", wiki, heading),
        "[[Plan#Next steps]]"
    );
    assert_eq!(
        link(&s, "src", "plan", wiki, Fragment::Block("ab12cd")),
        "[[Plan#^ab12cd]]"
    );
    assert_eq!(
        link(
            &s,
            "src",
            "src",
            wiki,
            Fragment::Heading {
                title: "Here",
                anchor: "here"
            }
        ),
        "[[#Here]]"
    );
    // Words a wikilink can't carry fall back to the anchor.
    assert_eq!(
        link(
            &s,
            "src",
            "plan",
            wiki,
            Fragment::Heading {
                title: "A | B",
                anchor: "a--b"
            }
        ),
        "[[Plan#a--b]]"
    );
    let md = style(false, PathFormat::Shortest);
    assert_eq!(
        link(&s, "src", "plan", md, Fragment::Block("ab12cd")),
        "[Plan](Plan.md#^ab12cd)"
    );
    // Relative Markdown is exactly the link the app always wrote.
    assert_eq!(
        link(
            &s,
            "src",
            "plan",
            style(false, PathFormat::Relative),
            heading
        ),
        "[Plan](Plan.md#next-steps)"
    );
    let aliased = note_link(
        &s,
        "src",
        wiki,
        &LinkRequest {
            target_id: "plan",
            fragment: Fragment::None,
            label: Some("the plan"),
            embed: true,
        },
    )
    .unwrap();
    assert_eq!(aliased, "![[Plan|the plan]]");
    // An embed is a wikilink even when Markdown links are chosen.
    let embed = note_link(
        &s,
        "src",
        md,
        &LinkRequest {
            target_id: "plan",
            fragment: Fragment::Block("ab12cd"),
            label: None,
            embed: true,
        },
    )
    .unwrap();
    assert_eq!(embed, "![[Plan#^ab12cd]]");
    assert!(note_link(
        &s,
        "src",
        wiki,
        &LinkRequest {
            target_id: "plan",
            fragment: Fragment::None,
            label: Some("a ] b"),
            embed: false
        }
    )
    .is_err());
}

#[test]
fn files_link_by_name_or_path() {
    let wiki = style(true, PathFormat::Shortest);
    assert_eq!(
        file_link(
            "Notes/Day.md",
            "attachments/photo one.png",
            1,
            wiki,
            None,
            true
        )
        .unwrap(),
        "![[photo one.png]]"
    );
    assert_eq!(
        file_link(
            "Notes/Day.md",
            "attachments/photo.png",
            2,
            wiki,
            None,
            false
        )
        .unwrap(),
        "[[attachments/photo.png]]"
    );
    assert_eq!(
        file_link(
            "Notes/Day.md",
            "attachments/photo one.png",
            1,
            style(false, PathFormat::Relative),
            None,
            false
        )
        .unwrap(),
        "[photo one\\.png](../attachments/photo%20one.png)"
    );
    assert_eq!(
        file_link(
            "Notes/Day.md",
            "attachments/a.pdf",
            1,
            style(false, PathFormat::Absolute),
            Some("Report"),
            false
        )
        .unwrap(),
        "[Report](attachments/a.pdf)"
    );
}

#[test]
fn aliases_come_from_front_matter_in_every_list_form() {
    assert_eq!(
        aliases("---\naliases: [Big plan, \"The Plan\"]\n---\n# P"),
        vec!["Big plan", "The Plan"]
    );
    assert_eq!(
        aliases("---\ntitle: x\naliases:\n  - One\n  - 'Two'\ntags: [a]\n---\n"),
        vec!["One", "Two"]
    );
    assert_eq!(aliases("---\nalias: Solo\n---\n"), vec!["Solo"]);
    assert!(aliases("# No front matter\naliases: [x]").is_empty());
    assert_eq!(PathFormat::from_word("absolute"), PathFormat::Absolute);
    assert_eq!(PathFormat::from_word("future"), PathFormat::Relative);
}

#[test]
fn markdown_links_by_file_name_or_root_path_now_resolve() {
    // Notebooks written elsewhere often link this way.
    let s = snapshot(&[
        (
            "src",
            "Journal/Today.md",
            "[a](Plan.md) [b](Projects/Plan.md) [c](Same.md) [d](Plan%20notes.md)",
        ),
        ("plan", "Projects/Plan.md", "# Plan"),
        ("s1", "A/Same.md", ""),
        ("s2", "B/Same.md", ""),
        ("titled", "Other.md", "# Plan notes"),
    ]);
    let out: Vec<_> = s
        .neighbors("src", false)
        .unwrap()
        .into_iter()
        .map(|c| (c.resolution.to_string(), c.target_id.clone()))
        .collect();
    assert_eq!(
        out,
        vec![
            ("resolved".to_owned(), Some("plan".to_owned())),
            ("resolved".to_owned(), Some("plan".to_owned())),
            ("ambiguous".to_owned(), None),
            // Markdown links never match a title.
            ("missing".to_owned(), None),
        ]
    );
}
