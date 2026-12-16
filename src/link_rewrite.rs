//! Keep links working when a note is renamed or moved. After the move, every
//! link that resolved to or from the moved note is resolved again by the
//! graph's own rules. A link that no longer reaches the same note gets a new
//! destination for the new location, keeping its label, heading fragment,
//! alias and embed marker byte for byte. Every new destination is verified to
//! resolve to exactly the original target; anything that cannot be made
//! unambiguous is reported, never guessed.
use crate::graph::Snapshot;
use crate::link_format::PathFormat;
use crate::linking::{resolved_by, Resolved};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
// Links slice: heading renames and canvas cards.
#[path = "link_rewrite_more.rs"]
mod more;
pub use more::{canvas_cards, edit_plan, fragment_range, LinkEdit};

/// One source note's new text, to save with its revision precondition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRewrite {
    pub source_id: String,
    pub path: String,
    pub expected_revision: String,
    pub text: String,
    pub links: usize,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RewritePlan {
    pub rewrites: Vec<SourceRewrite>,
    /// (source path, original link text) for links left unchanged because no
    /// unambiguous destination exists from that source.
    pub unresolved: Vec<(String, String)>,
}

impl RewritePlan {
    pub fn links(&self) -> usize {
        self.rewrites.iter().map(|r| r.links).sum()
    }
}

/// One link that must reach `target` from `source_id`, at `span` in the
/// source's text in the `after` snapshot.
#[derive(Debug, Clone)]
pub struct Want {
    pub source_id: String,
    pub span: Range<usize>,
    pub target: String,
    pub wiki: bool,
}

/// Plan rewrites after `moved` changed path between `before` and `after`
/// (same text everywhere; only the moved note's path differs).
pub fn plan(before: &Snapshot, after: &Snapshot, moved: &str) -> RewritePlan {
    // Links slice: how each link named its note before the move, so it is
    // written the same way after (see `kind_of`).
    let mut kinds = HashMap::new();
    let wants = before
        .connections
        .iter()
        .filter(|c| c.resolution == "resolved")
        .filter(|c| c.source_id == moved || c.target_id.as_deref() == Some(moved))
        .filter_map(|c| {
            let target = c.target_id.clone()?;
            let wiki = c.provenance == "explicit_wikilink";
            let source = before.note(&c.source_id).ok()?;
            let to = before.note(&target).ok()?;
            kinds.insert(
                (c.source_id.clone(), c.byte_start),
                kind_of(&source.path, target_part(&c.target_text), &to.path, wiki),
            );
            Some(Want {
                source_id: c.source_id.clone(),
                span: c.byte_start..c.byte_end,
                target,
                wiki,
            })
        })
        .collect();
    fix_with(after, wants, &kinds)
}

/// Links slice: the note part of a decoded link destination.
fn target_part(decoded: &str) -> &str {
    decoded.split_once('#').map_or(decoded, |(t, _)| t)
}

/// Links slice: the rule a resolved link used. A wikilink without a folder
/// is always a name; a Markdown link that resolved from its note's folder is
/// a relative path (as any Markdown reader would follow it).
fn kind_of(source_path: &str, target: &str, target_path: &str, wiki: bool) -> Resolved {
    if wiki && !target.contains('/') && !target.is_empty() {
        Resolved::Name
    } else {
        resolved_by(source_path, target, target_path)
    }
}

/// Links slice: the form a rewritten link keeps.
fn format_for(kind: Option<Resolved>, original_target: &str, wiki: bool) -> PathFormat {
    match kind {
        Some(Resolved::Name) => PathFormat::Shortest,
        Some(Resolved::Absolute) => PathFormat::Absolute,
        Some(Resolved::Relative | Resolved::Source) => PathFormat::Relative,
        // Without the earlier state (a merge), read the text: a wikilink
        // without a folder is a name; other forms keep a relative path.
        None if wiki && !original_target.contains('/') => PathFormat::Shortest,
        None if wiki && !original_target.starts_with('.') => PathFormat::Absolute,
        None => PathFormat::Relative,
    }
}

/// Rewrite every wanted link that does not already reach its target in
/// `after`, verifying each new form.
pub fn fix(after: &Snapshot, wants: Vec<Want>) -> RewritePlan {
    fix_with(after, wants, &HashMap::new())
}

