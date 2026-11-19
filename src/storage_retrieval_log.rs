//! The retrieval log beside the other notebook metadata (MCP compact
//! slice): build_context handles mapped to full records. The call counter
//! survives pruning and server restarts.
//!
//! MCP speed slice: `.note-lab/retrieval-log.jsonl`, appended to.
//! - Line 1 is a header, `{"version":2,"next_call":N}`: the counter when the
//!   file was last written whole. Then one call per line, numbers ascending.
//! - A call appends its line with one write and syncs the file (`sync_all`,
//!   as every other metadata write here) before the reply is sent, all under
//!   the vault lock. The next number is one past the larger of N and the last
//!   call, read from the file's two ends, so restarts and other processes
//!   never reuse one.
//! - A last line without its newline is a torn write: readers ignore it and
//!   the next writer cuts it off (its number was never handed out). Any
//!   other line that does not parse makes the log damaged: never replaced.
//! - Once `MAX_LOGGED_CALLS` calls were appended since the header, or the
//!   file would pass twice `MAX_LOG_BYTES`, it is rewritten atomically with
//!   only the calls `resolve` still serves and the current counter.
//! - Readers serve the same window the whole-file log kept: the newest
//!   `MAX_LOGGED_CALLS` calls within `MAX_LOG_BYTES`.
//! - The format-1 file `.note-lab/retrieval-log.json` (one JSON document) is
//!   carried over once, then replaced by a format-2 marker holding the
//!   counter, so earlier builds refuse the log instead of reusing handles.
use super::*;
use crate::retrieval::ContextBundle;
use crate::retrieval_log::{
    first_kept, LoggedCall, RetrievalLog, LINES_FORMAT, LOG_FORMAT, MAX_LOGGED_CALLS, MAX_LOG_BYTES,
};
use std::io::{Seek, SeekFrom};

const PATH: &str = ".note-lab/retrieval-log.jsonl";
/// The format-1 log, read once to carry it over.
const OLD_PATH: &str = ".note-lab/retrieval-log.json";
/// Reading the format-1 log refuses anything larger than twice its cap.
const MAX_OLD_READ_BYTES: u64 = 2 * MAX_LOG_BYTES as u64;
/// The appended log is compacted before it passes this size.
const COMPACT_BYTES: u64 = 2 * MAX_LOG_BYTES as u64;
/// Reading the appended log refuses anything larger.
const MAX_READ_BYTES: u64 = 2 * COMPACT_BYTES;
/// The header is one short line.
const MAX_HEADER_BYTES: u64 = 256;
/// The tail is searched in steps of this size.
const TAIL_STEP: u64 = 64 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    version: u32,
    next_call: u64,
}
fn header_line(next_call: u64) -> Result<String> {
    Ok(serde_json::to_string(&Header {
        version: LINES_FORMAT,
        next_call,
    })? + "\n")
}
fn damaged() -> Error {
    Error::Invalid(format!(
        "{PATH} is damaged; move it aside to start a new log"
    ))
}
fn full() -> Error {
    Error::Invalid("The retrieval log's call counter is full".into())
}
/// The header from its line (without the newline).
fn parse_header(line: &[u8]) -> Result<Header> {
    let header: Header = serde_json::from_slice(line).map_err(|_| damaged())?;
    if header.version != LINES_FORMAT {
        return Err(if header.version > LINES_FORMAT {
            Error::Invalid(format!(
                "The retrieval log has format {}; this build reads format {LINES_FORMAT}",
                header.version
            ))
        } else {
            damaged()
        });
    }
    Ok(header)
}
fn parse_call(line: &[u8]) -> Result<LoggedCall> {
    let call: LoggedCall = serde_json::from_slice(line).map_err(|_| damaged())?;
    if call.call == 0 {
        return Err(damaged());
    }
    Ok(call)
}

/// What an append needs from the file's two ends.
struct Tail {
    header: Header,
    /// Bytes up to and including the last newline: the complete lines.
    complete: u64,
    /// The last call's number, 0 when there is none.
    last_call: u64,
}

