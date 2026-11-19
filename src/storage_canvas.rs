//! Canvas files (`.canvas`, JSON Canvas) beside the notes: listed, read and
//! saved with the same path safety, lock and revision checks as notes.
use super::*;
use crate::canvas::{Canvas, MAX_BYTES};

const MAX_CANVASES: usize = 500;

fn validate_canvas_path(relative: &str) -> Result<()> {
    validate_relative(relative)?;
    if Path::new(relative)
        .components()
        .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
        || !Path::new(relative)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("canvas"))
    {
        return Err(Error::Invalid(
            "Canvases must use a visible .canvas path inside the notebook".into(),
        ));
    }
    Ok(())
}

impl Vault {
    /// The notebook's canvas files, by path.
    pub fn canvases(&self) -> Result<Vec<String>> {
        let _lock = self.lock()?;
        let mut found = Vec::new();
        let mut stack = vec![self.root.clone()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir)? {
                let entry = entry?;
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
                        .is_some_and(|e| e.eq_ignore_ascii_case("canvas"))
                {
                    if let Some(rel) = path.strip_prefix(&self.root).ok().and_then(|p| p.to_str()) {
                        found.push(rel.to_owned());
                        if found.len() >= MAX_CANVASES {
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

    fn read_canvas_locked(&self, relative: &str) -> Result<Option<(Canvas, String)>> {
        validate_canvas_path(relative)?;
        let path = self.safe_path(relative)?;
        let meta = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
            Ok(m) => m,
        };
        if !meta.is_file() || meta.len() as usize > MAX_BYTES {
            return Err(Error::Invalid(
                "A canvas must be a regular file smaller than 4 MiB".into(),
            ));
        }
        let mut text = String::new();
        File::open(&path)?
            .take(MAX_BYTES as u64 + 1)
            .read_to_string(&mut text)?;
        let canvas = Canvas::parse(&text)?;
        Ok(Some((canvas, revision(&text))))
    }

    /// A canvas and the revision of its bytes.
    pub fn read_canvas(&self, relative: &str) -> Result<(Canvas, String)> {
        let _lock = self.lock()?;
        self.read_canvas_locked(relative)?
            .ok_or_else(|| Error::Missing(relative.into()))
    }

    /// Write a canvas. `expected` is the revision it was read at, or `None`
    /// to create a new file (which must not exist). The parent folder must
    /// exist. Returns the new revision.
    pub fn save_canvas(
        &self,
        relative: &str,
        expected: Option<&str>,
        canvas: &Canvas,
    ) -> Result<String> {
        let text = canvas.to_text()?;
        let _lock = self.lock()?;
        let current = self.read_canvas_locked(relative)?.map(|(_, rev)| rev);
        if current.as_deref() != expected {
            return Err(Error::Conflict {
                expected: expected.unwrap_or("a new canvas").into(),
                actual: current.unwrap_or_else(|| "no file".into()),
            });
        }
        let path = self.safe_path(relative)?;
        if !path.parent().is_some_and(Path::is_dir) {
            return Err(Error::Invalid(
                "Choose an existing folder for the canvas".into(),
            ));
        }
        self.check_root()?;
        atomic_write(&path, text.as_bytes(), expected.is_none())?;
        Ok(revision(&text))
    }
}
