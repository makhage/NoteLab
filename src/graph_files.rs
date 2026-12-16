//! Links to notebook files that are not notes: pictures, PDFs and other
//! attachments. A link is a file link only when it names no note and an
//! existing file. `![[photo.png]]` and `[[Plan.pdf]]` find a file by its path
//! from the notebook's top, by the end of its path (`img/photo.png`), or by
//! name anywhere (the shortest path wins); `![alt](img/photo.png)` and
//! `[Plan](Plan.pdf)` look in the note's folder, then at the top, then by
//! name. Names compare without case, as note names do.
use serde::Serialize;
use std::collections::HashMap;

/// Files that are not notes, kept for classifying links, at most.
pub const MAX_FILES: usize = 20_000;

/// One link (or embed) from a note to a notebook file that is not a note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileLink {
    pub source_id: String,
    /// The file's path in the notebook, with `/` separators.
    pub path: String,
    /// The destination as written (decoded).
    pub target_text: String,
    /// Shown in place (`![…](…)`, `![[…]]`) rather than linked.
    pub embed: bool,
    /// A wiki link, which also has a connection record carrying
    /// `target_file`. Markdown links to files have no connection record.
    pub wiki: bool,
    pub byte_start: usize,
    pub byte_end: usize,
    pub line: usize,
}

/// The notebook's non-note files, findable by path and by name.
#[derive(Default)]
pub(crate) struct FileNames<'a> {
    /// Lowercased path to path.
    paths: HashMap<String, &'a str>,
    /// Lowercased file name to paths, shortest first.
    names: HashMap<String, Vec<&'a str>>,
}
impl<'a> FileNames<'a> {
    pub fn new(files: &'a [String]) -> Self {
        let mut index = Self::default();
        for path in files {
            index.paths.insert(path.to_lowercase(), path.as_str());
            index
                .names
                .entry(file_name(path).to_lowercase())
                .or_default()
                .push(path.as_str());
        }
        for paths in index.names.values_mut() {
            paths.sort_by(|a, b| shortest(a, b));
        }
        index
    }
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }
    /// The file `target` names from a note in `folder`, if any. Targets
    /// without an extension, Markdown targets and addresses are never files.
    pub fn resolve(&self, target: &str, wiki: bool, folder: &str) -> Option<&'a str> {
        let target = target.trim();
        if self.is_empty() {
            return None;
        }
        // `photo.png?v=2`: also try without the query.
        let plain = target.split('?').next().unwrap_or(target);
        std::iter::once(target)
            .chain((plain != target).then_some(plain))
            .filter(|t| has_file_extension(t))
            .find_map(|t| self.resolve_one(t, wiki, folder))
    }
    fn resolve_one(&self, target: &str, wiki: bool, folder: &str) -> Option<&'a str> {
        let exact = |base: &str| {
            super::normalized_join(base, target)
                .and_then(|p| self.paths.get(&p.to_lowercase()).copied())
        };
        // A leading `/` starts at the notebook's top.
        if let Some(rest) = target.strip_prefix('/') {
            return super::normalized_join("", rest)
                .and_then(|p| self.paths.get(&p.to_lowercase()).copied());
        }
        if wiki {
            if let Some(p) = exact("") {
                return Some(p);
            }
            if target.contains('/') {
                let lower = target.trim_start_matches('/').to_lowercase();
                let suffix = format!("/{lower}");
                return self
                    .names
                    .get(file_name(&lower))?
                    .iter()
                    .copied()
                    .find(|p| {
                        let p = p.to_lowercase();
                        p == lower || p.ends_with(&suffix)
                    });
            }
        } else {
            if let Some(p) = exact(folder) {
                return Some(p);
            }
            if !folder.is_empty() {
                if let Some(p) = exact("") {
                    return Some(p);
                }
            }
            if target.contains('/') {
                return None;
            }
        }
        self.names.get(&target.to_lowercase())?.first().copied()
    }
}

