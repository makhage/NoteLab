//! Compact build_context replies (MCP compact slice). The default reply is
//! plain text: a call-scoped handle such as `[c41.3]`, the note title and
//! `path#L<start>-<end>` per passage, then the passage text. Each handle's
//! full record (note and block ids, revision, byte and line ranges, scores,
//! hops, query terms and evidence state) stays on the server in the
//! retrieval log, `.note-lab/retrieval-log.jsonl` (one appended line per
//! call since the MCP speed slice), and `resolve` returns it with a
//! revision check. `detail: full` keeps the original JSON bundle.
use crate::{retrieval::ContextBundle, Error, Policy, Result, RetrievalBudget, Snapshot};
#[cfg(feature = "mcp")]
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::fmt::Write as _;

/// The format of `.note-lab/retrieval-log.json`, one JSON document.
pub const LOG_FORMAT: u32 = 1;
/// MCP speed slice: the format of `.note-lab/retrieval-log.jsonl`, a header
/// line and one appended line per call.
pub const LINES_FORMAT: u32 = 2;
/// The log keeps the newest calls only; older handles expire.
pub const MAX_LOGGED_CALLS: usize = 128;
/// The log's size cap when it is written. The newest call always stays.
pub const MAX_LOG_BYTES: usize = 2 * 1024 * 1024;
/// At most this many handles per `resolve` call.
pub const MAX_RESOLVE_HANDLES: usize = 100;
/// The status line names at most this many uncovered query terms.
const MAX_UNCOVERED_TERMS: usize = 12;

/// How much a build_context reply carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "mcp", derive(rmcp::schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Detail {
    #[default]
    Concise,
    Full,
}

/// `detail: full`: the bundle exactly as build_context has always returned
/// it, with the per-passage `state_after` trace only when asked for.
pub fn full_value(bundle: &ContextBundle, include_trace: bool) -> Result<Value> {
    let mut value = serde_json::to_value(bundle)?;
    if !include_trace {
        if let Some(evidence) = value.get_mut("evidence").and_then(Value::as_array_mut) {
            for e in evidence {
                if let Some(e) = e.as_object_mut() {
                    e.remove("state_after");
                }
            }
        }
    }
    Ok(value)
}

/// The handle of passage `index` (zero-based) in call `call`.
pub fn handle(call: u64, index: usize) -> String {
    format!("c{call}.{}", index + 1)
}

/// Read `c41.3` (or `[c41.3]`) as (call 41, passage 3).
pub fn parse_handle(text: &str) -> Option<(u64, usize)> {
    let text = text.trim();
    let text = text
        .strip_prefix('[')
        .and_then(|t| t.strip_suffix(']'))
        .unwrap_or(text);
    let (call, passage) = text.strip_prefix('c')?.split_once('.')?;
    let digits = |s: &str| !s.is_empty() && s.len() <= 19 && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(call) || !digits(passage) {
        return None;
    }
    let (call, passage) = (call.parse::<u64>().ok()?, passage.parse::<usize>().ok()?);
    (call > 0 && passage > 0).then_some((call, passage))
}

/// The one status line, only when it gives the caller something to act on:
/// query terms no selected passage contains, a word budget that left
/// passages out, or an empty reply. It names the stop reason.
pub fn status_line(bundle: &ContextBundle) -> Option<String> {
    let uncovered = &bundle.state.unresolved_query_terms;
    if uncovered.is_empty() && bundle.stop_reason != "context_budget" && !bundle.evidence.is_empty()
    {
        return None;
    }
    let mut line = format!("stopped: {}", bundle.stop_reason);
    if !uncovered.is_empty() {
        let shown: Vec<_> = uncovered
            .iter()
            .take(MAX_UNCOVERED_TERMS)
            .map(String::as_str)
            .collect();
        let _ = write!(line, "; uncovered: {}", shown.join(", "));
        if uncovered.len() > MAX_UNCOVERED_TERMS {
            let _ = write!(line, " (+{} more)", uncovered.len() - MAX_UNCOVERED_TERMS);
        }
    }
    Some(line)
}