/// The whole appended log: the header and every complete call line with its
/// length (newline included).
struct Lines {
    header: Header,
    calls: Vec<(LoggedCall, usize)>,
}
impl Lines {
    fn next_call(&self) -> Result<u64> {
        let after_last = match self.calls.last() {
            Some((c, _)) => c.call.checked_add(1).ok_or_else(full)?,
            None => 1,
        };
        Ok(self.header.next_call.max(after_last))
    }
    /// The calls `resolve` serves, as the whole-file log kept them.
    fn window(self) -> Result<RetrievalLog> {
        let next_call = self.next_call()?;
        let sizes: Vec<usize> = self.calls.iter().map(|(_, n)| *n).collect();
        let first = first_kept(&sizes, MAX_LOGGED_CALLS, MAX_LOG_BYTES);
        let log = RetrievalLog {
            version: LOG_FORMAT,
            next_call,
            calls: self.calls.into_iter().skip(first).map(|(c, _)| c).collect(),
        };
        log.validate()?;
        Ok(log)
    }
}

impl Vault {
    pub fn retrieval_log(&self) -> Result<RetrievalLog> {
        let _lock = self.lock()?;
        match self.read_lines()? {
            Some(lines) => lines.window(),
            None => Ok(self.read_old_log()?.unwrap_or_default()),
        }
    }
    /// The format-1 log or the marker left in its place (`None`: no file).
    fn read_old_log(&self) -> Result<Option<RetrievalLog>> {
        let path = self.safe_path(OLD_PATH)?;
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
            Ok(m) if !m.is_file() || m.len() > MAX_OLD_READ_BYTES => {
                return Err(Error::Invalid(format!(
                    "{OLD_PATH} must be a regular file smaller than 4 MiB; move it aside to start a new log"
                )));
            }
            Ok(_) => {}
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_OLD_READ_BYTES + 1)
            .read_to_end(&mut bytes)?;
        let log: RetrievalLog = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|text| serde_json::from_str(text).ok())
            .ok_or_else(|| {
                Error::Invalid(format!(
                    "{OLD_PATH} is damaged; move it aside to start a new log"
                ))
            })?;
        // The marker: only the counter.
        if log.version == LINES_FORMAT && log.calls.is_empty() {
            return Ok(Some(log));
        }
        log.validate()?;
        Ok(Some(log))
    }
    /// The appended log's path, if the file exists and may be read.
    fn lines_path(&self) -> Result<Option<PathBuf>> {
        let path = self.safe_path(PATH)?;
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
            Ok(m) if !m.is_file() || m.len() > MAX_READ_BYTES => Err(Error::Invalid(format!(
                "{PATH} must be a regular file smaller than 8 MiB; move it aside to start a new log"
            ))),
            Ok(_) => Ok(Some(path)),
        }
    }
    fn read_lines(&self) -> Result<Option<Lines>> {
        let Some(path) = self.lines_path()? else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_READ_BYTES + 1)
            .read_to_end(&mut bytes)?;
        let complete = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        let mut lines = bytes[..complete].split_inclusive(|b| *b == b'\n');
        let header = parse_header(lines.next().ok_or_else(damaged)?.trim_ascii_end())?;
        let mut calls: Vec<(LoggedCall, usize)> = Vec::new();
        for line in lines {
            let call = parse_call(line.trim_ascii_end())?;
            if calls.last().is_some_and(|(c, _)| c.call >= call.call) {
                return Err(damaged());
            }
            calls.push((call, line.len()));
        }
        Ok(Some(Lines { header, calls }))
    }
    /// The header, the complete length and the last call, from the two ends.
    fn read_tail(file: &mut File, len: u64) -> Result<Tail> {
        let mut head = vec![0; len.min(MAX_HEADER_BYTES) as usize];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut head)?;
        let head_end = head.iter().position(|b| *b == b'\n').ok_or_else(damaged)? + 1;
        let header = parse_header(head[..head_end].trim_ascii_end())?;
        let head_end = head_end as u64;
        // Grow the tail until it holds the last complete line's start.
        let mut step = TAIL_STEP;
        loop {
            let start = len.saturating_sub(step).max(head_end);
            let mut tail = vec![0; (len - start) as usize];
            file.seek(SeekFrom::Start(start))?;
            file.read_exact(&mut tail)?;
            let Some(last_newline) = tail.iter().rposition(|b| *b == b'\n') else {
                if start == head_end {
                    // Only the header is complete.
                    return Ok(Tail {
                        header,
                        complete: head_end,
                        last_call: 0,
                    });
                }
                step = step.saturating_mul(2);
                continue;
            };
            let line_start = match tail[..last_newline].iter().rposition(|b| *b == b'\n') {
                Some(i) => i + 1,
                None if start == head_end => 0,
                None => {
                    step = step.saturating_mul(2);
                    continue;
                }
            };
            let call = parse_call(tail[line_start..last_newline].trim_ascii_end())?;
            return Ok(Tail {
                header,
                complete: start + last_newline as u64 + 1,
                last_call: call.call,
            });
        }
    }
    /// Create the appended log, carrying over the format-1 log (whose file
    /// then becomes a marker) or the counter of a marker. A format-1 log
    /// this build cannot read stops here, unchanged.
    fn create_lines(&self) -> Result<()> {
        let old = self.read_old_log()?;
        let (next_call, calls) = match &old {
            Some(log) => (log.next_call, log.calls.as_slice()),
            None => (1, &[][..]),
        };
        let mut text = header_line(next_call)?;
        for call in calls {
            text += &serde_json::to_string(call)?;
            text.push('\n');
        }
        atomic_write(&self.safe_path(PATH)?, text.as_bytes(), true)?;
        if old.is_some_and(|log| log.version != LINES_FORMAT) {
            let marker = RetrievalLog {
                version: LINES_FORMAT,
                next_call,
                calls: Vec::new(),
            };
            atomic_write(
                &self.safe_path(OLD_PATH)?,
                (serde_json::to_string(&marker)? + "\n").as_bytes(),
                false,
            )?;
        }
        Ok(())
    }
    /// Log one build_context result and return its call number. A log this
    /// build cannot read is never replaced.
    pub fn log_retrieval(&self, query: &str, bundle: &ContextBundle) -> Result<u64> {
        let _lock = self.lock()?;
        let path = match self.lines_path()? {
            Some(path) => path,
            None => {
                self.create_lines()?;
                self.lines_path()?.ok_or_else(damaged)?
            }
        };
        let mut file = OpenOptions::new().read(true).append(true).open(&path)?;
        let len = file.metadata()?.len();
        let tail = Self::read_tail(&mut file, len)?;
        let after_last = tail.last_call.checked_add(1).ok_or_else(full)?;
        let call = tail.header.next_call.max(after_last);
        call.checked_add(1).ok_or_else(full)?;
        let line = serde_json::to_string(&LoggedCall::new(call, query, bundle)?)? + "\n";
        let since_header = call - tail.header.next_call.min(call) + 1;
        if since_header >= MAX_LOGGED_CALLS as u64
            || tail.complete + line.len() as u64 > COMPACT_BYTES
        {
            drop(file);
            self.compact(&path, call, line)?;
            return Ok(call);
        }
        if tail.complete < len {
            // A torn last line: its call was never answered.
            file.set_len(tail.complete)?;
        }
        file.write_all(line.as_bytes())?;
        file.sync_all()?;
        Ok(call)
    }
    /// Rewrite the log atomically with the window `resolve` serves once
    /// `call` (whose `line` is new) is added, under the header `call + 1`.
    fn compact(&self, path: &Path, call: u64, line: String) -> Result<()> {
        let mut lines = self.read_lines()?.ok_or_else(damaged)?;
        let new = parse_call(line.trim_end().as_bytes())?;
        lines.calls.push((new, line.len()));
        let sizes: Vec<usize> = lines.calls.iter().map(|(_, n)| *n).collect();
        let first = first_kept(&sizes, MAX_LOGGED_CALLS, MAX_LOG_BYTES);
        let mut text = header_line(call + 1)?;
        for (c, _) in &lines.calls[first..] {
            text += &serde_json::to_string(c)?;
            text.push('\n');
        }
        atomic_write(path, text.as_bytes(), false)
    }
}

#[cfg(test)]
#[path = "storage_retrieval_log_tests.rs"]
mod tests;
