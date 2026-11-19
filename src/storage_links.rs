//! Links slice: writes that keep links working beyond note moves. Canvas
//! cards follow a renamed note, and a heading rename writes the renamed
//! note and every note whose links reached the heading in one locked step,
//! each with its revision precondition.
use super::*;
use crate::link_rewrite::RewritePlan;

/// What a multi-note link rewrite did.
pub struct LinkPlanReport {
    pub snapshot: Snapshot,
    /// Links rewritten (not counting the first note's own change).
    pub links_updated: usize,
    /// Paths of the other notes that were rewritten.
    pub notes_updated: Vec<String>,
    /// (path, error) for notes that could not be rewritten.
    pub failed: Vec<(String, String)>,
}

impl Vault {
    /// Save `first` (its id, expected revision and new text), then every
    /// rewrite in `plan`, under one vault lock. Nothing is written when the
    /// first note has changed; a later note that changed is reported in
    /// `failed` and left as it is.
    pub fn apply_link_plan(
        &self,
        first: (&str, &str, &str),
        plan: RewritePlan,
    ) -> Result<LinkPlanReport> {
        let (id, expected, text) = first;
        let total = plan.rewrites.iter().map(|r| r.text.len()).sum::<usize>();
        if text.len() > MAX_NOTE_BYTES
            || plan.rewrites.iter().any(|r| r.text.len() > MAX_NOTE_BYTES)
            || total > MAX_VAULT_BYTES
        {
            return Err(Error::Invalid(
                "Updating the links would exceed the notebook's size limits; nothing was changed"
                    .into(),
            ));
        }
        let _lock = self.lock()?;
        let snapshot = self.snapshot_locked()?;
        self.write_locked(&snapshot, id, expected, text)?;
        let mut report = LinkPlanReport {
            snapshot,
            links_updated: 0,
            notes_updated: Vec::new(),
            failed: Vec::new(),
        };
        for r in plan.rewrites.into_iter().filter(|r| r.source_id != id) {
            match self.write_locked(
                &report.snapshot,
                &r.source_id,
                &r.expected_revision,
                &r.text,
            ) {
                Ok(_) => {
                    report.links_updated += r.links;
                    report.notes_updated.push(r.path);
                }
                Err(e) => report.failed.push((r.path, e.to_string())),
            }
        }
        report.snapshot = self.snapshot_locked()?;
        Ok(report)
    }

    /// Point every canvas file card that showed `old` at `new`. Each canvas
    /// is read and saved with its revision, so a canvas changed meanwhile is
    /// reported, never overwritten.
    pub(super) fn move_canvas_cards(&self, old: &str, new: &str, report: &mut RenameReport) {
        let Ok(paths) = self.canvases() else {
            report.failed.push((
                "canvases".into(),
                "Could not list the notebook's canvases".into(),
            ));
            return;
        };
        for path in paths {
            let Ok((mut canvas, revision)) = self.read_canvas(&path) else {
                continue;
            };
            if crate::link_rewrite::canvas_cards(&mut canvas, old, new) == 0 {
                continue;
            }
            match self.save_canvas(&path, Some(&revision), &canvas) {
                Ok(_) => report.canvases_updated.push(path),
                Err(e) => report.failed.push((path, e.to_string())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Vault;
    use std::fs;

    fn fixture(files: &[(&str, &str)]) -> (tempfile::TempDir, Vault) {
        let parent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        let dir = tempfile::tempdir_in(parent).unwrap();
        for (path, text) in files {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let v = Vault::open(dir.path()).unwrap();
        (dir, v)
    }

    #[test]
    fn renaming_a_note_moves_canvas_cards_that_show_it() {
        let card = |file: &str| {
            format!(
                r#"{{"nodes":[{{"id":"a","type":"file","x":0,"y":0,"width":10,"height":10,"file":"{file}"}}],"edges":[]}}"#
            )
        };
        let (dir, v) = fixture(&[
            ("Notes/Plan.md", "# Plan"),
            ("Board.canvas", &card("Notes/Plan.md")),
            ("Sub/Other.canvas", &card("Elsewhere.md")),
        ]);
        fs::create_dir(dir.path().join("Archive")).unwrap();
        let s = v.snapshot().unwrap();
        let n = &s.notes[0];
        let other_before = fs::read_to_string(dir.path().join("Sub/Other.canvas")).unwrap();
        let report = v.rename(&n.id, &n.revision, "Archive/Plan.md").unwrap();
        assert_eq!(report.canvases_updated, vec!["Board.canvas".to_owned()]);
        assert!(report.failed.is_empty());
        let (board, _) = v.read_canvas("Board.canvas").unwrap();
        assert_eq!(board.nodes[0].file.as_deref(), Some("Archive/Plan.md"));
        assert_eq!(
            fs::read_to_string(dir.path().join("Sub/Other.canvas")).unwrap(),
            other_before
        );
    }

    #[test]
    fn a_link_plan_writes_the_first_note_then_the_rest_with_revision_checks() {
        let (dir, v) = fixture(&[
            ("Plan.md", "# Plan\n\n## Old\n"),
            ("A.md", "[[Plan#Old]]"),
            ("B.md", "[x](Plan.md#old)"),
        ]);
        let s = v.snapshot().unwrap();
        let id = |p: &str| s.notes.iter().find(|n| n.path == p).unwrap().clone();
        let (plan, a, b) = (id("Plan.md"), id("A.md"), id("B.md"));
        let edits = vec![
            crate::link_rewrite::LinkEdit {
                note_id: a.id.clone(),
                range: 7..10,
                text: "New".into(),
                link: true,
            },
            crate::link_rewrite::LinkEdit {
                note_id: b.id.clone(),
                range: 12..15,
                text: "new".into(),
                link: true,
            },
        ];
        let rewrite = crate::link_rewrite::edit_plan(&s, edits).unwrap();
        // B changes on disk first: it is reported, not overwritten.
        fs::write(dir.path().join("B.md"), "changed").unwrap();
        let report = v
            .apply_link_plan((&plan.id, &plan.revision, "# Plan\n\n## New\n"), rewrite)
            .unwrap();
        assert_eq!(report.links_updated, 1);
        assert_eq!(report.notes_updated, vec!["A.md".to_owned()]);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(
            fs::read_to_string(dir.path().join("A.md")).unwrap(),
            "[[Plan#New]]"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("B.md")).unwrap(),
            "changed"
        );
        // A stale first note writes nothing at all.
        let stale = v.apply_link_plan((&plan.id, &plan.revision, "# x"), Default::default());
        assert!(stale.is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join("Plan.md")).unwrap(),
            "# Plan\n\n## New\n"
        );
    }
}
