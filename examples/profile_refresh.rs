//! Paired local timing of full indexing versus verified unchanged reuse on identical files.
//! This measures refresh work, not UI latency, retrieval quality, or another application's speed.
use note_lab::{revision, Policy, RetrievalBudget, Vault};
use serde_json::json;
use std::{fs, path::PathBuf, time::Instant};

fn median(values: &[f64]) -> f64 {
    let mut values = values.to_vec();
    values.sort_by(f64::total_cmp);
    (values[(values.len() - 1) / 2] + values[values.len() / 2]) / 2.0
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let count: usize = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "1000".into())
        .parse()?;
    let repetitions: usize = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "6".into())
        .parse()?;
    if !(10..=10000).contains(&count) || !(2..=20).contains(&repetitions) {
        return Err("Use 10–10,000 notes and 2–20 paired repetitions".into());
    }
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    if !parent.parent().is_some_and(|p| p.is_dir()) {
        return Err("Project volume missing".into());
    }
    fs::create_dir_all(&parent)?;
    let dir = tempfile::tempdir_in(parent)?;
    let mut fixture_manifest = Vec::with_capacity(count);
    let mut bytes = 0;
    for i in 0..count {
        let text = format!("# Research note {i}\n\nThis original synthetic fixture concerns {}. Keep its observation, source, and next experiment together.\n\nContinue with [[Note {:05}]] and [[Note {:05}]]. Those notes contain related observations.\n\nUse exact source passages as evidence, retain unresolved questions, and work within a bounded context. The links are navigation aids rather than claims that an answer is correct.\n",
            if i % 100 == 0 { "orchid pollination" } else { "general research" },
            (i + 1) % count, (i + 17) % count);
        let path = format!("Note {i:05}.md");
        bytes += text.len();
        fixture_manifest.push((path.clone(), revision(&text)));
        fs::write(dir.path().join(path), text)?;
    }
    let v = Vault::open(dir.path())?;
    let start = Instant::now();
    let first = v.snapshot()?;
    let initial_ms = start.elapsed().as_secs_f64() * 1000.0;
    // Both operations are warmed before measurement; all measurements share one vault.
    assert_eq!(v.snapshot()?.graph_revision, first.graph_revision);
    assert!(v.refresh_snapshot(&first)?.is_none());
    let mut pairs = Vec::new();
    let mut full_times = Vec::new();
    let mut reuse_times = Vec::new();
    for repetition in 0..repetitions {
        let mut full_ms = 0.0;
        let mut reuse_ms = 0.0;
        let order = if repetition % 2 == 0 {
            [false, true]
        } else {
            [true, false]
        };
        for reuse in order {
            let start = Instant::now();
            if reuse {
                let changed = v.refresh_snapshot(&first)?;
                reuse_ms = start.elapsed().as_secs_f64() * 1000.0;
                assert!(changed.is_none(), "Unchanged fixture unexpectedly rebuilt");
            } else {
                let rebuilt = v.snapshot()?;
                full_ms = start.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(rebuilt.graph_revision, first.graph_revision);
                // Destruction of the complete returned snapshot is outside the timed interval.
                drop(rebuilt);
            }
        }
        full_times.push(full_ms);
        reuse_times.push(reuse_ms);
        pairs.push(json!({"repetition":repetition + 1,"first":if order[0] {"reuse"} else {"full"},"full_ms":full_ms,"reuse_ms":reuse_ms}));
    }
    // A changed note must rebuild and match a fresh full index, including retrieval output.
    let changed_path = dir.path().join("Note 00000.md");
    let mut text = fs::read_to_string(&changed_path)?;
    text.push_str("\nA newly recorded orchid observation links to [[Note 00002]].\n");
    fs::write(changed_path, text)?;
    let start = Instant::now();
    let changed = v.refresh_snapshot(&first)?.ok_or("Missed a changed note")?;
    let changed_refresh_ms = start.elapsed().as_secs_f64() * 1000.0;
    let full = v.snapshot()?;
    assert_eq!(changed.graph_revision, full.graph_revision);
    assert_ne!(first.graph_revision, changed.graph_revision);
    let query = "orchid pollination";
    assert_eq!(
        serde_json::to_value(changed.build_context(
            query,
            Policy::GraphFixed,
            RetrievalBudget::default()
        )?)?,
        serde_json::to_value(full.build_context(
            query,
            Policy::GraphFixed,
            RetrievalBudget::default()
        )?)?
    );
    assert!(v.refresh_snapshot(&changed)?.is_none());
    let full_median = median(&full_times);
    let reuse_median = median(&reuse_times);
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "fixture":"refresh-synthetic-v1","notes":count,"markdown_bytes":bytes,
            "fixture_manifest_sha256":revision(&serde_json::to_string(&fixture_manifest)?),
            "passages":first.notes.iter().map(|n|n.blocks.len()).sum::<usize>(),
            "edges":first.connections.len(),"initial_snapshot_ms":initial_ms,
            "paired_repetitions":repetitions,"pairs":pairs,
            "full_median_ms":full_median,"reuse_median_ms":reuse_median,
            "median_reduction_percent":100.0 * (1.0 - reuse_median / full_median),
            "changed_note_refresh_ms":changed_refresh_ms,
            "changed_retrieval_matches_full_rebuild":true,
            "scope":"Release binary; same generated notebook, warmed filesystem cache, alternating order. Full contents read in both paths. Whole-index destruction excluded from full timing. Changed input still rebuilds the whole index. Local refresh cost only, not UI responsiveness, answer quality, or superiority over another app."
        }))?
    );
    Ok(())
}
