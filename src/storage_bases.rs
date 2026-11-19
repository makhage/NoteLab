//! Base files (`.base`, saved views of the notes) beside the notes: listed,
//! read and saved with the same path safety, lock and revision checks as
//! canvases. A save is refused unless the text reads back as a base, so the
//! app never leaves a file it could not open again.
use super::*;
use crate::bases::yaml::MAX_BYTES;

const MAX_BASES: usize = 500;

fn validate_base_path(relative: &str) -> Result<()> {
    validate_relative(relative)?;
    if Path::new(relative)
        .components()
        .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
        || !Path::new(relative)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("base"))
    {
        return Err(Error::Invalid(
            "Bases must use a visible .base path inside the notebook".into(),
        ));
    }
    Ok(())
}

impl Vault {
    /// The notebook's base files, by path.
    pub fn bases(&self) -> Result<Vec<String>> {
        let _lock = self.lock()?;
        let mut found = Vec::new();
        let mut stack = vec![self.root.clone()];
        let mut visited = 0usize;
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir)? {
                let entry = entry?;
                visited += 1;
                if visited > 200_000 {
                    break;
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
                    && path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("base"))
                {
                    if let Some(rel) = path.strip_prefix(&self.root).ok().and_then(|p| p.to_str()) {
                        found.push(rel.replace('\\', "/"));
                        if found.len() >= MAX_BASES {
                            found.sort();
                            return Ok(found);
                        }
                    }
                }
            }
        }
        found.sort();
        Ok(found)
    }

    fn read_base_locked(&self, relative: &str) -> Result<Option<(String, String)>> {
        validate_base_path(relative)?;
        let path = self.safe_path(relative)?;
        let meta = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
            Ok(m) => m,
        };
        if !meta.is_file() || meta.len() as usize > MAX_BYTES {
            return Err(Error::Invalid(
                "A base must be a regular file smaller than 512 KiB".into(),
            ));
        }
        let mut bytes = Vec::new();
        File::open(&path)?
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        let text = String::from_utf8(bytes)
            .map_err(|_| Error::Invalid("A base file must be UTF-8 text".into()))?;
        let rev = revision(&text);
        Ok(Some((text, rev)))
    }

    /// A base file's text and the revision of its bytes.
    pub fn read_base(&self, relative: &str) -> Result<(String, String)> {
        let _lock = self.lock()?;
        self.read_base_locked(relative)?
            .ok_or_else(|| Error::Missing(relative.into()))
    }

    /// Write a base. `expected` is the revision it was read at, or `None`
    /// to create a new file (which must not exist). The parent folder must
    /// exist. Returns the new revision.
    pub fn save_base(&self, relative: &str, expected: Option<&str>, text: &str) -> Result<String> {
        if text.len() > MAX_BYTES {
            return Err(Error::Invalid(
                "This base would be larger than 512 KiB".into(),
            ));
        }
        crate::bases::read(text)
            .map_err(|e| Error::Invalid(format!("This base would not read back: {e}")))?;
        let _lock = self.lock()?;
        let current = self.read_base_locked(relative)?.map(|(_, rev)| rev);
        if current.as_deref() != expected {
            return Err(Error::Conflict {
                expected: expected.unwrap_or("a new base").into(),
                actual: current.unwrap_or_else(|| "no file".into()),
            });
        }
        let path = self.safe_path(relative)?;
        if !path.parent().is_some_and(Path::is_dir) {
            return Err(Error::Invalid(
                "Choose an existing folder for the base".into(),
            ));
        }
        self.check_root()?;
        atomic_write(&path, text.as_bytes(), expected.is_none())?;
        Ok(revision(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bases_are_listed_read_and_saved_with_revision_checks() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Welcome.md"), "# Welcome\n").unwrap();
        let v = Vault::open(dir.path()).unwrap();
        let text = "views:\n  - type: table\n    name: All\n";
        let rev = v.save_base("Reading.base", None, text).unwrap();
        assert_eq!(v.bases().unwrap(), ["Reading.base"]);
        assert_eq!(
            v.read_base("Reading.base").unwrap(),
            (text.to_owned(), rev.clone())
        );
        // Creating over an existing file, or saving at an old revision, is refused.
        assert!(matches!(
            v.save_base("Reading.base", None, text),
            Err(Error::Conflict { .. })
        ));
        let next = "views:\n  - type: cards\n    name: All\n";
        let rev2 = v.save_base("Reading.base", Some(&rev), next).unwrap();
        assert!(matches!(
            v.save_base("Reading.base", Some(&rev), text),
            Err(Error::Conflict { .. })
        ));
        assert_eq!(v.read_base("Reading.base").unwrap().1, rev2);
        // Paths and contents that are not bases are refused.
        for bad in [
            ".hidden.base",
            "notes.md",
            "../out.base",
            "Folder/.x/a.base",
        ] {
            assert!(v.save_base(bad, None, text).is_err(), "{bad}");
        }
        assert!(v.save_base("Missing/a.base", None, text).is_err());
        assert!(v.save_base("Odd.base", None, "a: &x 1\n").is_err());
        assert!(matches!(v.read_base("Nope.base"), Err(Error::Missing(_))));
        assert_eq!(
            fs::read_to_string(dir.path().join("Reading.base")).unwrap(),
            next
        );
    }
}
