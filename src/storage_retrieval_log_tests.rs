//! MCP speed slice: the appended retrieval log.
use super::*;
use crate::retrieval_log::{concise_text, resolve};
use crate::{Policy, RetrievalBudget};

fn notebook() -> (tempfile::TempDir, Vault, ContextBundle) {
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
    let bundle = vault
        .snapshot()
        .unwrap()
        .build_context(
            "river delta source",
            Policy::GraphAdaptive,
            RetrievalBudget::default(),
        )
        .unwrap();
    (dir, vault, bundle)
}
fn read(dir: &tempfile::TempDir) -> Vec<u8> {
    fs::read(dir.path().join(PATH)).unwrap()
}
fn lines(bytes: &[u8]) -> usize {
    bytes.iter().filter(|b| **b == b'\n').count()
}

#[test]
fn each_call_appends_one_line() {
    let (dir, vault, b) = notebook();
    let mut before = Vec::new();
    for expected in 1..=3 {
        assert_eq!(vault.log_retrieval("river", &b).unwrap(), expected);
        let now = read(&dir);
        assert!(
            now.starts_with(&before),
            "earlier bytes are never rewritten"
        );
        assert_eq!(lines(&now), 1 + expected as usize);
        assert!(now.ends_with(b"\n"));
        before = now;
    }
    assert!(before.starts_with(b"{\"version\":2,\"next_call\":1}\n"));
    let log = vault.retrieval_log().unwrap();
    assert_eq!(log.next_call, 4);
    assert_eq!(
        log.calls.iter().map(|c| c.call).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert!(log.calls[0].records[0].get("text").is_none());
    // No format-1 file appears.
    assert!(!dir.path().join(OLD_PATH).exists());
}

#[test]
fn a_torn_last_line_is_ignored_then_cut_off() {
    let (dir, vault, b) = notebook();
    vault.log_retrieval("river", &b).unwrap();
    vault.log_retrieval("river", &b).unwrap();
    let path = dir.path().join(PATH);
    let whole = read(&dir);
    let line = String::from_utf8(whole.clone()).unwrap();
    let last = line
        .lines()
        .last()
        .unwrap()
        .replace("\"call\":2", "\"call\":3");
    // Half of a third line, as a crash mid-write leaves it.
    let mut torn = whole.clone();
    torn.extend_from_slice(&last.as_bytes()[..last.len() / 2]);
    fs::write(&path, &torn).unwrap();
    let log = vault.retrieval_log().unwrap();
    assert_eq!((log.next_call, log.calls.len()), (3, 2), "readers skip it");
    // Its number was never answered, so the next call takes it.
    assert_eq!(vault.log_retrieval("river", &b).unwrap(), 3);
    let now = read(&dir);
    assert!(now.starts_with(&whole) && now.ends_with(b"\n"));
    assert_eq!(lines(&now), 4);
    let log = vault.retrieval_log().unwrap();
    let snapshot = vault.snapshot().unwrap();
    let reply = resolve(&log, &snapshot, &["c3.1".into()]).unwrap();
    assert_eq!(reply["records"][0]["status"], "current");
    // A torn header is damage, not a torn call: refused, never replaced.
    fs::write(&path, b"{\"versi").unwrap();
    assert!(vault.log_retrieval("river", &b).is_err());
    assert_eq!(read(&dir), b"{\"versi");
}

#[test]
fn compaction_keeps_the_window_and_never_rewinds_the_counter() {
    let (dir, vault, b) = notebook();
    // The whole-file log of the compact slice, for comparison.
    let mut whole = RetrievalLog::default();
    let snapshot = vault.snapshot().unwrap();
    for expected in 1..=300u64 {
        let query = format!("river {}", "x".repeat((expected % 7) as usize * 50));
        assert_eq!(vault.log_retrieval(&query, &b).unwrap(), expected);
        assert_eq!(whole.record(&query, &b).unwrap(), expected);
        whole.pruned_text(MAX_LOGGED_CALLS, MAX_LOG_BYTES).unwrap();
        assert!(lines(&read(&dir)) <= 1 + 2 * MAX_LOGGED_CALLS);
    }
    let log = vault.retrieval_log().unwrap();
    assert_eq!(log.next_call, 301);
    assert_eq!(
        log.calls.iter().map(|c| c.call).collect::<Vec<_>>(),
        whole.calls.iter().map(|c| c.call).collect::<Vec<_>>()
    );
    assert_eq!(log.calls.first().unwrap().call, 173);
    // resolve answers exactly as it did over the whole-file log.
    for handles in [
        vec!["c300.1".to_owned(), "c1.1".into()],
        vec!["c173.2".into()],
        vec!["c172.1".into(), "c400.1".into(), "c300.9".into()],
    ] {
        assert_eq!(
            format!("{:?}", resolve(&log, &snapshot, &handles)),
            format!("{:?}", resolve(&whole, &snapshot, &handles))
        );
    }
    drop(vault);
    let vault = Vault::open(dir.path()).unwrap();
    assert_eq!(vault.log_retrieval("river", &b).unwrap(), 301);
    let header = read(&dir);
    let first = header.split(|c| *c == b'\n').next().unwrap();
    let header: Header = serde_json::from_slice(first).unwrap();
    assert!(header.next_call >= 257, "the header holds the counter");

    // A byte cap smaller than one call still keeps the newest call.
    let sizes = [10, 20, 30];
    assert_eq!(first_kept(&sizes, MAX_LOGGED_CALLS, 1), 2);
    assert_eq!(first_kept(&sizes, 2, usize::MAX), 1);
    assert_eq!(first_kept(&[], 2, 0), 0);
}

#[test]
fn a_format_1_log_is_carried_over_and_left_as_a_marker() {
    let (dir, vault, b) = notebook();
    let mut old = RetrievalLog {
        version: LOG_FORMAT,
        next_call: 40,
        calls: Vec::new(),
    };
    old.record("river", &b).unwrap();
    old.record("river delta", &b).unwrap();
    let text = old.pruned_text(MAX_LOGGED_CALLS, MAX_LOG_BYTES).unwrap();
    fs::write(dir.path().join(OLD_PATH), &text).unwrap();
    // Before any new call, resolve reads the format-1 log.
    assert_eq!(vault.retrieval_log().unwrap().next_call, 42);
    assert_eq!(vault.log_retrieval("river source", &b).unwrap(), 42);
    let log = vault.retrieval_log().unwrap();
    assert_eq!(
        log.calls.iter().map(|c| c.call).collect::<Vec<_>>(),
        [40, 41, 42]
    );
    assert_eq!(log.calls[1].query, "river delta");
    let snapshot = vault.snapshot().unwrap();
    let c40 = concise_text(&b, 40, None);
    assert!(c40.starts_with("[c40.1] "));
    assert_eq!(
        resolve(&log, &snapshot, &["c40.1".into()]).unwrap()["records"][0]["status"],
        "current"
    );
    // The old file is now a marker an earlier build refuses to write over.
    let marker: RetrievalLog =
        serde_json::from_str(&fs::read_to_string(dir.path().join(OLD_PATH)).unwrap()).unwrap();
    assert_eq!(
        (marker.version, marker.next_call, marker.calls.len()),
        (2, 42, 0)
    );
    assert!(marker.validate().is_err());
    let marker_bytes = fs::read(dir.path().join(OLD_PATH)).unwrap();
    assert_eq!(vault.log_retrieval("river", &b).unwrap(), 43);
    assert_eq!(fs::read(dir.path().join(OLD_PATH)).unwrap(), marker_bytes);
}

#[test]
fn a_damaged_or_newer_appended_log_is_never_replaced() {
    let (dir, vault, b) = notebook();
    vault.log_retrieval("river", &b).unwrap();
    vault.log_retrieval("river", &b).unwrap();
    let path = dir.path().join(PATH);
    let good = String::from_utf8(read(&dir)).unwrap();
    let mut parts: Vec<&str> = good.lines().collect();
    parts[1] = "{\"call\":1,\"query\":";
    let damaged = parts.join("\n") + "\n";
    let newer = "{\"version\":9,\"next_call\":5}\n".to_owned();
    let unordered = {
        let mut p: Vec<&str> = good.lines().collect();
        p.swap(1, 2);
        p.join("\n") + "\n"
    };
    // Full reads (resolve, compaction) check every line.
    for text in [&damaged, &newer, &unordered] {
        fs::write(&path, text).unwrap();
        assert!(vault.retrieval_log().is_err(), "{text}");
    }
    // An append reads the header and the last line only: a newer header is
    // refused and the file kept; a damaged middle line is left in place
    // (appending never rewrites it) for the next full read to report.
    fs::write(&path, &newer).unwrap();
    let Err(Error::Invalid(message)) = vault.log_retrieval("river", &b) else {
        panic!("a newer header is refused");
    };
    assert!(message.contains("format 9"));
    assert_eq!(fs::read_to_string(&path).unwrap(), newer);
    fs::write(&path, &damaged).unwrap();
    assert_eq!(vault.log_retrieval("river", &b).unwrap(), 3);
    assert!(fs::read_to_string(&path).unwrap().starts_with(&damaged));
    assert!(vault.retrieval_log().is_err());
    // A last line that does not parse is damage too: refused, unchanged.
    let bad_last = good.clone() + "{\"call\":\n";
    fs::write(&path, &bad_last).unwrap();
    assert!(vault.log_retrieval("river", &b).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), bad_last);
    // Not a regular file: refused.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(vault.log_retrieval("river", &b).is_err());
    assert!(vault.retrieval_log().is_err());
}
