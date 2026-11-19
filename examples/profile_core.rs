//! Synthetic scaling measurement, not a public retrieval-quality benchmark.
use note_lab::{Policy, RetrievalBudget, Vault};
use serde_json::json;
use std::{fs, path::PathBuf, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let count: usize = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "1000".into())
        .parse()?;
    if !(10..=10000).contains(&count) {
        return Err("Use 10–10,000 notes".into());
    }
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    if !parent.parent().is_some_and(|p| p.is_dir()) {
        return Err("Project volume missing".into());
    }
    if !parent.exists() {
        fs::create_dir(&parent)?;
    }
    let dir = tempfile::tempdir_in(parent)?;
    for i in 0..count {
        let text=format!("# Research note {i}\n\nThis is an original synthetic navigation fixture about {}. It records an observation, its source, and the next experiment to run.\n\nThe next investigation is [[Note {:05}]]. A second connection leads to [[Note {:05}]].\n\nA useful result needs reproducible evidence. Record unresolved questions before choosing the next document. Keep a bounded context and cite the paragraph supporting each claim.\n",if i%100==0 {"orchid pollination"} else {"general research"},(i+1)%count,(i+17)%count);
        fs::write(dir.path().join(format!("Note {i:05}.md")), text)?;
    }
    let v = Vault::open(dir.path())?;
    let start = Instant::now();
    let first = v.snapshot()?;
    let first_ms = start.elapsed().as_secs_f64() * 1000.0;
    let start = Instant::now();
    let snapshot = v.snapshot()?;
    let warm_ms = start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(first.graph_revision, snapshot.graph_revision);
    let start = Instant::now();
    let hits = snapshot.search("orchid pollination", 12)?;
    let search_ms = start.elapsed().as_secs_f64() * 1000.0;
    let mut policies = Vec::new();
    for p in [
        Policy::Lexical,
        Policy::GraphFixed,
        Policy::GraphAdaptive,
        Policy::GraphAdaptiveStop,
    ] {
        let start = Instant::now();
        let bundle = snapshot.build_context("orchid pollination", p, RetrievalBudget::default())?;
        policies.push(json!({"policy":p,"elapsed_ms":start.elapsed().as_secs_f64()*1000.0,"passages":bundle.evidence.len(),"context_words":bundle.state.used_context_words}));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"fixture":"synthetic-v1","notes":count,"passages":snapshot.notes.iter().map(|n|n.blocks.len()).sum::<usize>(),"edges":snapshot.connections.len(),"first_snapshot_ms":first_ms,"warm_snapshot_ms":warm_ms,"search_ms":search_ms,"search_hits":hits.len(),"policies":policies,"caveat":"Single local pass with warm OS cache and fixed policy order. Not evidence of answer quality or relative policy speedups. No model calls."})
        )?
    );
    Ok(())
}
