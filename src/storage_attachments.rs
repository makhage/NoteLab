//! Attachments: files beside the notes that are not notes (pictures, PDFs,
//! recordings). A file is copied in under a free name and never replaces
//! anything; listing follows the same rules as notes (visible names only,
//! symbolic links never followed).
use super::*;

/// The folder dropped files are copied into, made on first use.
pub const ATTACHMENT_FOLDER: &str = "attachments";
/// The largest file Note Lab copies into a notebook.
pub const MAX_ATTACHMENT_BYTES: u64 = 50 * 1024 * 1024;
/// Numbered names tried (`photo 2.png` … `photo 999.png`) before giving up.
const MAX_NUMBERED: u32 = 999;
/// Longest kept file name, in characters, extension included.
const MAX_NAME_CHARS: usize = 120;
/// Directory entries one listing visits at most, so a huge tree cannot stall it.
const MAX_VISITED: usize = 200_000;

/// A file in the notebook that is not a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotebookFile {
    /// Relative path with `/` separators.
    pub path: String,
    pub bytes: u64,
}

/// Where an attached file ended up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attached {
    /// Relative path with `/` separators.
    pub path: String,
    /// False when the file was already in this notebook and is linked in place.
    pub copied: bool,
}

/// A file name that is safe to keep and to write in a link: characters that
/// links or file systems treat specially become `-`, leading dots go (a
/// hidden file would never be listed), and long names are shortened with
/// their extension kept. Markdown files are refused: they would become notes.
pub fn attachment_name(file_name: &str) -> Result<String> {
    let cleaned: String = file_name
        .chars()
        .map(|c| match c {
            '[' | ']' | '|' | '#' | '^' | '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').trim();
    if Path::new(cleaned)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
    {
        return Err(Error::Invalid(format!(
            "{file_name} is a Markdown file. Add notes with New note, not as attachments."
        )));
    }
    let (stem, extension) = split_extension(cleaned);
    let stem = if stem.trim().is_empty() {
        "attachment"
    } else {
        stem.trim()
    };
    let room = MAX_NAME_CHARS
        .saturating_sub(extension.chars().count())
        .max(1);
    let stem: String = stem.chars().take(room).collect();
    Ok(format!("{}{extension}", stem.trim_end()))
}

/// The name split before its last dot (`photo`, `.png`); no dot, no extension.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// The attachments folder as a checked notebook path (not the notebook
/// folder itself unless `allow_root`, nothing hidden, no `..`).
fn attachment_folder(folder: &str, allow_root: bool) -> Result<String> {
    let folder = crate::settings::clean_folder(folder)?;
    if folder.is_empty() && allow_root {
        // Files slice: "same folder as the note" for a note at the top.
        return Ok(folder);
    }
    if folder.is_empty() {
        return Err(Error::Invalid(
            "Choose a folder for attachments inside the notebook".into(),
        ));
    }
    validate_relative(&folder)?;
    Ok(folder)
}

/// `photo.png` for the first try, then `photo 2.png`, `photo 3.png`, …
pub fn numbered_name(name: &str, n: u32) -> String {
    if n <= 1 {
        return name.to_owned();
    }
    let (stem, extension) = split_extension(name);
    format!("{stem} {n}{extension}")
}

impl Vault {
    /// Copy `source` into the notebook's attachments folder (made if
    /// missing) under a free name, and return where it went. Nothing is ever
    /// replaced. Refused: Markdown files, folders, symbolic links, files over
    /// 50 MiB. A file already inside this notebook is linked where it is.
    pub fn add_attachment(&self, source: &Path) -> Result<Attached> {
        self.add_attachment_in(source, ATTACHMENT_FOLDER)
    }

    /// `add_attachment` into `folder` (a notebook folder such as
    /// `attachments` or `Files/Pictures`, made with its parents if missing).
    pub fn add_attachment_in(&self, source: &Path, folder: &str) -> Result<Attached> {
        self.attach_copy(source, folder, false)
    }

    /// Files slice: `add_attachment_in`, where `""` is the notebook folder
    /// (attachments kept beside a note at the top).
    pub fn add_attachment_at(&self, source: &Path, folder: &str) -> Result<Attached> {
        self.attach_copy(source, folder, true)
    }

    fn attach_copy(&self, source: &Path, folder: &str, allow_root: bool) -> Result<Attached> {
        let file_name = source
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::Invalid("Attached file names must be UTF-8".into()))?;
        let name = attachment_name(file_name)?;
        let meta = fs::symlink_metadata(source)?;
        if meta.file_type().is_symlink() {
            return Err(Error::Invalid(format!(
                "Symbolic links are not attached: {file_name}"
            )));
        }
        if !meta.is_file() {
            return Err(Error::Invalid(format!(
                "Only files can be attached, not folders: {file_name}"
            )));
        }
        if meta.len() > MAX_ATTACHMENT_BYTES {
            return Err(Error::Invalid(format!(
                "{file_name} is larger than 50 MiB, the limit for attachments"
            )));
        }
        let _lock = self.lock()?;
        if let Some(path) = self.inside(source)? {
            return Ok(Attached {
                path,
                copied: false,
            });
        }
        let relative_folder = attachment_folder(folder, allow_root)?;
        self.ensure_folders(&relative_folder)?;
        let folder = self.folder_path(&relative_folder)?;
        let mut input = File::open(source)?;
        let opened = input.metadata()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if (opened.dev(), opened.ino()) != (meta.dev(), meta.ino()) {
                return Err(Error::Invalid(format!(
                    "{file_name} changed while it was being attached. Try again."
                )));
            }
        }
        if !opened.is_file() {
            return Err(Error::Invalid(format!(
                "Only files can be attached: {file_name}"
            )));
        }
        // Stage the whole copy beside its destination, then claim a free
        // name atomically: a name taken meanwhile is skipped, never replaced.
        let mut staged = NamedTempFile::new_in(&folder)?;
        let copied = std::io::copy(
            &mut (&mut input).take(MAX_ATTACHMENT_BYTES + 1),
            staged.as_file_mut(),
        )?;
        if copied > MAX_ATTACHMENT_BYTES {
            return Err(Error::Invalid(format!(
                "{file_name} is larger than 50 MiB, the limit for attachments"
            )));
        }
        staged.as_file().sync_all()?;
        self.claim_free_name(staged, &relative_folder, &name)
    }

    /// Save `bytes` (a pasted picture, say) as a new file named like
    /// `file_name` in `folder`, under a free name, with the same names,
    /// limits and never-replace rule as `add_attachment`.
    pub fn add_attachment_bytes(
        &self,
        file_name: &str,
        bytes: &[u8],
        folder: &str,
    ) -> Result<Attached> {
        self.attach_bytes(file_name, bytes, folder, false)
    }

    /// Files slice: `add_attachment_bytes`, where `""` is the notebook folder.
    pub fn add_attachment_bytes_at(
        &self,
        file_name: &str,
        bytes: &[u8],
        folder: &str,
    ) -> Result<Attached> {
        self.attach_bytes(file_name, bytes, folder, true)
    }

    fn attach_bytes(
        &self,
        file_name: &str,
        bytes: &[u8],
        folder: &str,
        allow_root: bool,
    ) -> Result<Attached> {
        let name = attachment_name(file_name)?;
        if bytes.len() as u64 > MAX_ATTACHMENT_BYTES {
            return Err(Error::Invalid(format!(
                "{file_name} is larger than 50 MiB, the limit for attachments"
            )));
        }
        let relative_folder = attachment_folder(folder, allow_root)?;
        let _lock = self.lock()?;
        self.ensure_folders(&relative_folder)?;
        let folder = self.folder_path(&relative_folder)?;
        let mut staged = NamedTempFile::new_in(&folder)?;
        staged.as_file_mut().write_all(bytes)?;
        staged.as_file().sync_all()?;
        self.claim_free_name(staged, &relative_folder, &name)
    }

    /// Make `folder` and any missing parents, one checked level at a time.
    fn ensure_folders(&self, folder: &str) -> Result<()> {
        let mut prefix = String::new();
        for part in folder.split('/').filter(|p| !p.is_empty()) {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            self.ensure_directory(&prefix)?;
        }
        Ok(())
    }

    /// A checked folder path; `""` is the notebook folder (files slice).
    fn folder_path(&self, folder: &str) -> Result<PathBuf> {
        if folder.is_empty() {
            self.check_root()?;
            Ok(self.root.clone())
        } else {
            self.safe_path(folder)
        }
    }

    /// Move a staged file to the first free name (`photo.png`, `photo 2.png`,
    /// …) in `folder`: a name taken meanwhile is skipped, never replaced.
    fn claim_free_name(
        &self,
        mut staged: NamedTempFile,
        folder: &str,
        name: &str,
    ) -> Result<Attached> {
        // Names in use, compared without case: links match names that way.
        let mut taken = BTreeSet::new();
        for entry in fs::read_dir(self.folder_path(folder)?)? {
            if let Some(n) = entry?.file_name().to_str() {
                taken.insert(n.to_lowercase());
            }
        }
        for n in 1..=MAX_NUMBERED {
            let candidate = numbered_name(name, n);
            if taken.contains(&candidate.to_lowercase()) {
                continue;
            }
            let relative = if folder.is_empty() {
                candidate
            } else {
                format!("{folder}/{candidate}")
            };
            let path = self.safe_path(&relative)?;
            self.check_root()?;
            match staged.persist_noclobber(&path) {
                Ok(_) => {
                    sync_parent(&path)?;
                    return Ok(Attached {
                        path: relative,
                        copied: true,
                    });
                }
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => staged = e.file,
                Err(e) => return Err(Error::Io(e.error)),
            }
        }
        Err(Error::Invalid(format!(
            "The attachments folder already has {MAX_NUMBERED} files named like {name}"
        )))
    }

    /// The path of `source` inside this notebook, when it is a visible,
    /// regular, non-note file reached without symbolic links.
    fn inside(&self, source: &Path) -> Result<Option<String>> {
        let Ok(real) = source.canonicalize() else {
            return Ok(None);
        };
        let Some(relative) = real
            .strip_prefix(&self.root)
            .ok()
            .and_then(|r| r.to_str())
            .map(str::to_owned)
        else {
            return Ok(None);
        };
        if validate_relative(&relative).is_err()
            || Path::new(&relative)
                .components()
                .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
        {
            return Ok(None);
        }
        // Every component is checked: a link along the way is not followed.
        match self.safe_path(&relative) {
            Ok(path) if path.is_file() => Ok(Some(relative.replace('\\', "/"))),
            _ => Ok(None),
        }
    }

    /// Visible files that are not notes, by path: at most `limit`, and
    /// whether more were left out. Read-only, so it does not take the vault
    /// lock and never makes a save wait.
    pub fn notebook_files(&self, limit: usize) -> Result<(Vec<NotebookFile>, bool)> {
        self.check_root()?;
        let mut found = Vec::new();
        let mut stack = vec![self.root.clone()];
        let mut visited = 0usize;
        let mut truncated = false;
        'walk: while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir)? {
                let entry = entry?;
                visited += 1;
                if visited > MAX_VISITED {
                    truncated = true;
                    break 'walk;
                }
                let kind = entry.file_type()?;
                let name = entry.file_name();
                if name.to_string_lossy().starts_with('.') || kind.is_symlink() {
                    continue;
                }
                let path = entry.path();
                if kind.is_dir() {
                    stack.push(path);
                } else if kind.is_file()
                    && !path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
                {
                    let Some(rel) = path.strip_prefix(&self.root).ok().and_then(|p| p.to_str())
                    else {
                        continue;
                    };
                    if found.len() >= limit {
                        truncated = true;
                        break 'walk;
                    }
                    found.push(NotebookFile {
                        path: rel.replace('\\', "/"),
                        bytes: entry.metadata().map(|m| m.len()).unwrap_or(0),
                    });
                }
            }
        }
        found.sort_by(|a, b| a.path.cmp(&b.path));
        Ok((found, truncated))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notebook() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Welcome.md"), "# Welcome\n").unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        (dir, vault)
    }

    #[test]
    fn names_are_cleaned_numbered_and_markdown_is_refused() {
        assert_eq!(attachment_name("photo.png").unwrap(), "photo.png");
        assert_eq!(
            attachment_name("a[b]|c#d^e:f?.png").unwrap(),
            "a-b--c-d-e-f-.png"
        );
        assert_eq!(attachment_name("..hidden.pdf").unwrap(), "hidden.pdf");
        assert_eq!(attachment_name(".png").unwrap(), "png");
        assert_eq!(attachment_name("   ").unwrap(), "attachment");
        assert!(attachment_name("Plan.md").is_err());
        assert!(attachment_name("Plan.MD").is_err());
        let long = format!("{}.jpeg", "x".repeat(400));
        let short = attachment_name(&long).unwrap();
        assert_eq!(short.chars().count(), MAX_NAME_CHARS);
        assert!(short.ends_with(".jpeg"));
        assert_eq!(numbered_name("photo.png", 1), "photo.png");
        assert_eq!(numbered_name("photo.png", 2), "photo 2.png");
        assert_eq!(numbered_name("archive.tar.gz", 3), "archive.tar 3.gz");
        assert_eq!(numbered_name("README", 2), "README 2");
    }

    #[test]
    fn attaching_copies_under_a_free_name_and_never_overwrites() {
        let (dir, vault) = notebook();
        let outside = tempfile::tempdir().unwrap();
        let source = outside.path().join("photo.png");
        fs::write(&source, b"first").unwrap();
        // The folder does not exist yet: it is made.
        let first = vault.add_attachment(&source).unwrap();
        assert_eq!(first.path, "attachments/photo.png");
        assert!(first.copied);
        fs::write(&source, b"second").unwrap();
        let second = vault.add_attachment(&source).unwrap();
        assert_eq!(second.path, "attachments/photo 2.png");
        // Names differing only in case are taken too.
        let upper = outside.path().join("PHOTO.png");
        fs::write(&upper, b"third").unwrap();
        assert_eq!(
            vault.add_attachment(&upper).unwrap().path,
            "attachments/PHOTO 3.png"
        );
        let root = dir.path();
        assert_eq!(
            fs::read(root.join("attachments/photo.png")).unwrap(),
            b"first"
        );
        assert_eq!(
            fs::read(root.join("attachments/photo 2.png")).unwrap(),
            b"second"
        );
        // No staging file is left behind.
        let names: Vec<_> = fs::read_dir(root.join("attachments"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names.len(), 3, "{names:?}");
        // A file already in the notebook is linked where it is.
        let inside = vault
            .add_attachment(&root.join("attachments/photo 2.png"))
            .unwrap();
        assert_eq!(inside.path, "attachments/photo 2.png");
        assert!(!inside.copied);
    }

    #[test]
    fn attaching_refuses_notes_folders_links_and_large_files() {
        let (dir, vault) = notebook();
        let outside = tempfile::tempdir().unwrap();
        let note = outside.path().join("Idea.md");
        fs::write(&note, "# Idea\n").unwrap();
        assert!(vault.add_attachment(&note).is_err());
        assert!(vault.add_attachment(outside.path()).is_err());
        let big = outside.path().join("big.bin");
        let file = File::create(&big).unwrap();
        file.set_len(MAX_ATTACHMENT_BYTES + 1).unwrap();
        let error = vault.add_attachment(&big).unwrap_err().to_string();
        assert!(error.contains("50 MiB"), "{error}");
        #[cfg(unix)]
        {
            let target = outside.path().join("real.png");
            fs::write(&target, b"x").unwrap();
            let link = outside.path().join("link.png");
            std::os::unix::fs::symlink(&target, &link).unwrap();
            assert!(vault.add_attachment(&link).is_err());
            // A symbolic link standing where the folder would be is refused.
            std::os::unix::fs::symlink(outside.path(), dir.path().join("attachments")).unwrap();
            assert!(vault.add_attachment(&target).is_err());
            assert!(!outside.path().join("real 2.png").exists());
        }
        // Exactly at the limit is fine.
        let edge = outside.path().join("edge.bin");
        File::create(&edge)
            .unwrap()
            .set_len(MAX_ATTACHMENT_BYTES)
            .unwrap();
        #[cfg(unix)]
        fs::remove_file(dir.path().join("attachments")).unwrap();
        assert_eq!(
            vault.add_attachment(&edge).unwrap().path,
            "attachments/edge.bin"
        );
    }

    #[test]
    fn bytes_and_other_folders_follow_the_same_names_and_limits() {
        let (dir, vault) = notebook();
        let root = dir.path();
        let first = vault
            .add_attachment_bytes("Pasted picture.png", b"one", "Files/Pictures")
            .unwrap();
        assert_eq!(first.path, "Files/Pictures/Pasted picture.png");
        assert!(first.copied);
        let second = vault
            .add_attachment_bytes("pasted PICTURE.png", b"two", "Files/Pictures/")
            .unwrap();
        assert_eq!(second.path, "Files/Pictures/pasted PICTURE 2.png");
        assert_eq!(fs::read(root.join(&first.path)).unwrap(), b"one");
        assert_eq!(fs::read(root.join(&second.path)).unwrap(), b"two");
        // Nothing staged is left behind.
        assert_eq!(
            fs::read_dir(root.join("Files/Pictures")).unwrap().count(),
            2
        );
        // The same refusals as a copied file.
        assert!(vault
            .add_attachment_bytes("Note.md", b"# x", "attachments")
            .is_err());
        let big = vec![0u8; MAX_ATTACHMENT_BYTES as usize + 1];
        assert!(vault
            .add_attachment_bytes("big.png", &big, "attachments")
            .is_err());
        for folder in ["", "../outside", ".hidden", "a/../b"] {
            assert!(
                vault.add_attachment_bytes("x.png", b"x", folder).is_err(),
                "{folder:?}"
            );
        }
        // Files slice: the notebook folder itself, only when asked for.
        let top = vault.add_attachment_bytes_at("Top.png", b"t", "").unwrap();
        assert_eq!(top.path, "Top.png");
        assert_eq!(fs::read(root.join("Top.png")).unwrap(), b"t");
        // A copied file goes to the chosen folder too.
        let outside = tempfile::tempdir().unwrap();
        let source = outside.path().join("scan.pdf");
        fs::write(&source, b"%PDF").unwrap();
        assert_eq!(
            vault.add_attachment_in(&source, "Files").unwrap().path,
            "Files/scan.pdf"
        );
        #[cfg(unix)]
        {
            // A symbolic link standing for a folder on the way is refused.
            std::os::unix::fs::symlink(outside.path(), root.join("Linked")).unwrap();
            assert!(vault
                .add_attachment_bytes("x.png", b"x", "Linked/Pictures")
                .is_err());
            assert!(!outside.path().join("Pictures").exists());
        }
    }

    #[test]
    fn listing_skips_notes_hidden_files_and_links_and_is_bounded() {
        let (dir, vault) = notebook();
        let root = dir.path();
        fs::create_dir_all(root.join("img/deep")).unwrap();
        fs::write(root.join("img/a.png"), b"aa").unwrap();
        fs::write(root.join("img/deep/b.jpg"), b"b").unwrap();
        fs::write(root.join("report.pdf"), b"pdf").unwrap();
        fs::write(root.join(".secret.png"), b"x").unwrap();
        fs::write(root.join("img/Note.md"), b"# Note").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("report.pdf"), root.join("alias.pdf")).unwrap();
        let (files, truncated) = vault.notebook_files(100).unwrap();
        let paths: Vec<_> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["img/a.png", "img/deep/b.jpg", "report.pdf"]);
        assert_eq!(files[0].bytes, 2);
        assert!(!truncated);
        let (files, truncated) = vault.notebook_files(2).unwrap();
        assert_eq!(files.len(), 2);
        assert!(truncated);
    }
}
