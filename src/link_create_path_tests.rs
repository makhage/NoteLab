use super::*;

fn notebook() -> Snapshot {
    Snapshot::new(vec![
        Note::new("source".into(), "work/Source.md".into(), "# Source".into()),
        Note::new("one".into(), "one/Reading.md".into(), "# Reading".into()),
        Note::new("two".into(), "two/Reading.md".into(), "# Reading".into()),
    ])
}

#[test]
fn new_wiki_names_use_resolver_relative_paths_and_decode_once() {
    let s = notebook();
    for (input, expected) in [
        ("[[New idea", "work/New idea.md"),
        ("[[Notes/Caf%C3%A9%2520|my café", "work/Notes/Café%20.md"),
        ("[[../Caf%C3%A9", "Café.md"),
        ("[[New.MD", "work/New.MD"),
    ] {
        let q = pending_link(input, input.chars().count()).unwrap();
        assert_eq!(
            create_path_suggestion(&s, "source", &q).as_deref(),
            Some(expected)
        );
    }
}

#[test]
fn existing_ambiguous_headings_aliases_and_invalid_targets_do_not_offer_creation() {
    let s = notebook();
    for input in [
        "[[Reading",
        "[[Source",
        "[[../one/Reading",
        "[[#Heading",
        "[[Unknown#Heading",
        "[[|label",
        "[[",
        "[[../../Outside",
        "[[.hidden",
        "[[bad%2",
        "[[%23heading",
        "[[folder/",
        "[[..",
        "[[.",
        "![[Embed",
        "`[[Code`",
        "[[bad\\name",
    ] {
        let result = pending_link(input, input.chars().count())
            .and_then(|q| create_path_suggestion(&s, "source", &q));
        assert!(result.is_none(), "offered {result:?} for {input}");
    }
}

#[test]
fn edited_paths_use_the_same_link_encoding_and_reject_existing_or_unrepresentable_targets() {
    let s = notebook();
    assert_eq!(
        prospective_markdown_link(&s, "source", "notes/Café %20 [x].md", Some("my [source]"))
            .unwrap(),
        "[my \\[source\\]](../notes/Caf%C3%A9%20%2520%20%5Bx%5D.md)"
    );
    for path in [
        "one/READING.md",
        "work/source.MD",
        "a#b.md",
        "a:b.md",
        "../Outside.md",
        "/Outside.md",
        ".secret.md",
        "a.txt",
    ] {
        assert!(
            prospective_markdown_link(&s, "source", path, None).is_err(),
            "{path}"
        );
    }
}

#[test]
fn shared_folder_characters_do_not_reject_a_representable_relative_new_path() {
    let s = Snapshot::new(vec![Note::new(
        "source".into(),
        "odd#folder/Source.md".into(),
        "# Source".into(),
    )]);
    assert_eq!(
        prospective_markdown_link(&s, "source", "odd#folder/New.md", None).unwrap(),
        "[New](New.md)"
    );
}