/// The default reply: per passage a handle, the title and `path#L<a>-<b>`,
/// then the exact passage text; at most one status line at the end. `note`
/// joins the status line (for example when the handles could not be saved).
pub fn concise_text(bundle: &ContextBundle, call: u64, note: Option<&str>) -> String {
    let mut out = String::new();
    for (i, e) in bundle.evidence.iter().enumerate() {
        let c = &e.citation;
        let _ = write!(
            out,
            "[{}] {} — {}#L{}-{}",
            handle(call, i),
            c.title,
            c.path,
            c.line_start,
            c.line_end
        );
        if e.granularity == "heading_fragment" {
            out.push_str(" (heading only)");
        }
        // graph_budget slice: "(n of m sentences)" when the note was trimmed.
        if let Some(suffix) = crate::retrieval::trimmed_suffix(e) {
            out.push_str(&suffix);
        }
        out.push('\n');
        out.push_str(e.text.trim_end());
        out.push_str("\n\n");
    }
    if bundle.evidence.is_empty() {
        out.push_str("No passages matched.\n\n");
    }
    let status = match (status_line(bundle), note) {
        (Some(line), Some(note)) => Some(format!("{line}; {note}")),
        (line, note) => line.or_else(|| note.map(str::to_owned)),
    };
    if let Some(status) = status {
        out.push_str(&status);
    }
    out.truncate(out.trim_end().len());
    out
}

/// One build_context call in the log.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoggedCall {
    pub call: u64,
    pub query: String,
    pub policy: Policy,
    pub budget: RetrievalBudget,
    pub graph_revision: String,
    pub stop_reason: String,
    /// The evidence state after the last passage.
    pub state: Value,
    /// One record per handle, in reply order: the full evidence entry
    /// (citation, scores, hops, via, new query terms, state_after) without
    /// its passage text.
    pub records: Vec<Value>,
}

/// MCP speed slice: of calls whose serialized lengths (plus a newline) are
/// `sizes`, oldest first, the index of the first one kept: at most
/// `max_calls`, then the oldest dropped while the total (with a 64-byte
/// allowance) exceeds `max_bytes`. The newest call always stays.
pub fn first_kept(sizes: &[usize], max_calls: usize, max_bytes: usize) -> usize {
    let excess = sizes.len().saturating_sub(max_calls.max(1));
    let sizes = &sizes[excess..];
    let mut total = 64 + sizes.iter().sum::<usize>();
    let mut drop = 0;
    while drop + 1 < sizes.len() && total > max_bytes {
        total -= sizes[drop];
        drop += 1;
    }
    excess + drop
}
impl LoggedCall {
    /// The log record of one build_context result: each evidence entry
    /// without its passage text.
    pub fn new(call: u64, query: &str, bundle: &ContextBundle) -> Result<Self> {
        let records = bundle
            .evidence
            .iter()
            .map(|e| {
                let mut value = serde_json::to_value(e)?;
                if let Some(object) = value.as_object_mut() {
                    object.remove("text");
                }
                Ok(value)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            call,
            query: query.to_owned(),
            policy: bundle.policy,
            budget: bundle.budget.clone(),
            graph_revision: bundle.graph_revision.clone(),
            stop_reason: bundle.stop_reason.clone(),
            state: serde_json::to_value(&bundle.state)?,
            records,
        })
    }
}