/// `fix`, keeping each link's earlier form (links slice): a link that still
/// reaches its note by a different rule than before (a relative Markdown
/// path that now only matches by file name) is rewritten in its own form.
fn fix_with(
    after: &Snapshot,
    wants: Vec<Want>,
    kinds: &HashMap<(String, usize), Resolved>,
) -> RewritePlan {
    let sources: std::collections::HashSet<&str> =
        wants.iter().map(|w| w.source_id.as_str()).collect();
    let now: HashMap<(&str, usize, usize), &crate::Connection> = after
        .connections
        .iter()
        .filter(|c| sources.contains(c.source_id.as_str()))
        .map(|c| ((c.source_id.as_str(), c.byte_start, c.byte_end), c))
        .collect();
    let mut by_source: BTreeMap<&str, Vec<(Range<usize>, &str, bool, Option<Resolved>)>> =
        BTreeMap::new();
    for w in &wants {
        let key = (w.source_id.as_str(), w.span.start, w.span.end);
        let kind = kinds.get(&(w.source_id.clone(), w.span.start)).copied();
        if let Some(c) = now.get(&key) {
            if c.target_id.as_deref() == Some(w.target.as_str()) {
                // Links slice: still reaching it by the same kind of rule.
                let same_rule = match kind {
                    None | Some(Resolved::Name | Resolved::Source) => true,
                    Some(kind) => match (after.note(&w.source_id), after.note(&w.target)) {
                        (Ok(source), Ok(to)) => {
                            kind_of(&source.path, target_part(&c.target_text), &to.path, w.wiki)
                                == kind
                        }
                        _ => true,
                    },
                };
                if same_rule {
                    continue;
                }
            }
        }
        by_source.entry(w.source_id.as_str()).or_default().push((
            w.span.clone(),
            w.target.as_str(),
            w.wiki,
            kind,
        ));
    }
    let mut plan = RewritePlan::default();
    for (source_id, mut links) in by_source {
        let Ok(note) = after.note(source_id) else {
            continue;
        };
        let mut text = note.text.to_string();
        let mut count = 0;
        links.sort_by(|a, b| b.0.start.cmp(&a.0.start));
        for (mut span, target, wiki, kind) in links {
            // The parser's wiki-link span can stop before the final `]`.
            if wiki
                && text.get(span.clone()).is_some_and(|t| !t.ends_with("]]"))
                && text
                    .get(span.end..)
                    .is_some_and(|rest| rest.starts_with(']'))
            {
                span.end += 1;
            }
            let Some(original) = text.get(span.clone()).map(str::to_owned) else {
                continue;
            };
            let replacement = if wiki {
                rewrite_wiki(after, source_id, target, &original, kind)
            } else {
                rewrite_markdown(after, source_id, target, &original, kind)
            };
            match replacement {
                Some(new) if new != original => {
                    text.replace_range(span, &new);
                    count += 1;
                }
                Some(_) => {}
                None => plan.unresolved.push((note.path.clone(), original)),
            }
        }
        if count > 0 {
            plan.rewrites.push(SourceRewrite {
                source_id: source_id.to_owned(),
                path: note.path.clone(),
                expected_revision: note.revision.clone(),
                text,
                links: count,
            });
        }
    }
    plan
}

/// `[[target#fragment|alias]]` (optionally `![[…]]`) with a new target part,
/// written in the link's own form (links slice): a name stays a name unless
/// another note shares it, a path from the notebook folder stays one, and a
/// relative path stays relative. The new form is verified to reach exactly
/// `target`.
fn rewrite_wiki(
    after: &Snapshot,
    source: &str,
    target: &str,
    original: &str,
    kind: Option<Resolved>,
) -> Option<String> {
    let open = original.find("[[")?;
    let close = original.rfind("]]")?;
    let inner = original.get(open + 2..close)?;
    let (name, alias) = match inner.split_once('|') {
        Some((n, a)) => (n, Some(a)),
        None => (inner, None),
    };
    let fragment = name.find('#').map(|i| &name[i..]).unwrap_or("");
    let old_name = &name[..name.len() - fragment.len()];
    let format = format_for(kind, old_name, true);
    let mut new_name = crate::link_format::wiki_name(after, source, target, format).ok()?;
    // A name written with its `.md` keeps it.
    if old_name.to_lowercase().ends_with(".md") {
        new_name.push_str(&old_name[old_name.len() - 3..]);
        let reaches = crate::linking::wiki_candidates(after, source, &new_name)
            .is_ok_and(|f| matches!(f.as_slice(), [n] if n.id == target));
        if !reaches {
            new_name.truncate(new_name.len() - 3);
        }
    }
    let alias = alias.map(|a| format!("|{a}")).unwrap_or_default();
    Some(format!(
        "{}[[{new_name}{fragment}{alias}]]{}",
        &original[..open],
        &original[close + 2..]
    ))
}

