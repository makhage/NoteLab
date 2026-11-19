//! Shell slice: managing notebook folders from the app (rename, move to
//! another place) and keeping the app's notebook list in step.
//!
//! A plan is checked before anything moves: the folder must be a real
//! folder (not a link) that holds a notebook, it must not be open in this
//! window or busy in another Note Lab process (its lock is tried), the new
//! place must not exist, must be on the same disk (a move is one atomic
//! rename; nothing is copied) and must not be inside the folder itself.
//! Running a plan checks again, then renames the folder.
use crate::session::AppState;
use crate::{Error, Result};
use fs2::FileExt;
use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
};

/// A checked rename or move of a notebook folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub from: PathBuf,
    pub to: PathBuf,
}

/// A notebook folder name: not empty, no slashes, colons or control
/// characters, no leading dot or surrounding spaces, at most 200 bytes.
pub fn validate_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.trim() != name
        || name.starts_with('.')
        || name.ends_with('.')
        || name.len() > 200
        || name.chars().any(|c| c.is_control() || "/\\:".contains(c))
    {
        return Err(Error::Invalid(
            "Use a short notebook name without slashes, leading dots or surrounding spaces.".into(),
        ));
    }
    Ok(())
}

fn same_place(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(unix)]
fn device(path: &Path) -> Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(fs::metadata(path)?.dev())
}

/// The folder may be moved: a real notebook folder, open nowhere.
fn check_source(from: &Path, open: &[PathBuf]) -> Result<()> {
    let meta = fs::symlink_metadata(from)
        .map_err(|_| Error::Missing(format!("{} is no longer there", from.display())))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(Error::Invalid(format!(
            "{} is not a folder Note Lab can move",
            from.display()
        )));
    }
    let marker = from.join(".note-lab");
    if !fs::symlink_metadata(&marker).is_ok_and(|m| m.is_dir()) {
        return Err(Error::Invalid(format!(
            "{} does not hold a Note Lab notebook",
            from.display()
        )));
    }
    if open.iter().any(|o| same_place(o, from)) {
        return Err(Error::Invalid(
            "This notebook is open. Open another notebook (or close this one) first.".into(),
        ));
    }
    // Another Note Lab process (the MCP server, the command line, another
    // window) working in it right now holds its lock.
    let lock = marker.join("lock");
    if fs::symlink_metadata(&lock).is_ok_and(|m| m.is_file()) {
        let file = OpenOptions::new().read(true).write(true).open(&lock)?;
        match FileExt::try_lock_exclusive(&file) {
            Ok(()) => {
                let _ = FileExt::unlock(&file);
            }
            Err(_) => {
                return Err(Error::Invalid(
                    "Another Note Lab program is using this notebook right now. Try again when it is done.".into(),
                ))
            }
        }
    }
    Ok(())
}

fn check_target(from: &Path, to: &Path) -> Result<()> {
    if fs::symlink_metadata(to).is_ok() {
        // Only a change of letter case may name the same folder.
        let same = same_place(from, to)
            && from.file_name() != to.file_name()
            && from
                .file_name()
                .zip(to.file_name())
                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
        if !same {
            return Err(Error::Invalid(format!(
                "{} already exists. Choose another name or place.",
                to.display()
            )));
        }
    }
    let parent = to
        .parent()
        .ok_or_else(|| Error::Invalid("Choose a folder to move it into".into()))?;
    if !fs::metadata(parent).is_ok_and(|m| m.is_dir()) {
        return Err(Error::Invalid(format!(
            "{} is not an existing folder",
            parent.display()
        )));
    }
    let canon_from = from.canonicalize()?;
    if parent.canonicalize()?.starts_with(&canon_from) {
        return Err(Error::Invalid(
            "A notebook cannot move inside itself.".into(),
        ));
    }
    #[cfg(unix)]
    if device(from)? != device(parent)? {
        return Err(Error::Invalid(
            "That place is on another disk. Note Lab only moves notebooks within a disk; copy it in Finder instead.".into(),
        ));
    }
    Ok(())
}

/// Rename the notebook folder `from` to `name` in the same place.
pub fn plan_rename(from: &Path, name: &str, open: &[PathBuf]) -> Result<Plan> {
    validate_name(name)?;
    check_source(from, open)?;
    let parent = from
        .parent()
        .ok_or_else(|| Error::Invalid("This folder cannot be renamed".into()))?;
    let to = parent.join(name);
    if from.file_name().is_some_and(|n| n == name) {
        return Err(Error::Invalid("That is already its name.".into()));
    }
    check_target(from, &to)?;
    Ok(Plan {
        from: from.to_path_buf(),
        to,
    })
}

/// Move the notebook folder `from` into the folder `into`, keeping its name.
pub fn plan_move(from: &Path, into: &Path, open: &[PathBuf]) -> Result<Plan> {
    check_source(from, open)?;
    let name = from
        .file_name()
        .ok_or_else(|| Error::Invalid("This folder cannot be moved".into()))?;
    let to = into.join(name);
    if same_place(into, from.parent().unwrap_or(into)) {
        return Err(Error::Invalid("The notebook is already there.".into()));
    }
    check_target(from, &to)?;
    Ok(Plan {
        from: from.to_path_buf(),
        to,
    })
}