/// The handle table: calls in the window `resolve` serves.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetrievalLog {
    pub version: u32,
    /// The next call number. It only grows, so pruned or restarted logs never
    /// hand out a handle twice.
    pub next_call: u64,
    pub calls: Vec<LoggedCall>,
}
impl Default for RetrievalLog {
    fn default() -> Self {
        Self {
            version: LOG_FORMAT,
            next_call: 1,
            calls: Vec::new(),
        }
    }
}
impl RetrievalLog {
    /// Refuse a log this build does not understand or that could reuse handles.
    pub fn validate(&self) -> Result<()> {
        if self.version == 0 || self.version > LOG_FORMAT {
            return Err(Error::Invalid(format!(
                "The retrieval log has format {}; this build reads format {LOG_FORMAT}",
                self.version
            )));
        }
        let mut previous = 0;
        for call in &self.calls {
            if call.call <= previous || call.call >= self.next_call {
                return Err(Error::Invalid(
                    "The retrieval log's call numbers are out of order".into(),
                ));
            }
            previous = call.call;
        }
        Ok(())
    }
    /// Add a call and return its number.
    pub fn record(&mut self, query: &str, bundle: &ContextBundle) -> Result<u64> {
        let call = self.next_call;
        self.next_call = call
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("The retrieval log's call counter is full".into()))?;
        self.calls.push(LoggedCall::new(call, query, bundle)?);
        Ok(call)
    }
    /// Drop the oldest calls beyond `max_calls` or `max_bytes` and return the
    /// file text. The newest call always stays.
    pub fn pruned_text(&mut self, max_calls: usize, max_bytes: usize) -> Result<String> {
        let sizes = self
            .calls
            .iter()
            .map(|c| Ok(serde_json::to_string(c)?.len() + 1))
            .collect::<Result<Vec<_>>>()?;
        self.calls.drain(..first_kept(&sizes, max_calls, max_bytes));
        Ok(serde_json::to_string(self)? + "\n")
    }
    fn find(&self, call: u64) -> Option<&LoggedCall> {
        self.calls
            .binary_search_by_key(&call, |c| c.call)
            .ok()
            .map(|i| &self.calls[i])
    }
    /// Why a well-formed handle is not in the log, and what to do.
    fn unknown(&self, call: u64, passage: usize) -> String {
        let name = format!("c{call}.{passage}");
        let span = match (self.calls.first(), self.calls.last()) {
            (Some(first), Some(last)) if first.call == last.call => format!("c{}", last.call),
            (Some(first), Some(last)) => format!("c{}–c{}", first.call, last.call),
            _ => "no calls yet".into(),
        };
        match self.find(call) {
            Some(c) => format!(
                "{name}: call c{call} returned {} passage(s), c{call}.1–c{call}.{}",
                c.records.len(),
                c.records.len()
            ),
            None if call >= self.next_call => format!(
                "{name} was never issued (the log holds {span}); copy handles exactly from a build_context reply"
            ),
            None => format!(
                "{name} has expired (the log keeps the newest {MAX_LOGGED_CALLS} calls: {span}); run build_context again for fresh handles"
            ),
        }
    }
}

