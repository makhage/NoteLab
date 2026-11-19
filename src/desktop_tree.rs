//! The notebook outline's open folders in the sidebar, kept for the
//! session. The rows themselves come from the file tree (files slice,
//! `desktop_files.rs`): folders, notes and every other file type.
use std::collections::HashSet;

/// Every folder that contains `path`, outermost first ("a/b/c.md" → a, a/b).
pub(super) fn ancestors(path: &str) -> Vec<String> {
    let mut folders: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    folders.pop();
    (1..=folders.len())
        .map(|n| folders[..n].join("/"))
        .collect()
}

/// Which folders are open in one notebook, kept for the session.
#[derive(Clone, Default)]
pub(super) struct TreeState {
    pub open: HashSet<String>,
    pub version: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ancestors_list_every_enclosing_folder_outermost_first() {
        assert_eq!(ancestors("a/b/c.md"), ["a", "a/b"]);
        assert!(ancestors("c.md").is_empty());
    }
}
