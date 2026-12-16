//! Links slice: rewrites that are not note moves. Renaming a heading changes
//! the fragment of every link that reached it; moving a note changes the
//! `file` of every canvas card that showed it. Plans only: the vault writes
//! them with the same revision checks as any other save.
use super::{RewritePlan, SourceRewrite};
use crate::canvas::Canvas;
use crate::graph::Snapshot;
use std::collections::BTreeMap;
use std::ops::Range;

/// One replacement in one note's text, at byte `range` of the text in the
/// snapshot. `link` counts it as a link in the plan's totals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkEdit {
    pub note_id: String,
    pub range: Range<usize>,
    pub text: String,
    pub link: bool,
}

/// The byte range of the fragment (after `#`) in the link at `span` of
/// `text`: `[[note#fragment|alias]]` or `[label](path#fragment)`.
pub fn fragment_range(text: &str, span: Range<usize>, wiki: bool) -> Option<Range<usize>> {
    let link = text.get(span.clone())?;
    if wiki {
        let open = link.find("[[")? + 2;
        // The parser's span can stop before the final `]`.
        let close = link[open..]
            .find("]]")
            .map(|i| open + i)
            .or_else(|| link.ends_with(']').then(|| link.len() - 1))
            .unwrap_or(link.len());
        let inner = &link[open..close];
        let name_end = inner.find('|').unwrap_or(inner.len());
        let hash = inner[..name_end].find('#')?;
        Some(span.start + open + hash + 1..span.start + open + name_end)
    } else {
        let split = link.rfind("](")? + 2;
        if !link.ends_with(')') {
            return None;
        }
        let mut dest = split..link.len() - 1;
        if link[dest.clone()].starts_with('<') && link[dest.clone()].ends_with('>') {
            dest = dest.start + 1..dest.end - 1;
        }
        let hash = link[dest.clone()].find('#')?;
        Some(span.start + dest.start + hash + 1..span.start + dest.end)
    }
}

/// Apply `edits` to the notes' texts in `snapshot`, one rewrite per note
/// with its revision precondition. Overlapping edits in one note make the
/// whole plan fail rather than guess.
pub fn edit_plan(snapshot: &Snapshot, edits: Vec<LinkEdit>) -> Option<RewritePlan> {
    let mut by_note: BTreeMap<String, Vec<LinkEdit>> = BTreeMap::new();
    for e in edits {
        by_note.entry(e.note_id.clone()).or_default().push(e);
    }
    let mut plan = RewritePlan::default();
    for (id, mut edits) in by_note {
        let note = snapshot.note(&id).ok()?;
        edits.sort_by(|a, b| b.range.start.cmp(&a.range.start));
        let mut text = note.text.to_string();
        let mut floor = usize::MAX;
        let mut links = 0;
        for e in edits {
            if e.range.end > floor
                || e.range.start > e.range.end
                || !text.is_char_boundary(e.range.start)
                || !text.is_char_boundary(e.range.end)
                || e.range.end > text.len()
            {
                return None;
            }
            floor = e.range.start;
            if text[e.range.clone()] == e.text {
                continue;
            }
            text.replace_range(e.range.clone(), &e.text);
            links += usize::from(e.link);
        }
        if text != note.text {
            plan.rewrites.push(SourceRewrite {
                source_id: id,
                path: note.path.clone(),
                expected_revision: note.revision.clone(),
                text,
                links,
            });
        }
    }
    Some(plan)
}