/// Full records for `handles`, each marked `current` when the note still has
/// the logged revision and `stale` otherwise, plus each call's query, policy,
/// budget, graph revision and stop reason (its final state is the last
/// record's `state_after`). Unknown handles get an error entry; if none
/// resolves, the whole call is an error.
pub fn resolve(log: &RetrievalLog, snapshot: &Snapshot, handles: &[String]) -> Result<Value> {
    if handles.is_empty() || handles.len() > MAX_RESOLVE_HANDLES {
        return Err(Error::Invalid(format!(
            "Pass 1–{MAX_RESOLVE_HANDLES} handles, such as c41.3, from build_context replies"
        )));
    }
    let mut records = Vec::new();
    let mut calls = Map::new();
    let mut failures = Vec::new();
    for raw in handles {
        let Some((call, passage)) = parse_handle(raw) else {
            let message = format!(
                "{raw:?} is not a handle; handles look like c41.3, as printed in build_context replies"
            );
            records.push(json!({"handle": raw, "error": "invalid_handle", "message": message}));
            failures.push(message);
            continue;
        };
        let name = format!("c{call}.{passage}");
        let Some((logged, record)) = log
            .find(call)
            .and_then(|c| c.records.get(passage - 1).map(|r| (c, r)))
        else {
            let message = log.unknown(call, passage);
            records.push(json!({"handle": name, "error": "unknown_handle", "message": message}));
            failures.push(message);
            continue;
        };
        let citation = &record["citation"];
        let note_id = citation["note_id"].as_str().unwrap_or_default();
        let block_id = citation["block_id"].as_str().unwrap_or_default();
        let logged_revision = citation["revision"].as_str().unwrap_or_default();
        let mut entry = Map::new();
        entry.insert("handle".into(), json!(name));
        match snapshot.note(note_id) {
            Ok(note) if note.revision == logged_revision => {
                entry.insert("status".into(), json!("current"));
            }
            Ok(note) => {
                entry.insert("status".into(), json!("stale"));
                entry.insert("current_revision".into(), json!(note.revision));
                entry.insert(
                    "passage_present".into(),
                    json!(snapshot.block(note_id, block_id).is_ok()),
                );
            }
            Err(_) => {
                entry.insert("status".into(), json!("stale"));
                entry.insert("current_revision".into(), Value::Null);
                entry.insert("passage_present".into(), json!(false));
            }
        }
        if let Some(fields) = record.as_object() {
            for (key, value) in fields {
                entry.insert(key.clone(), value.clone());
            }
        }
        // graph_budget slice: where a stale record's sentence spans are now.
        if entry["status"] == "stale" {
            if let Some(now) = record
                .get("spans")
                .and_then(|spans| crate::retrieval::current_spans(snapshot, note_id, spans))
            {
                entry.insert("current_spans".into(), now);
            }
        }
        records.push(Value::Object(entry));
        calls.entry(format!("c{call}")).or_insert_with(|| {
            json!({"query": logged.query, "policy": logged.policy, "budget": logged.budget,
                "graph_revision": logged.graph_revision, "stop_reason": logged.stop_reason})
        });
    }
    if failures.len() == records.len() {
        return Err(Error::Missing(failures.join("; ")));
    }
    Ok(json!({"graph_revision": snapshot.graph_revision, "records": records, "calls": calls}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Vault;

    fn notebook() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        vault
            .create(
                "Alpha.md",
                "# Alpha\n\nThe river delta is wide. See [[Beta]].\n",
            )
            .unwrap();
        vault
            .create("Beta.md", "# Beta\n\nThe river source lies in the hills.\n")
            .unwrap();
        vault
            .create("Gamma.md", "# Gamma\n\nNothing about water here.\n")
            .unwrap();
        (dir, vault)
    }
    fn bundle(vault: &Vault, query: &str) -> ContextBundle {
        vault
            .snapshot()
            .unwrap()
            .build_context(query, Policy::GraphAdaptive, RetrievalBudget::default())
            .unwrap()
    }
    fn handles(text: &str) -> Vec<String> {
        text.lines()
            .filter_map(|l| {
                l.strip_prefix('[')?
                    .split_once(']')
                    .map(|(h, _)| h.to_owned())
            })
            .collect()
    }

    #[test]
    fn concise_reply_is_handles_titles_paths_and_exact_text() {
        let (_dir, vault) = notebook();
        let b = bundle(&vault, "river delta source");
        assert_eq!(b.evidence.len(), 2);
        let text = concise_text(&b, 7, None);
        let mut expected = String::new();
        for (i, e) in b.evidence.iter().enumerate() {
            let c = &e.citation;
            expected += &format!(
                "[c7.{}] {} — {}#L{}-{}\n{}\n\n",
                i + 1,
                c.title,
                c.path,
                c.line_start,
                c.line_end,
                e.text.trim_end()
            );
        }
        // Every query term is covered: no status line.
        assert_eq!(text, expected.trim_end());
        assert!(text.starts_with("[c7.1] "));
        for e in &b.evidence {
            assert!(!text.contains(&e.citation.note_id));
            assert!(!text.contains(&e.citation.revision));
        }
        assert!(!text.contains('{') && !text.contains("score") && !text.contains("caveat"));

        // Uncovered terms are actionable, so one line names them and the stop reason.
        let b = bundle(&vault, "river zebra");
        let text = concise_text(&b, 8, None);
        let last = text.lines().last().unwrap();
        assert_eq!(
            last,
            format!("stopped: {}; uncovered: zebra", b.stop_reason)
        );
        assert_eq!(text.matches("stopped:").count(), 1);

        // Nothing matched.
        let b = bundle(&vault, "zebra");
        assert_eq!(
            concise_text(&b, 9, None),
            "No passages matched.\n\nstopped: no_retrieval_signal; uncovered: zebra"
        );
        // A note joins the status line; a heading fallback is marked.
        let mut b = bundle(&vault, "river delta source");
        b.evidence[0].granularity = "heading_fragment".into();
        let text = concise_text(&b, 10, Some("handles not saved"));
        assert!(text.lines().next().unwrap().ends_with(" (heading only)"));
        assert!(text.ends_with("\n\nhandles not saved"));
    }

    #[test]
    fn handles_stay_unique_across_calls_and_restarts() {
        let (dir, vault) = notebook();
        let b = bundle(&vault, "river delta source");
        let mut seen = std::collections::BTreeSet::new();
        for expected in 1..=3 {
            let call = vault.log_retrieval("river delta source", &b).unwrap();
            assert_eq!(call, expected);
            for h in handles(&concise_text(&b, call, None)) {
                assert!(seen.insert(h));
            }
        }
        drop(vault);
        // A new server process opens the same notebook.
        let vault = Vault::open(dir.path()).unwrap();
        let call = vault.log_retrieval("river delta source", &b).unwrap();
        assert_eq!(call, 4);
        for h in handles(&concise_text(&b, call, None)) {
            assert!(seen.insert(h));
        }
        assert_eq!(seen.len(), 8);
        let log = vault.retrieval_log().unwrap();
        assert_eq!(log.next_call, 5);
        assert_eq!(log.calls.len(), 4);
        assert!(log.calls[0].records[0].get("text").is_none());
        assert!(log.calls[0].records[0]["state_after"].is_object());

        // Pruning drops old calls but never rewinds the counter.
        let mut log = RetrievalLog::default();
        for _ in 0..MAX_LOGGED_CALLS + 5 {
            log.record("q", &b).unwrap();
        }
        let text = log.pruned_text(MAX_LOGGED_CALLS, MAX_LOG_BYTES).unwrap();
        assert_eq!(log.calls.len(), MAX_LOGGED_CALLS);
        assert_eq!(log.calls[0].call, 6);
        assert_eq!(log.next_call, MAX_LOGGED_CALLS as u64 + 6);
        let reread: RetrievalLog = serde_json::from_str(&text).unwrap();
        reread.validate().unwrap();
        // The byte cap keeps at least the newest call.
        log.pruned_text(MAX_LOGGED_CALLS, 10).unwrap();
        assert_eq!(log.calls.len(), 1);
        assert_eq!(log.calls[0].call, MAX_LOGGED_CALLS as u64 + 5);
    }

    #[test]
    fn resolve_marks_current_then_stale_and_explains_unknown_handles() {
        let (_dir, vault) = notebook();
        let b = bundle(&vault, "river delta source");
        let call = vault.log_retrieval("river delta source", &b).unwrap();
        let first = &b.evidence[0].citation;
        let log = vault.retrieval_log().unwrap();
        let snapshot = vault.snapshot().unwrap();
        let reply = resolve(&log, &snapshot, &["[c1.1]".into(), "c1.2".into()]).unwrap();
        let record = &reply["records"][0];
        assert_eq!(call, 1);
        assert_eq!(record["handle"], "c1.1");
        assert_eq!(record["status"], "current");
        assert_eq!(record["citation"]["note_id"], first.note_id);
        assert_eq!(record["citation"]["block_id"], first.block_id);
        assert_eq!(record["citation"]["revision"], first.revision);
        assert_eq!(record["citation"]["byte_start"], first.byte_start);
        assert_eq!(record["citation"]["line_end"], first.line_end);
        assert_eq!(record["graph_hops"], b.evidence[0].graph_hops);
        assert!(record["score"].is_number() && record["new_query_terms"].is_array());
        assert!(record["state_after"]["unresolved_query_terms"].is_array());
        assert!(record.get("text").is_none());
        assert_eq!(reply["records"][1]["status"], "current");
        assert_eq!(reply["calls"]["c1"]["query"], "river delta source");
        assert_eq!(reply["calls"]["c1"]["stop_reason"], b.stop_reason);

        // Edit the note behind c1.1: the record is stale, the other stays current.
        let note = snapshot.note(&first.note_id).unwrap();
        let edited = vault
            .save(
                &note.id,
                &note.revision,
                "# Alpha\n\nThe river delta moved.\n",
            )
            .unwrap();
        let snapshot = vault.snapshot().unwrap();
        let reply = resolve(&log, &snapshot, &["c1.1".into(), "c1.2".into()]).unwrap();
        let record = &reply["records"][0];
        assert_eq!(record["status"], "stale");
        assert_eq!(record["current_revision"], edited.revision);
        assert_eq!(record["passage_present"], false);
        assert_eq!(record["citation"]["revision"], first.revision);
        assert_eq!(reply["records"][1]["status"], "current");

        // Unknown handles: a clear error per handle, and an error call when none resolves.
        let reply = resolve(
            &log,
            &snapshot,
            &["c1.1".into(), "c99.1".into(), "x".into()],
        )
        .unwrap();
        assert_eq!(reply["records"][1]["error"], "unknown_handle");
        assert!(reply["records"][1]["message"]
            .as_str()
            .unwrap()
            .contains("never issued"));
        assert_eq!(reply["records"][2]["error"], "invalid_handle");
        let Err(Error::Missing(message)) = resolve(&log, &snapshot, &["c1.9".into()]) else {
            panic!("an unknown handle must be an error");
        };
        assert!(message.contains("c1.9: call c1 returned 2 passage(s), c1.1–c1.2"));
        let mut pruned = log.clone();
        for _ in 0..MAX_LOGGED_CALLS {
            pruned.record("q", &b).unwrap();
        }
        pruned.pruned_text(MAX_LOGGED_CALLS, MAX_LOG_BYTES).unwrap();
        let Err(Error::Missing(message)) = resolve(&pruned, &snapshot, &["c1.1".into()]) else {
            panic!("an expired handle must be an error");
        };
        assert!(message.contains("expired") && message.contains("run build_context again"));
        let Err(Error::Missing(message)) = resolve(&log, &snapshot, &["c5.1".into()]) else {
            panic!("a handle never issued must be an error");
        };
        assert!(
            message.contains("never issued (the log holds c1)"),
            "{message}"
        );
        assert!(resolve(&log, &snapshot, &[]).is_err());
    }

    #[test]
    fn full_detail_is_the_original_reply_byte_for_byte() {
        let (_dir, vault) = notebook();
        let b = bundle(&vault, "river delta source");
        // The original build_context reply, as the MCP adapter built it before
        // this slice: the serialized bundle without per-passage state_after.
        let mut original = serde_json::to_value(&b).unwrap();
        for e in original["evidence"].as_array_mut().unwrap() {
            e.as_object_mut().unwrap().remove("state_after");
        }
        assert_eq!(
            full_value(&b, false).unwrap().to_string(),
            original.to_string()
        );
        assert_eq!(
            full_value(&b, true).unwrap().to_string(),
            serde_json::to_value(&b).unwrap().to_string()
        );
        let full = full_value(&b, false).unwrap();
        let keys: Vec<_> = full.as_object().unwrap().keys().cloned().collect();
        assert_eq!(
            keys,
            [
                "budget",
                "caveat",
                "context_text_bytes",
                "evidence",
                "experimental",
                "graph_revision",
                "policy",
                "schema_version",
                "state",
                "stop_reason"
            ]
        );
        assert!(full["caveat"]
            .as_str()
            .unwrap()
            .starts_with("Query-term coverage is lexical bookkeeping"));
        assert!(full["evidence"][0]["citation"]["revision"].is_string());
    }

    #[test]
    fn a_damaged_or_newer_log_is_never_replaced() {
        let (dir, vault) = notebook();
        let b = bundle(&vault, "river");
        let path = dir.path().join(".note-lab/retrieval-log.json");
        // A call number at or past the counter could hand out a handle twice.
        let mut rewound = RetrievalLog::default();
        rewound.record("river", &b).unwrap();
        rewound.next_call = 1;
        assert!(rewound.validate().is_err());
        let rewound = serde_json::to_string(&rewound).unwrap();
        for text in [
            "not json",
            "{\"version\":9,\"next_call\":3,\"calls\":[]}",
            rewound.as_str(),
        ] {
            std::fs::write(&path, text).unwrap();
            assert!(vault.log_retrieval("river", &b).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
        assert_eq!(parse_handle(" c12.3 "), Some((12, 3)));
        assert_eq!(parse_handle("[c12.3]"), Some((12, 3)));
        for bad in [
            "c0.1",
            "c1.0",
            "12.3",
            "c1",
            "c1.2.3",
            "c-1.2",
            "c99999999999999999999.1",
        ] {
            assert_eq!(parse_handle(bad), None, "{bad}");
        }
    }
}