/// `[label](destination#fragment)` with a new destination path, in the
/// link's own form (links slice; see `rewrite_wiki`).
fn rewrite_markdown(
    after: &Snapshot,
    source: &str,
    target: &str,
    original: &str,
    kind: Option<Resolved>,
) -> Option<String> {
    let split = original.rfind("](")?;
    if !original.ends_with(')') {
        return None;
    }
    let mut destination = &original[split + 2..original.len() - 1];
    if destination.starts_with('<') && destination.ends_with('>') && destination.len() >= 2 {
        destination = &destination[1..destination.len() - 1];
    }
    // A title or spaces after the destination: leave the link alone.
    if destination.contains([' ', '"', '\'']) {
        return None;
    }
    let fragment = destination
        .find('#')
        .map(|i| &destination[i..])
        .unwrap_or("");
    let old_path = &destination[..destination.len() - fragment.len()];
    let format = format_for(kind, old_path, false);
    let new_path = crate::link_format::markdown_path(after, source, target, format).ok()?;
    Some(format!("{}]({new_path}{fragment})", &original[..split]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Note;
    use crate::linking::wiki_target_text;

    fn snapshot(notes: &[(&str, &str, &str)]) -> Snapshot {
        Snapshot::new(
            notes
                .iter()
                .map(|(id, path, text)| Note::new((*id).into(), (*path).into(), (*text).into()))
                .collect(),
        )
    }
    fn moved(
        notes: &[(&'static str, &'static str, &'static str)],
        id: &str,
        to: &'static str,
    ) -> Snapshot {
        snapshot(
            &notes
                .iter()
                .map(|(i, p, t)| (*i, if *i == id { to } else { *p }, *t))
                .collect::<Vec<_>>(),
        )
    }
    /// Every rewritten source still links to what it linked to before.
    fn resolves_like_before(before: &Snapshot, after: &Snapshot, plan: &RewritePlan) {
        let notes: Vec<_> = after
            .notes
            .iter()
            .map(|n| {
                let text = plan
                    .rewrites
                    .iter()
                    .find(|r| r.source_id == n.id)
                    .map_or(n.text.to_string(), |r| r.text.clone());
                Note::new(n.id.clone(), n.path.clone(), text)
            })
            .collect();
        let fixed = Snapshot::new(notes);
        let targets = |s: &Snapshot| {
            let mut t: Vec<_> = s
                .connections
                .iter()
                .map(|c| (c.source_id.clone(), c.target_id.clone()))
                .collect();
            t.sort();
            t
        };
        assert_eq!(targets(&fixed), targets(before));
    }

    #[test]
    fn renaming_rewrites_links_that_named_the_file_and_keeps_labels_fragments_and_aliases() {
        let notes = [
            ("t", "Old.md", "# Heading\n\nBody without its own title link."),
            (
                "s",
                "Source.md",
                "[[Old]] and [[Old#Heading|see this]] and ![[Old]].\n[x](Old.md) and [y](Old.md#heading) and [z](<Old.md>).\n",
            ),
            ("u", "Untitled.md", "No links here."),
        ];
        let before = snapshot(&notes);
        let after = moved(&notes, "t", "Renamed.md");
        let plan = plan(&before, &after, "t");
        assert!(plan.unresolved.is_empty(), "{:?}", plan.unresolved);
        assert_eq!(plan.links(), 6);
        let text = &plan.rewrites[0].text;
        assert_eq!(
            text,
            "[[Renamed]] and [[Renamed#Heading|see this]] and ![[Renamed]].\n[x](Renamed.md) and [y](Renamed.md#heading) and [z](Renamed.md).\n"
        );
        assert_eq!(
            plan.rewrites[0].expected_revision,
            before.note("s").unwrap().revision
        );
        resolves_like_before(&before, &after, &plan);
    }

    #[test]
    fn links_by_title_still_resolve_and_are_left_alone() {
        let notes = [
            ("t", "Old.md", "# Garden notes\n\nText."),
            ("s", "Source.md", "See [[Garden notes]]."),
        ];
        let before = snapshot(&notes);
        let after = moved(&notes, "t", "Renamed.md");
        assert_eq!(plan(&before, &after, "t"), RewritePlan::default());
    }

    #[test]
    fn moving_between_folders_fixes_inbound_and_the_moved_notes_own_relative_links() {
        let notes = [
            (
                "m",
                "A/Note.md",
                "Links to [o](Other.md) and [[Other]] and [self](Note.md).",
            ),
            ("o", "A/Other.md", "Back to [n](Note.md)."),
            ("r", "Root.md", "Root link [n](A/Note.md)."),
        ];
        let before = snapshot(&notes);
        let after = moved(&notes, "m", "B/Note.md");
        let plan = plan(&before, &after, "m");
        assert!(plan.unresolved.is_empty(), "{:?}", plan.unresolved);
        let get = |id: &str| {
            plan.rewrites
                .iter()
                .find(|r| r.source_id == id)
                .unwrap()
                .text
                .clone()
        };
        assert_eq!(
            get("m"),
            "Links to [o](../A/Other.md) and [[Other]] and [self](Note.md)."
        );
        assert_eq!(get("o"), "Back to [n](../B/Note.md).");
        assert_eq!(get("r"), "Root link [n](B/Note.md).");
        resolves_like_before(&before, &after, &plan);
    }

    #[test]
    fn an_ambiguous_new_name_is_reported_not_guessed() {
        let notes = [
            ("t", "Old.md", "Plain."),
            (
                "dup",
                "Folder/Renamed.md",
                "Another note with the same file name.",
            ),
            ("s", "Source.md", "[[Old]]"),
        ];
        let before = snapshot(&notes);
        let after = moved(&notes, "t", "Renamed.md");
        let plan = plan(&before, &after, "t");
        // The bare name would be ambiguous; the verified path is used instead.
        let text = &plan.rewrites[0].text;
        assert_eq!(
            text,
            "[[Renamed]]"
                .replace("Renamed", &wiki_target_text(&after, "s", "t").unwrap())
                .as_str()
        );
        resolves_like_before(&before, &after, &plan);
    }
}
