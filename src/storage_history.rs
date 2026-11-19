//! Read existing content-addressed copies; restoration uses the ordinary guarded save.
use super::*;
use std::time::UNIX_EPOCH;

const MAX_DIRECTORY_ENTRIES: usize = 100_000;
const MAX_VERSIONS: usize = 2048;

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub revision: String,
    pub bytes: u64,
    /// File retention time, not an authoritative note-edit timeline.
    pub retained_unix_seconds: Option<u64>,
}
#[derive(Clone, Debug)]
pub struct HistoryVersion {
    pub note_id: String,
    pub revision: String,
    pub text: String,
}
fn validate_id(id: &str) -> Result<()> {
    if Uuid::parse_str(id).is_err() {
        return Err(Error::Invalid("Invalid note identity for history".into()));
    }
    Ok(())
}
fn validate_revision(value: &str) -> Result<()> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Error::Invalid("Invalid history revision".into()));
    }
    Ok(())
}
fn metadata(path: &Path) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file() || m.len() > MAX_NOTE_BYTES as u64 {
        return Err(Error::Invalid(
            "History copies must be regular files no larger than 2 MiB".into(),
        ));
    }
    Ok(m)
}
impl Vault {
    pub fn history_versions(&self, note_id: &str) -> Result<Vec<HistoryEntry>> {
        validate_id(note_id)?;
        let _lock = self.lock()?;
        let prefix = format!("{note_id}-");
        let mut versions = Vec::new();
        for (index, entry) in fs::read_dir(self.safe_path(".note-lab/history")?)?.enumerate() {
            if index >= MAX_DIRECTORY_ENTRIES {
                return Err(Error::Invalid("History exceeds 100,000 directory entries; preserve its files before organizing the archive".into()));
            }
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(suffix) = name.strip_prefix(&prefix) else {
                continue;
            };
            let revision = suffix
                .strip_suffix(".md")
                .ok_or_else(|| Error::Invalid("Invalid history copy filename".into()))?;
            validate_revision(revision)?;
            if versions.len() >= MAX_VERSIONS {
                return Err(Error::Invalid("This note exceeds 2,048 retained versions; preserve its files before organizing the archive".into()));
            }
            let m = metadata(&self.safe_path(&format!(".note-lab/history/{name}"))?)?;
            versions.push(HistoryEntry {
                revision: revision.into(),
                bytes: m.len(),
                retained_unix_seconds: m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs()),
            });
        }
        versions.sort_by(|a, b| {
            b.retained_unix_seconds
                .cmp(&a.retained_unix_seconds)
                .then_with(|| a.revision.cmp(&b.revision))
        });
        Ok(versions)
    }
    pub fn read_history_version(
        &self,
        note_id: &str,
        history_revision: &str,
    ) -> Result<HistoryVersion> {
        validate_id(note_id)?;
        validate_revision(history_revision)?;
        let _lock = self.lock()?;
        let path = self.safe_path(&format!(
            ".note-lab/history/{note_id}-{history_revision}.md"
        ))?;
        metadata(&path)?;
        let text = read_note(&path)?;
        if revision(&text) != history_revision {
            return Err(Error::Invalid(
                "History copy failed its integrity check; its contents have not been used".into(),
            ));
        }
        Ok(HistoryVersion {
            note_id: note_id.into(),
            revision: history_revision.into(),
            text,
        })
    }
    pub fn restore_history(
        &self,
        note_id: &str,
        history_revision: &str,
        expected_current_revision: &str,
    ) -> Result<(Note, Snapshot)> {
        // Verify again at action time. The loaded bytes remain immutable while the
        // ordinary save reacquires the lock and checks the current note revision.
        let version = self.read_history_version(note_id, history_revision)?;
        self.save_and_snapshot(note_id, expected_current_revision, &version.text)
    }
}
