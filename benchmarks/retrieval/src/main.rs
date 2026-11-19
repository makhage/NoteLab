use note_lab_retrieval_bench::{Case, Config, Index, POLICIES};
use serde_json::json;
use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 || args[1] != "run" {
        return Err("Usage: note-lab-retrieval-bench run INPUT.jsonl NEW_RESULTS_DIRECTORY".into());
    }
    let input = File::open(&args[2])?;
    let mut cases = Vec::new();
    let mut seen = BTreeSet::new();
    for (i, line) in BufReader::new(input).lines().enumerate() {
        let c: Case =
            serde_json::from_str(&line?).map_err(|e| format!("input line {}: {e}", i + 1))?;
        c.validate()
            .map_err(|e| format!("input line {}: {e}", i + 1))?;
        if !seen.insert(c.case_id.clone()) {
            return Err("duplicate case id".into());
        }
        cases.push(c);
    }
    if cases.is_empty() {
        return Err("input has no cases".into());
    }
    let config = Config::default();
    config.validate()?;
    // Fail rather than overwrite an existing run; the directory contains only new artifacts.
    std::fs::create_dir(&args[3])?;
    let root = std::path::Path::new(&args[3]);
    let new_file = |name: &str| {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join(name))
    };
    let mut traces = BufWriter::new(new_file("traces.jsonl")?);
    let mut graphs = BufWriter::new(new_file("graphs.jsonl")?);
    let started = Instant::now();
    let mut index_us = 0u128;
    for c in &cases {
        let clock = Instant::now();
        let index = Index::build(c);
        index_us += clock.elapsed().as_micros();
        serde_json::to_writer(
            &mut graphs,
            &json!({"case_id":c.case_id,"edges":index.edges()}),
        )?;
        writeln!(graphs)?;
        for policy in POLICIES {
            let trace = note_lab_retrieval_bench::retrieve(c, &index, policy, &config);
            serde_json::to_writer(&mut traces, &trace)?;
            writeln!(traces)?;
        }
    }
    traces.flush()?;
    graphs.flush()?;
    traces.get_ref().sync_all()?;
    graphs.get_ref().sync_all()?;
    let manifest = json!({
        "schema_version":1,"benchmark":"musique_full_per_example_retrieval",
        "status":"retrieval_complete_pending_evaluation",
        "case_count":cases.len(),"config":config,"policies":POLICIES,
        "index_build_us":index_us,"run_elapsed_us":started.elapsed().as_micros(),
        "created_unix_seconds":SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
        "model":null,"answer_accuracy":null,"answerability_accuracy":null,
        "llm_token_counts":null,
        "context_unit":"whitespace-delimited words (titles and full passages)",
        "graph":"directed exact normalized title mentions; unique target titles; not semantic claims",
        "ppr":{"seeds":"raw BM25","damping":0.85,"max_iterations":64,"l1_tolerance":1e-10,"scope":"nodes within max_graph_hops of positive seeds","ranking":".75 normalized BM25 + .25 max-normalized PPR","evidence_access":"preindexed graph, not observed-edge-only","reproduction":"PPR component experiment, not HippoRAG 2"},
        "input_path":std::fs::canonicalize(&args[2])?.display().to_string()
    });
    let mut f = new_file("run.json")?;
    serde_json::to_writer_pretty(&mut f, &manifest)?;
    f.sync_all()?;
    println!(
        "Completed {} cases × {} policies in {} ms; retrieval-only, no model calls.",
        cases.len(),
        POLICIES.len(),
        started.elapsed().as_millis()
    );
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
