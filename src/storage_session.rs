//! The window's session beside the other notebook preferences (session
//! slice): `.note-lab/session.json`, bounded, revision-checked, replaced
//! atomically under the vault lock.
use super::*;
use crate::session::{SavedSession, Session, FORMAT, MAX_SESSION_BYTES};

const PATH: &str = ".note-lab/session.json";

impl Vault {
    pub fn session(&self) -> Result<SavedSession> {
        let _lock = self.lock()?;
        self.read_session()
    }
    fn read_session(&self) -> Result<SavedSession> {
        let path = self.safe_path(PATH)?;
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(SavedSession::default())
            }
            Err(e) => return Err(e.into()),
            Ok(m) if !m.is_file() || m.len() > MAX_SESSION_BYTES => {
                return Err(Error::Invalid(
                    "The session must be a regular file smaller than 256 KiB".into(),
                ));
            }
            Ok(_) => {}
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_SESSION_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_SESSION_BYTES {
            return Err(Error::Invalid("The session exceeds 256 KiB".into()));
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| Error::Invalid("The session is not UTF-8".into()))?;
        let session: Session = serde_json::from_str(text)?;
        session.validate()?;
        // A session this build may not change is not restored from either.
        session.writable()?;
        Ok(SavedSession {
            session,
            revision: Some(revision(text)),
        })
    }
    /// Replace the session, only if the file is still the `expected`
    /// revision (`None`: only if there is none yet).
    pub fn save_session(&self, expected: Option<&str>, session: &Session) -> Result<SavedSession> {
        session.validate()?;
        session.writable()?;
        let _lock = self.lock()?;
        let current = self.read_session()?;
        if current.revision.as_deref() != expected {
            return Err(Error::Conflict {
                expected: expected.unwrap_or("none").into(),
                actual: current.revision.unwrap_or_else(|| "none".into()),
            });
        }
        let mut stored = session.clone();
        stored.version = stored.version.max(FORMAT);
        let text = serde_json::to_string_pretty(&stored)? + "\n";
        if text.len() as u64 > MAX_SESSION_BYTES {
            return Err(Error::Invalid("The session would exceed 256 KiB".into()));
        }
        let path = self.safe_path(PATH)?;
        atomic_write(&path, text.as_bytes(), expected.is_none())?;
        Ok(SavedSession {
            session: stored,
            revision: Some(revision(&text)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{SavedPane, SavedTab};
    use serde_json::Value;

    fn notebook() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        (dir, vault)
    }

    #[test]
    fn the_session_round_trips_and_a_stale_revision_is_refused() {
        let (dir, vault) = notebook();
        let first = vault.session().unwrap();
        assert!(first.revision.is_none());
        let mut next = Session::default();
        next.panes.push(SavedPane {
            tabs: vec![SavedTab {
                kind: "note".into(),
                note: "n".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        let saved = vault.save_session(None, &next).unwrap();
        assert_eq!(vault.session().unwrap().session, next);
        // Creating again without a revision never replaces the file.
        assert!(vault.save_session(None, &Session::default()).is_err());
        let newer = vault
            .save_session(saved.revision.as_deref(), &Session::default())
            .unwrap();
        assert!(matches!(
            vault.save_session(saved.revision.as_deref(), &next),
            Err(Error::Conflict { .. })
        ));
        vault
            .save_session(newer.revision.as_deref(), &next)
            .unwrap();
        let json: Value =
            serde_json::from_str(&fs::read_to_string(dir.path().join(PATH)).unwrap()).unwrap();
        assert_eq!(json["panes"][0]["tabs"][0]["note"], "n");
    }

    #[test]
    fn newer_damaged_or_linked_sessions_are_never_replaced() {
        let (dir, vault) = notebook();
        let path = dir.path().join(PATH);
        for text in [
            "not json",
            r#"{"version": 9, "compatible": 9}"#,
            r#"{"panes": "many"}"#,
        ] {
            fs::write(&path, text).unwrap();
            assert!(vault.session().is_err(), "{text}");
            let revision = Some(crate::revision(text));
            assert!(vault
                .save_session(revision.as_deref(), &Session::default())
                .is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
        // Fields from a newer build survive a save from this one.
        let newer = r#"{"version": 4, "compatible": 1, "dock": {"x": 1}, "panes": [{"tabs": [], "width": 9}]}"#;
        fs::write(&path, newer).unwrap();
        let loaded = vault.session().unwrap();
        vault
            .save_session(loaded.revision.as_deref(), &loaded.session)
            .unwrap();
        let json: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(json["version"], 4);
        assert_eq!(json["dock"]["x"], 1);
        assert_eq!(json["panes"][0]["width"], 9);
        fs::remove_file(&path).unwrap();
        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap();
            let target = outside.path().join("session.json");
            fs::write(&target, "{}").unwrap();
            std::os::unix::fs::symlink(&target, &path).unwrap();
            assert!(vault.session().is_err());
            assert!(vault.save_session(None, &Session::default()).is_err());
            assert_eq!(fs::read_to_string(&target).unwrap(), "{}");
        }
    }
}
