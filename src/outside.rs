//! Shell slice: Markdown files opened from outside a notebook (Finder's
//! Open With, a dragged file, File ▸ Open file…). Such a file has no vault,
//! history or ledger, so it gets its own guarded write: bounded, a regular
//! file only (never a symbolic link), compared with the revision that was
//! read, staged beside the file, synced and renamed over it atomically, and
//! checked again just before the rename. Nothing is created next to it but
//! the staging file, which the rename consumes.
use crate::{revision, storage::MAX_NOTE_BYTES, Error, Result};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

/// File name endings opened as Markdown.
pub const EXTENSIONS: [&str; 4] = ["md", "markdown", "mdown", "mkd"];

/// A file read from outside any notebook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutsideFile {
    pub path: PathBuf,
    pub text: String,
    pub revision: String,
}

/// Whether the name ends like a Markdown file.
pub fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn check(path: &Path) -> Result<fs::Metadata> {
    if !path.is_absolute() {
        return Err(Error::Invalid("Open files by their full path".into()));
    }
    if !is_markdown(path) {
        return Err(Error::Invalid(
            "Only Markdown files (.md) open as notes".into(),
        ));
    }
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(Error::Invalid(
            "Symbolic links are not followed; open the file itself".into(),
        ));
    }
    if !meta.is_file() {
        return Err(Error::Invalid("That is not a regular file".into()));
    }
    if meta.len() > MAX_NOTE_BYTES as u64 {
        return Err(Error::Invalid("The file is over 2 MiB".into()));
    }
    Ok(meta)
}

fn read_text(path: &Path) -> Result<String> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_NOTE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_NOTE_BYTES {
        return Err(Error::Invalid("The file is over 2 MiB".into()));
    }
    String::from_utf8(bytes).map_err(|_| Error::Invalid("The file is not UTF-8 text".into()))
}

/// Read a Markdown file outside the notebook.
pub fn read(path: &Path) -> Result<OutsideFile> {
    check(path)?;
    let text = read_text(path)?;
    Ok(OutsideFile {
        path: path.to_path_buf(),
        revision: revision(&text),
        text,
    })
}

/// Replace the file's text if it is still at `expected`; returns the new
/// revision. A file changed since it was read is never overwritten.
pub fn save(path: &Path, expected: &str, text: &str) -> Result<String> {
    if text.len() > MAX_NOTE_BYTES {
        return Err(Error::Invalid("Note exceeds 2 MiB".into()));
    }
    let meta = check(path)?;
    if meta.permissions().readonly() {
        return Err(Error::Invalid(
            "The file is read-only; it has not been replaced".into(),
        ));
    }
    let current = revision(&read_text(path)?);
    if current != expected {
        return Err(Error::Conflict {
            expected: expected.into(),
            actual: current,
        });
    }
    if text.as_bytes() == read_text(path)?.as_bytes() {
        return Ok(current);
    }
    let parent = path
        .parent()
        .ok_or_else(|| Error::Invalid("Missing parent folder".into()))?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(text.as_bytes())?;
    staged.as_file_mut().set_permissions(meta.permissions())?;
    staged.as_file().sync_all()?;
    // A change made while staging is caught here, before the rename.
    check(path)?;
    let actual = revision(&read_text(path)?);
    if actual != expected {
        return Err(Error::Conflict {
            expected: expected.into(),
            actual,
        });
    }
    staged.persist(path).map_err(|e| Error::Io(e.error))?;
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    Ok(revision(text))
}

/// The notebook folder holding `path`, if one of its folders is a notebook
/// (has `.note-lab`). At most 64 levels are checked.
pub fn notebook_of(path: &Path) -> Option<PathBuf> {
    path.ancestors().skip(1).take(64).find_map(|dir| {
        fs::symlink_metadata(dir.join(".note-lab"))
            .ok()
            .filter(|m| m.is_dir())
            .map(|_| dir.to_path_buf())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work() -> tempfile::TempDir {
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        fs::create_dir_all(&parent).unwrap();
        tempfile::tempdir_in(parent).unwrap()
    }

    #[test]
    fn an_outside_file_saves_atomically_and_never_over_a_newer_version() {
        let dir = work();
        let path = dir.path().join("Loose.md");
        fs::write(&path, "# Loose\n\nFirst.\n").unwrap();
        let file = read(&path).unwrap();
        assert_eq!(file.text, "# Loose\n\nFirst.\n");
        let next = save(&path, &file.revision, "# Loose\n\nSecond.\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "# Loose\n\nSecond.\n");
        assert_eq!(next, revision("# Loose\n\nSecond.\n"));
        // The old revision is stale now: nothing is replaced.
        assert!(matches!(
            save(&path, &file.revision, "Lost?"),
            Err(Error::Conflict { .. })
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "# Loose\n\nSecond.\n");
        // Only the file itself remains: no staging files.
        let names: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(names.len(), 1);
    }

    #[test]
    fn links_folders_other_kinds_and_large_files_are_refused() {
        let dir = work();
        let text = dir.path().join("notes.txt");
        fs::write(&text, "x").unwrap();
        assert!(read(&text).is_err());
        assert!(read(Path::new("relative.md")).is_err());
        let folder = dir.path().join("Folder.md");
        fs::create_dir(&folder).unwrap();
        assert!(read(&folder).is_err());
        let big = dir.path().join("Big.md");
        fs::write(&big, vec![b'a'; MAX_NOTE_BYTES + 1]).unwrap();
        assert!(read(&big).is_err());
        let binary = dir.path().join("Bin.md");
        fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
        assert!(read(&binary).is_err());
        #[cfg(unix)]
        {
            let real = dir.path().join("Real.md");
            fs::write(&real, "x").unwrap();
            let link = dir.path().join("Link.md");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            assert!(read(&link).is_err());
            let rev = revision("x");
            assert!(save(&link, &rev, "y").is_err());
            assert_eq!(fs::read_to_string(&real).unwrap(), "x");
        }
        assert!(is_markdown(Path::new("a/B.MARKDOWN")));
        assert!(!is_markdown(Path::new("a/b.html")));
    }

    #[test]
    fn the_notebook_holding_a_file_is_found() {
        let dir = work();
        fs::create_dir_all(dir.path().join("Book/.note-lab")).unwrap();
        fs::create_dir_all(dir.path().join("Book/Deep/er")).unwrap();
        assert_eq!(
            notebook_of(&dir.path().join("Book/Deep/er/N.md")),
            Some(dir.path().join("Book"))
        );
        // A file beside the notebook is not in it.
        assert_ne!(
            notebook_of(&dir.path().join("Loose.md")),
            Some(dir.path().join("Book"))
        );
    }
}