/// Point the canvas's file cards that show `old` at `new` (paths compare
/// without regard to letter case). Returns how many cards changed.
pub fn canvas_cards(canvas: &mut Canvas, old: &str, new: &str) -> usize {
    let old = old.to_lowercase();
    let mut changed = 0;
    for node in &mut canvas.nodes {
        if node.kind == "file" && node.file.as_ref().is_some_and(|f| f.to_lowercase() == old) {
            node.file = Some(new.to_owned());
            changed += 1;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Note;

    #[test]
    fn fragments_are_found_in_both_link_forms() {
        let text = "[[Plan#Old heading|see]] [x](Plan.md#old-heading) [[Plan]] [y](<Plan.md#a>)";
        let s = Snapshot::new(vec![
            Note::new("s".into(), "S.md".into(), text.into()),
            Note::new(
                "p".into(),
                "Plan.md".into(),
                "# Plan\n\n## Old heading".into(),
            ),
        ]);
        let links = s.neighbors("s", false).unwrap();
        let found: Vec<_> = links
            .iter()
            .map(|c| {
                fragment_range(
                    text,
                    c.byte_start..c.byte_end,
                    c.provenance == "explicit_wikilink",
                )
                .map(|r| &text[r])
            })
            .collect();
        assert_eq!(
            found,
            vec![Some("Old heading"), Some("old-heading"), None, Some("a")]
        );
        let edits = links
            .iter()
            .take(2)
            .zip(["New heading", "new-heading"])
            .map(|(c, new)| LinkEdit {
                note_id: "s".into(),
                range: fragment_range(
                    text,
                    c.byte_start..c.byte_end,
                    c.provenance == "explicit_wikilink",
                )
                .unwrap(),
                text: new.into(),
                link: true,
            })
            .collect();
        let plan = edit_plan(&s, edits).unwrap();
        assert_eq!(plan.links(), 2);
        assert_eq!(
            plan.rewrites[0].text,
            "[[Plan#New heading|see]] [x](Plan.md#new-heading) [[Plan]] [y](<Plan.md#a>)"
        );
        assert_eq!(
            plan.rewrites[0].expected_revision,
            s.note("s").unwrap().revision
        );
        // Overlapping edits are refused.
        let overlap = vec![
            LinkEdit {
                note_id: "s".into(),
                range: 0..5,
                text: "x".into(),
                link: true,
            },
            LinkEdit {
                note_id: "s".into(),
                range: 3..8,
                text: "y".into(),
                link: true,
            },
        ];
        assert!(edit_plan(&s, overlap).is_none());
    }

    fn moved(notes: &[(&str, &str, &str)], id: &str, to: &str) -> (Snapshot, Snapshot) {
        let make = |moved: bool| {
            Snapshot::new(
                notes
                    .iter()
                    .map(|(i, p, t)| {
                        let path = if moved && *i == id { to } else { p };
                        Note::new((*i).into(), path.into(), (*t).into())
                    })
                    .collect(),
            )
        };
        (make(false), make(true))
    }

    #[test]
    fn renames_keep_each_links_form_and_its_block_name() {
        let source = "[[Old#^b1]] [[Notes/Old|path]] [[../Notes/Old]] [a](../Notes/Old.md#^b1) [b](Notes/Old.md) [c](Old.md)";
        let notes = [
            ("t", "Notes/Old.md", "# Some title\n\nA block ^b1\n"),
            ("s", "Journal/Day.md", source),
            ("dup", "Else/Renamed.md", ""),
        ];
        // The short name would be shared: the path from the notebook folder.
        let (before, after) = moved(&notes, "t", "Archive/Renamed.md");
        let plan = super::super::plan(&before, &after, "t");
        assert!(plan.unresolved.is_empty(), "{:?}", plan.unresolved);
        assert_eq!(
            plan.rewrites[0].text,
            "[[Archive/Renamed#^b1]] [[Archive/Renamed|path]] [[../Archive/Renamed]] [a](../Archive/Renamed.md#^b1) [b](Archive/Renamed.md) [c](Archive/Renamed.md)"
        );
        // A unique new name stays short.
        let (before, after) = moved(&notes, "t", "Archive/Fresh.md");
        let plan = super::super::plan(&before, &after, "t");
        assert_eq!(
            plan.rewrites[0].text,
            "[[Fresh#^b1]] [[Archive/Fresh|path]] [[../Archive/Fresh]] [a](../Archive/Fresh.md#^b1) [b](Archive/Fresh.md) [c](Fresh.md)"
        );
        // Every rewritten link reaches the same note, block name and all.
        let fixed = Snapshot::new(vec![
            Note::new(
                "t".into(),
                "Archive/Fresh.md".into(),
                "# Some title\n\nA block ^b1\n".into(),
            ),
            Note::new(
                "s".into(),
                "Journal/Day.md".into(),
                plan.rewrites[0].text.clone(),
            ),
            Note::new("dup".into(), "Else/Renamed.md".into(), String::new()),
        ]);
        let links = fixed.neighbors("s", false).unwrap();
        assert_eq!(links.len(), 6);
        assert!(links.iter().all(|c| c.target_id.as_deref() == Some("t")));
        assert_eq!(links[0].fragment.as_deref(), Some("^b1"));
    }

    #[test]
    fn canvas_file_cards_follow_a_moved_note() {
        let mut canvas = Canvas::parse(
            r##"{"nodes":[
              {"id":"a","type":"file","x":0,"y":0,"width":10,"height":10,"file":"Notes/Plan.md","subpath":"#Goals"},
              {"id":"b","type":"file","x":0,"y":0,"width":10,"height":10,"file":"notes/plan.md"},
              {"id":"c","type":"file","x":0,"y":0,"width":10,"height":10,"file":"Other.md"},
              {"id":"d","type":"text","x":0,"y":0,"width":10,"height":10,"text":"Notes/Plan.md"}
            ]}"##,
        )
        .unwrap();
        assert_eq!(
            canvas_cards(&mut canvas, "Notes/Plan.md", "Archive/Plan.md"),
            2
        );
        let files: Vec<_> = canvas.nodes.iter().map(|n| n.file.as_deref()).collect();
        assert_eq!(
            files,
            vec![
                Some("Archive/Plan.md"),
                Some("Archive/Plan.md"),
                Some("Other.md"),
                None
            ]
        );
        // Fields this app does not use survive.
        assert!(canvas.to_text().unwrap().contains("subpath"));
    }
}