/// A last path part with an extension that is not a note's (`.md`) and no
/// address scheme or Windows separator.
fn has_file_extension(target: &str) -> bool {
    if target.contains(':') || target.contains('\\') {
        return false;
    }
    let name = file_name(target);
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => {
            let ext = &name[i + 1..];
            !ext.eq_ignore_ascii_case("md") && ext.chars().all(|c| c.is_alphanumeric())
        }
        _ => false,
    }
}
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
/// Shortest path first: fewest folders, then fewest characters, then by name.
fn shortest(a: &str, b: &str) -> std::cmp::Ordering {
    let depth = |p: &str| p.matches('/').count();
    (depth(a), a.len(), a.to_lowercase()).cmp(&(depth(b), b.len(), b.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{graph::Note, Snapshot};

    fn files() -> Vec<String> {
        [
            "photo.png",
            "img/photo.png",
            "img/deep/Chart.PNG",
            "docs/Plan.pdf",
            "Work/notes.txt",
            "README",
        ]
        .map(String::from)
        .to_vec()
    }

    #[test]
    fn names_paths_and_folders_find_files_and_never_notes_or_addresses() {
        let files = files();
        let index = FileNames::new(&files);
        // Wiki: by path, by the end of a path, by name (shortest path wins).
        assert_eq!(index.resolve("photo.png", true, "Work"), Some("photo.png"));
        assert_eq!(
            index.resolve("img/photo.png", true, ""),
            Some("img/photo.png")
        );
        assert_eq!(
            index.resolve("deep/chart.png", true, ""),
            Some("img/deep/Chart.PNG")
        );
        assert_eq!(index.resolve("Plan.pdf", true, ""), Some("docs/Plan.pdf"));
        assert_eq!(index.resolve("plan.PDF", true, ""), Some("docs/Plan.pdf"));
        assert_eq!(index.resolve("other/plan.pdf", true, ""), None);
        // Markdown: the note's folder first, then the top, then by name.
        assert_eq!(
            index.resolve("notes.txt", false, "Work"),
            Some("Work/notes.txt")
        );
        assert_eq!(
            index.resolve("../photo.png", false, "Work"),
            Some("photo.png")
        );
        assert_eq!(
            index.resolve("img/photo.png", false, "Work"),
            Some("img/photo.png")
        );
        assert_eq!(
            index.resolve("Chart.png", false, "Work"),
            Some("img/deep/Chart.PNG")
        );
        assert_eq!(index.resolve("nope/Chart.png", false, ""), None);
        assert_eq!(index.resolve("photo.png?v=2", false, ""), Some("photo.png"));
        assert_eq!(
            index.resolve("/img/photo.png", false, "Work"),
            Some("img/photo.png")
        );
        assert_eq!(
            index.resolve("/img/photo.png", true, ""),
            Some("img/photo.png")
        );
        // Never: notes, names without an extension, missing files, addresses.
        for target in [
            "README",
            "Idea",
            "Idea.md",
            "missing.png",
            "https://example.invalid/photo.png",
            "C:\\photo.png",
            "../../photo.png",
            ".png",
        ] {
            assert_eq!(index.resolve(target, true, "Work"), None, "{target}");
            assert_eq!(index.resolve(target, false, "Work"), None, "{target}");
        }
        assert_eq!(FileNames::new(&[]).resolve("photo.png", true, ""), None);
    }

    #[test]
    fn file_links_are_classified_once_and_notes_keep_precedence() {
        let notes = vec![
            Note::new(
                "a".into(),
                "Work/A.md".into(),
                "# A\n\n![[photo.png]] [[Plan.pdf]] [[Plan]] [[Missing]] [[nowhere.png]]\n\n![chart](../img/deep/Chart.PNG) [notes](notes.txt) [web](https://example.invalid/x.png)\n".into(),
            ),
            Note::new("p".into(), "Plan.md".into(), "# Plan".into()),
        ];
        let without = Snapshot::new(notes.clone());
        let with = Snapshot::with_files(notes, files());
        // Without files nothing changes: same records and the same revision.
        assert!(without.file_links.is_empty());
        assert!(without.connections.iter().all(|c| c.target_file.is_none()));
        let names = |s: &Snapshot| -> Vec<(String, String, Option<String>)> {
            s.connections
                .iter()
                .map(|c| {
                    (
                        c.target_text.clone(),
                        c.resolution.to_string(),
                        c.target_file.clone(),
                    )
                })
                .collect()
        };
        assert_eq!(
            names(&with),
            vec![
                (
                    "photo.png".into(),
                    "missing".into(),
                    Some("photo.png".into())
                ),
                (
                    "Plan.pdf".into(),
                    "missing".into(),
                    Some("docs/Plan.pdf".into())
                ),
                ("Plan".into(), "resolved".into(), None),
                ("Missing".into(), "missing".into(), None),
                ("nowhere.png".into(), "missing".into(), None),
            ],
            "file links keep their resolution and gain a target file"
        );
        assert_eq!(
            names(&with)
                .into_iter()
                .map(|(t, r, _)| (t, r))
                .collect::<Vec<_>>(),
            names(&without)
                .into_iter()
                .map(|(t, r, _)| (t, r))
                .collect::<Vec<_>>(),
            "no connection record is added, removed or re-resolved"
        );
        let links: Vec<_> = with
            .file_links("a")
            .iter()
            .map(|f| (f.path.as_str(), f.embed, f.wiki, f.line))
            .collect();
        assert_eq!(
            links,
            vec![
                ("photo.png", true, true, 3),
                ("docs/Plan.pdf", false, true, 3),
                ("img/deep/Chart.PNG", true, false, 5),
                ("Work/notes.txt", false, false, 5),
            ]
        );
        assert!(with.file_links("p").is_empty());
        assert!(with.file_links("unknown").is_empty());
        assert_ne!(with.graph_revision, without.graph_revision);
        // A notebook whose links name no file keeps its revision.
        let plain = vec![Note::new("n".into(), "N.md".into(), "[[Other]]".into())];
        assert_eq!(
            Snapshot::with_files(plain.clone(), files()).graph_revision,
            Snapshot::new(plain).graph_revision
        );
    }
}
