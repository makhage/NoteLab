//! Portable launch and original example notebooks. No runtime source-tree reads.
use crate::{Error, Result, Snapshot, Vault};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

pub const EXAMPLES: &[(&str, &str)] = &[
    ("Welcome.md", include_str!("../sample-vault/Welcome.md")),
    (
        "Weekly review.md",
        include_str!("../sample-vault/Weekly review.md"),
    ),
    (
        "Idea garden.md",
        include_str!("../sample-vault/Idea garden.md"),
    ),
    (
        "Reading notes.md",
        include_str!("../sample-vault/Reading notes.md"),
    ),
    (
        "Reference maps.md",
        include_str!("../sample-vault/Reference maps.md"),
    ),
    (
        "Quiet systems.md",
        include_str!("../sample-vault/Quiet systems.md"),
    ),
];

#[derive(Debug, PartialEq)]
pub enum Launch {
    Welcome,
    Notebook(PathBuf),
    /// Shell slice: a Markdown file to open in a standalone tab.
    File(PathBuf),
    Help,
    Version,
}
pub fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Launch> {
    let mut args = args.into_iter();
    let Some(arg) = args.next() else {
        return Ok(Launch::Welcome);
    };
    let launch = if arg == "--help" || arg == "-h" {
        Launch::Help
    } else if arg == "--version" || arg == "-V" {
        Launch::Version
    } else if arg == "--" || arg == "--notebook" {
        Launch::Notebook(
            args.next()
                .ok_or_else(|| Error::Invalid("Provide a notebook folder after the option".into()))?
                .into(),
        )
    } else if arg.to_string_lossy().starts_with('-') {
        return Err(Error::Invalid(
            "Unknown option. Use --help for launch options.".into(),
        ));
    } else {
        let path = PathBuf::from(arg);
        // Shell slice: an existing Markdown file opens in its own tab.
        if crate::outside::is_markdown(&path) && path.is_file() {
            Launch::File(std::path::absolute(&path).unwrap_or(path))
        } else {
            Launch::Notebook(path)
        }
    };
    if args.next().is_some() {
        return Err(Error::Invalid("Open one notebook folder at a time".into()));
    }
    Ok(launch)
}

#[derive(Clone, Debug)]
pub struct NotebookParent {
    path: PathBuf,
    #[cfg(unix)]
    identity: (u64, u64),
}
#[derive(Clone, Debug)]
pub struct NotebookSpec {
    pub parent: NotebookParent,
    pub name: String,
    pub examples: bool,
}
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
impl NotebookParent {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().canonicalize()?;
        let metadata = fs::metadata(&path)?;
        if !metadata.is_dir() {
            return Err(Error::Invalid(
                "Choose an existing folder for your notebook".into(),
            ));
        }
        #[cfg(unix)]
        let identity = {
            use std::os::unix::fs::MetadataExt;
            (metadata.dev(), metadata.ino())
        };
        Ok(Self {
            path,
            #[cfg(unix)]
            identity,
        })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    fn check(&self) -> Result<()> {
        let m = fs::symlink_metadata(&self.path)?;
        if !m.is_dir() || m.file_type().is_symlink() {
            return Err(Error::Invalid(
                "The selected folder is no longer available. Choose it again.".into(),
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if (m.dev(), m.ino()) != self.identity {
                return Err(Error::Invalid(
                    "The selected folder was replaced or remounted. Choose it again.".into(),
                ));
            }
        }
        Ok(())
    }
}
impl NotebookSpec {
    pub fn path(&self) -> PathBuf {
        self.parent.path.join(&self.name)
    }
    pub fn create(&self) -> Result<(Vault, Snapshot)> {
        validate_name(&self.name)?;
        self.parent.check()?;
        let path = self.path();
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(Error::Invalid(format!(
                    "A folder named {} already exists. Choose another name or open that folder.",
                    self.name
                )))
            }
            Err(e) => return Err(e.into()),
        }
        // On a later failure preserve the new folder and report its location;
        // deleting a partially initialized notebook could discard another writer.
        (|| {
            self.parent.check()?;
            let vault = Vault::open(&path)?;
            if self.examples {
                for &(name, text) in EXAMPLES { vault.create(name, text)?; }
            }
            let snapshot = vault.snapshot()?;
            #[cfg(unix)] fs::File::open(self.parent.path())?.sync_all()?;
            Ok((vault, snapshot))
        })().map_err(|e: Error| Error::Invalid(format!("Notebook setup did not finish at {}: {e}. The folder was kept; open it to inspect its files.", path.display())))
    }
}
