//! Original shared storage, graph and retrieval core for Note Lab.
// Bases (`.base` saved views: YAML subset, filters, formulas) — depth slice.
pub mod bases;
// Links slice: `^block` names and how new links are written.
pub mod agent_text;
pub mod block_refs;
pub mod bookmarks;
pub mod canvas;
// Shell slice: the command line, notebook management, outside files,
// the notelab:// scheme, settings extras and theme files.
pub mod cli;
pub mod date_format;
pub mod dates;
#[cfg(feature = "desktop")]
pub mod desktop;
pub mod editing;
// Files slice: sort orders, excluded files, attachment places, file links.
pub mod files;
pub mod graph;
pub mod graph_algorithms;
pub mod graph_preferences;
pub mod link_format;
pub mod link_rewrite;
pub mod linking;
pub mod mentions;
pub mod notebooks;
pub mod outline;
pub mod outside;
// MCP speed slice: per-item work on a few threads.
mod parallel;
// Panes slice: navigation panes' pure logic, outline sections, properties.
pub mod outline_sections;
pub mod panes;
pub mod pins;
pub mod property_ops;
pub mod query;
pub mod research;
pub mod retrieval;
// MCP compact slice: compact build_context replies and the retrieval log.
pub mod retrieval_log;
// Session slice: session restore, tabs and panes.
pub mod session;
pub mod settings;
pub mod settings_shell;
// Media slice: how animated pictures play.
pub mod settings_media;
// Toolbar slice: the editing toolbar's settings section.
pub mod settings_toolbar;
// Workflow slice: settings sections, pure workflow logic, canvas operations.
pub mod canvas_ops;
pub mod settings_workflow;
#[cfg(feature = "desktop")]
pub mod startup;
pub mod storage;
pub mod tags;
// Vim slice: the pure Vim key-binding engine.
pub mod theme_file;
pub mod uri;
pub mod vim;
pub mod workbench;
pub mod workflow;
pub mod workspaces;

pub use graph::{Block, Connection, Note, Snapshot};
pub use retrieval::{ContextBundle, Policy, RetrievalBudget};
pub use storage::Vault;

use sha2::{Digest, Sha256};
use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Invalid(String),
    Conflict { expected: String, actual: String },
    Missing(String),
    Busy,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Invalid(e) => write!(f, "{e}"),
            Self::Conflict { expected, actual } => write!(f, "Note changed on disk (expected {expected}, found {actual}). Your edit has not replaced it."),
            Self::Missing(e) => write!(f, "Not found: {e}"),
            Self::Busy => write!(f, "Another Note Lab operation is using this vault. Retry shortly."),
        }
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}
impl From<serde_json::Error> for Error {
    fn from(value: serde_json::Error) -> Self {
        Self::Invalid(format!("Invalid metadata: {value}"))
    }
}
pub fn revision(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}