/// Check the plan again and rename the folder (one atomic step).
pub fn execute(plan: &Plan, open: &[PathBuf]) -> Result<()> {
    check_source(&plan.from, open)?;
    check_target(&plan.from, &plan.to)?;
    fs::rename(&plan.from, &plan.to)?;
    #[cfg(unix)]
    for dir in [plan.from.parent(), plan.to.parent()].into_iter().flatten() {
        let _ = fs::File::open(dir).and_then(|d| d.sync_all());
    }
    Ok(())
}

/// The app's list after a notebook folder moved: the entry keeps its place
/// and opening time, and the notebook to reopen follows it.
pub fn follow_move(state: &mut AppState, from: &str, to: &str) {
    for r in &mut state.recent {
        if r.path == from {
            r.path = to.to_owned();
        }
    }
    if state.last == from {
        state.last = to.to_owned();
    }
    // Keep one entry per folder.
    let mut seen = std::collections::HashSet::new();
    state.recent.retain(|r| seen.insert(r.path.clone()));
    crate::session::follow_trusted(state, from, to);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work() -> tempfile::TempDir {
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        fs::create_dir_all(&parent).unwrap();
        tempfile::tempdir_in(parent).unwrap()
    }
    fn notebook(at: &Path) -> PathBuf {
        fs::create_dir_all(at.join(".note-lab")).unwrap();
        fs::write(at.join("A.md"), "# A\n").unwrap();
        at.to_path_buf()
    }

    #[test]
    fn renaming_checks_the_name_the_target_and_what_is_open() {
        let dir = work();
        let book = notebook(&dir.path().join("Book"));
        fs::create_dir(dir.path().join("Taken")).unwrap();
        for bad in ["", " x", "a/b", ".hidden", "x:y", "dots."] {
            assert!(plan_rename(&book, bad, &[]).is_err(), "{bad:?}");
        }
        assert!(plan_rename(&book, "Taken", &[]).is_err());
        assert!(plan_rename(&book, "Book", &[]).is_err());
        let open = vec![book.clone()];
        let refused = plan_rename(&book, "Journal", &open).unwrap_err();
        assert!(refused.to_string().contains("open"), "{refused}");
        let plan = plan_rename(&book, "Journal", &[]).unwrap();
        assert_eq!(plan.to, dir.path().join("Journal"));
        execute(&plan, &[]).unwrap();
        assert!(dir.path().join("Journal/A.md").is_file());
        assert!(!book.exists());
        // A plain folder is not a notebook to manage.
        assert!(plan_rename(&dir.path().join("Taken"), "Other", &[]).is_err());
        // Nor is a missing one.
        assert!(plan_rename(&book, "Again", &[]).is_err());
    }

    #[test]
    fn moving_refuses_itself_existing_names_and_busy_notebooks() {
        let dir = work();
        let book = notebook(&dir.path().join("Book"));
        let shelf = dir.path().join("Shelf");
        fs::create_dir(&shelf).unwrap();
        fs::create_dir(book.join("Inner")).unwrap();
        assert!(plan_move(&book, &book.join("Inner"), &[]).is_err());
        assert!(plan_move(&book, dir.path(), &[]).is_err());
        assert!(plan_move(&book, &dir.path().join("Missing"), &[]).is_err());
        fs::create_dir(shelf.join("Book")).unwrap();
        assert!(plan_move(&book, &shelf, &[]).is_err());
        fs::remove_dir(shelf.join("Book")).unwrap();
        // While another process holds the notebook's lock, nothing moves.
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(book.join(".note-lab/lock"))
            .unwrap();
        lock.lock_exclusive().unwrap();
        let busy = plan_move(&book, &shelf, &[]).unwrap_err();
        assert!(busy.to_string().contains("using this notebook"), "{busy}");
        FileExt::unlock(&lock).unwrap();
        let plan = plan_move(&book, &shelf, &[]).unwrap();
        assert_eq!(plan.to, shelf.join("Book"));
        execute(&plan, &[]).unwrap();
        assert!(shelf.join("Book/A.md").is_file());
        #[cfg(unix)]
        {
            let link = dir.path().join("Linked");
            std::os::unix::fs::symlink(shelf.join("Book"), &link).unwrap();
            assert!(plan_rename(&link, "Other", &[]).is_err());
        }
    }

    #[test]
    fn the_app_list_follows_a_moved_notebook() {
        let mut state = AppState::default();
        state.remember("/a/Old", 1);
        state.remember("/a/Other", 2);
        state.remember("/a/Old", 3);
        crate::session::trust_notebook(&mut state, "/a/Old");
        follow_move(&mut state, "/a/Old", "/b/New");
        assert_eq!(state.recent[0].path, "/b/New");
        assert_eq!(state.recent[0].opened, 3);
        assert_eq!(state.last, "/b/New");
        assert_eq!(state.recent.len(), 2);
        assert!(crate::session::trusts(&state, "/b/New"));
        assert!(!crate::session::trusts(&state, "/a/Old"));
    }
}
