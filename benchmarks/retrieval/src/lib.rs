//! Experimental read-only retrieval. No model calls or gold labels in this module.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub id: String,
    pub title: String,
    pub text: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub case_id: String,
    pub question: String,
    pub documents: Vec<Document>,
}
impl Case {
    pub fn validate(&self) -> Result<(), String> {
        if self.case_id.is_empty() || self.question.trim().is_empty() || self.documents.is_empty() {
            return Err("empty case id, question or document set".into());
        }
        let mut ids = BTreeSet::new();
        for d in &self.documents {
            if d.id.is_empty() || !ids.insert(&d.id) {
                return Err("empty or duplicate document id".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    Lexical,
    GraphFixed,
    GraphAdaptive,
    GraphAdaptiveStop,
    GraphPpr,
}
pub const POLICIES: [Policy; 5] = [
    Policy::Lexical,
    Policy::GraphFixed,
    Policy::GraphAdaptive,
    Policy::GraphAdaptiveStop,
    Policy::GraphPpr,
];
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub max_reads: usize,
    pub max_context_words: usize,
    pub max_graph_hops: usize,
    pub min_reads_before_stop: usize,
    pub stop_threshold: f64,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            max_reads: 6,
            max_context_words: 1800,
            max_graph_hops: 2,
            min_reads_before_stop: 2,
            stop_threshold: 0.18,
        }
    }
}
impl Config {
    pub fn validate(&self) -> Result<(), String> {
        if self.max_reads == 0
            || self.max_context_words == 0
            || !self.stop_threshold.is_finite()
            || self.stop_threshold < 0.0
            || self.min_reads_before_stop > self.max_reads
            || self.max_graph_hops > 3
        {
            return Err("invalid budget or stopping configuration".into());
        }
        Ok(())
    }
}

fn terms(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase())
        .collect()
}
fn query_terms(text: &str) -> BTreeSet<String> {
    const STOP: &[&str] = &[
        "a", "an", "the", "is", "are", "was", "were", "be", "been", "being", "of", "in", "on",
        "at", "to", "for", "from", "by", "with", "and", "or", "as", "that", "this", "it", "its",
        "their", "his", "her", "which", "what", "who", "whom", "whose", "when", "where", "how",
        "why", "did", "does", "do", "has", "have", "had",
    ];
    terms(text)
        .into_iter()
        .filter(|s| !STOP.contains(&s.as_str()))
        .collect()
}
pub fn context_words(d: &Document) -> usize {
    d.title.split_whitespace().count() + d.text.split_whitespace().count()
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Edge {
    pub source: String,
    pub target: String,
    pub relation: String,
    pub evidence_token_start: usize,
    pub evidence_token_end: usize,
}
pub struct Index {
    docs: Vec<Document>,
    term_counts: Vec<BTreeMap<String, usize>>,
    df: BTreeMap<String, usize>,
    lengths: Vec<usize>,
    average_length: f64,
    outgoing: Vec<Vec<(usize, Edge)>>,
}
impl Index {
    pub fn build(case: &Case) -> Self {
        // Stable ID ordering removes dependence on input document ordering.
        let mut docs = case.documents.clone();
        docs.sort_by(|a, b| a.id.cmp(&b.id));
        let mut df = BTreeMap::new();
        let mut term_counts = Vec::new();
        let mut lengths = Vec::new();
        for d in &docs {
            let mut counts = BTreeMap::new();
            // A title occurs once in the source; no gold-dependent weighting.
            for t in terms(&format!("{} {}", d.title, d.text)) {
                *counts.entry(t).or_insert(0) += 1;
            }
            for t in counts.keys() {
                *df.entry(t.clone()).or_insert(0) += 1;
            }
            lengths.push(counts.values().sum::<usize>());
            term_counts.push(counts);
        }
        let average_length =
            (lengths.iter().sum::<usize>() as f64 / docs.len().max(1) as f64).max(1.0);
        let titles: Vec<Vec<String>> = docs.iter().map(|d| terms(&d.title)).collect();
        let mut outgoing = vec![vec![]; docs.len()];
        for (i, d) in docs.iter().enumerate() {
            let body = terms(&d.text);
            for (j, title) in titles.iter().enumerate() {
                if i == j
                    || title.is_empty()
                    || (title.len() == 1 && title[0].chars().count() < 5)
                    || titles.iter().filter(|t| *t == title).count() != 1
                {
                    continue;
                }
                if let Some(start) = body
                    .windows(title.len())
                    .position(|w| w == title.as_slice())
                {
                    outgoing[i].push((
                        j,
                        Edge {
                            source: d.id.clone(),
                            target: docs[j].id.clone(),
                            relation: "mentions_title".into(),
                            evidence_token_start: start,
                            evidence_token_end: start + title.len(),
                        },
                    ));
                }
            }
        }
        Self {
            docs,
            term_counts,
            df,
            lengths,
            average_length,
            outgoing,
        }
    }
    pub fn edges(&self) -> Vec<Edge> {
        self.outgoing
            .iter()
            .flat_map(|xs| xs.iter().map(|(_, e)| e.clone()))
            .collect()
    }
    fn bm25(&self, q: &BTreeSet<String>) -> Vec<f64> {
        let n = self.docs.len() as f64;
        self.term_counts
            .iter()
            .enumerate()
            .map(|(i, counts)| {
                q.iter()
                    .map(|t| {
                        let tf = *counts.get(t).unwrap_or(&0) as f64;
                        let df = *self.df.get(t).unwrap_or(&0) as f64;
                        let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
                        idf * tf * 2.2
                            / (tf
                                + 1.2
                                    * (0.25 + 0.75 * self.lengths[i] as f64 / self.average_length))
                    })
                    .sum()
            })
            .collect()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EvidenceState {
    pub selected: Vec<String>,
    pub covered_query_terms: BTreeSet<String>,
    pub unresolved_query_terms: BTreeSet<String>,
    pub context_words: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Step {
    pub ordinal: usize,
    pub document_id: String,
    pub score: f64,
    pub lexical_score: f64,
    pub graph_bonus: f64,
    pub new_query_terms: Vec<String>,
    pub via: Option<Edge>,
    pub state: EvidenceState,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Trace {
    pub schema_version: u32,
    pub case_id: String,
    pub policy: Policy,
    pub config: Config,
    pub selected: Vec<String>,
    pub steps: Vec<Step>,
    pub stop_reason: String,
    pub best_remaining_score: Option<f64>,
    pub context_words: usize,
    pub context_bytes: usize,
    pub graph_edges: usize,
    pub policy_us: u128,
    pub answer: Option<String>,
    pub predicted_answerable: Option<bool>,
    pub graph_diffusion: Option<note_lab::graph_algorithms::Diffusion>,
}

pub fn retrieve(case: &Case, index: &Index, policy: Policy, config: &Config) -> Trace {
    let started = Instant::now();
    let q = query_terms(&case.question);
    let raw = index.bm25(&q);
    let maximum = raw.iter().copied().fold(0.0_f64, f64::max);
    let normalized: Vec<f64> = raw
        .iter()
        .map(|s| if maximum > 0.0 { s / maximum } else { 0.0 })
        .collect();
    let diffusion = if policy == Policy::GraphPpr {
        let edges = index.outgoing.iter().enumerate().flat_map(|(i,ns)| ns.iter().map(move |(j,_)|(i,*j)));
        let topology = note_lab::graph_algorithms::Topology::directed(index.docs.len(),edges).expect("validated index endpoints");
        Some(topology.personalized_pagerank(&raw, config.max_graph_hops).expect("validated budget and BM25 seeds"))
    } else { None };
    let ppr_max = diffusion.as_ref().map(|d| d.scores.iter().copied().fold(0.0_f64,f64::max)).unwrap_or(0.0);
    let mut selected_indices: Vec<usize> = Vec::new();
    let mut depths: BTreeMap<usize, usize> = BTreeMap::new();
    let mut state = EvidenceState {
        selected: vec![],
        covered_query_terms: BTreeSet::new(),
        unresolved_query_terms: q.clone(),
        context_words: 0,
    };
    let mut steps = Vec::new();
    let mut context_bytes = 0;
    let mut best_remaining_score = None;
    let reason = loop {
        if steps.len() >= config.max_reads {
            break "read_budget";
        }
        let mut candidates = Vec::new();
        let mut has_unread = false;
        let mut has_signal = false;
        for (i, doc) in index.docs.iter().enumerate() {
            if selected_indices.contains(&i) {
                continue;
            }
            has_unread = true;
            let mut graph_bonus = 0.0_f64;
            let mut via = None;
            let mut depth = 0;
            if policy == Policy::GraphPpr {
                graph_bonus = if ppr_max > 0.0 { diffusion.as_ref().unwrap().scores[i]/ppr_max } else { 0.0 };
            } else if policy != Policy::Lexical {
                for &src in &selected_indices {
                    let next_depth = depths[&src] + 1;
                    if next_depth > config.max_graph_hops {
                        continue;
                    }
                    if let Some((_, edge)) =
                        index.outgoing[src].iter().find(|(target, _)| *target == i)
                    {
                        let bonus = 1.0 / next_depth as f64;
                        if bonus > graph_bonus {
                            graph_bonus = bonus;
                            via = Some(edge.clone());
                            depth = next_depth;
                        }
                    }
                }
            }
            let new_terms: Vec<String> = state
                .unresolved_query_terms
                .iter()
                .filter(|t| index.term_counts[i].contains_key(*t))
                .cloned()
                .collect();
            let novelty = new_terms.len() as f64 / q.len().max(1) as f64;
            let score = match policy {
                Policy::Lexical => normalized[i],
                Policy::GraphFixed | Policy::GraphPpr => 0.75 * normalized[i] + 0.25 * graph_bonus,
                _ => 0.60 * normalized[i] + 0.25 * graph_bonus + 0.15 * novelty,
            };
            if score <= 0.0 {
                continue;
            }
            has_signal = true;
            if state.context_words + context_words(doc) > config.max_context_words {
                continue;
            }
            candidates.push((i, score, graph_bonus, new_terms, via, depth));
        }
        candidates.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| index.docs[a.0].id.cmp(&index.docs[b.0].id))
        });
        let Some((i, score, graph_bonus, new_terms, via, depth)) = candidates.into_iter().next()
        else {
            break if !has_unread {
                "corpus_exhausted"
            } else if has_signal {
                "context_budget"
            } else {
                "no_signal"
            };
        };
        best_remaining_score = Some(score);
        // This threshold is an uncalibrated retrieval signal, never an answer confidence.
        if policy == Policy::GraphAdaptiveStop
            && steps.len() >= config.min_reads_before_stop
            && score < config.stop_threshold
        {
            break "low_marginal_signal";
        }
        let doc = &index.docs[i];
        selected_indices.push(i);
        depths.insert(i, depth);
        state.selected.push(doc.id.clone());
        state.context_words += context_words(doc);
        context_bytes += doc.title.len() + doc.text.len();
        // All policies record the same observations; only adaptive ones use coverage for action ranking.
        for t in q.iter().filter(|t| index.term_counts[i].contains_key(*t)) {
            state.covered_query_terms.insert(t.clone());
            state.unresolved_query_terms.remove(t);
        }
        steps.push(Step {
            ordinal: steps.len() + 1,
            document_id: doc.id.clone(),
            score,
            lexical_score: normalized[i],
            graph_bonus,
            new_query_terms: new_terms,
            via,
            state: state.clone(),
        });
        best_remaining_score = None;
    };
    Trace {
        schema_version: 1,
        case_id: case.case_id.clone(),
        policy,
        config: config.clone(),
        selected: state.selected,
        steps,
        stop_reason: reason.into(),
        best_remaining_score,
        context_words: state.context_words,
        context_bytes,
        graph_edges: index.outgoing.iter().map(Vec::len).sum(),
        policy_us: started.elapsed().as_micros(),
        answer: None,
        predicted_answerable: None,
        graph_diffusion: diffusion,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn case() -> Case {
        Case {
            case_id: "c1".into(),
            question: "Where was the founder of Aurora Works born?".into(),
            documents: vec![
                Document {
                    id: "a".into(),
                    title: "Aurora Works".into(),
                    text: "Aurora Works was founded by Mara Vale.".into(),
                },
                Document {
                    id: "b".into(),
                    title: "Mara Vale".into(),
                    text: "Mara Vale was born in Cobalt City.".into(),
                },
                Document {
                    id: "c".into(),
                    title: "Other Works".into(),
                    text: "Works of art in museums.".into(),
                },
            ],
        }
    }
    #[test]
    fn forbids_gold_fields() {
        let mut v = serde_json::to_value(case()).unwrap();
        v["answerable"] = serde_json::json!(true);
        assert!(serde_json::from_value::<Case>(v).is_err());
        let mut v = serde_json::to_value(case()).unwrap();
        v["documents"][0]["is_supporting"] = serde_json::json!(true);
        assert!(serde_json::from_value::<Case>(v).is_err());
    }
    #[test]
    fn edges_have_actual_mentions_and_duplicate_titles_are_ambiguous() {
        let mut c = case();
        let idx = Index::build(&c);
        assert_eq!(idx.edges().len(), 1);
        assert_eq!(idx.edges()[0].target, "b");
        c.documents.push(Document {
            id: "d".into(),
            title: "Mara Vale".into(),
            text: "A different person.".into(),
        });
        assert!(Index::build(&c).edges().is_empty());
    }
    #[test]
    fn budgets_and_no_duplicate_reads() {
        let c = case();
        let idx = Index::build(&c);
        for p in POLICIES {
            let config = Config {
                max_reads: 2,
                max_context_words: 20,
                ..Config::default()
            };
            let t = retrieve(&c, &idx, p, &config);
            assert!(t.steps.len() <= 2 && t.context_words <= 20);
            assert_eq!(
                t.selected.len(),
                t.selected.iter().collect::<BTreeSet<_>>().len()
            );
            assert!(t.answer.is_none() && t.predicted_answerable.is_none());
        }
    }
    #[test]
    fn document_permutation_does_not_change_selection() {
        let c = case();
        let mut permuted = c.clone();
        permuted.documents.reverse();
        for p in POLICIES {
            let a = retrieve(&c, &Index::build(&c), p, &Config::default());
            let b = retrieve(&permuted, &Index::build(&permuted), p, &Config::default());
            assert_eq!(a.selected, b.selected);
        }
    }
    #[test]
    fn empty_retrieval_is_not_a_claim_of_unanswerability() {
        let mut c = case();
        c.question = "xylophone".into();
        let t = retrieve(
            &c,
            &Index::build(&c),
            Policy::GraphAdaptiveStop,
            &Config::default(),
        );
        assert!(t.selected.is_empty());
        assert_eq!(t.stop_reason, "no_signal");
        assert_eq!(t.predicted_answerable, None);
    }
    #[test]
    fn stop_policy_and_zero_threshold_control() {
        let c = case();
        let idx = Index::build(&c);
        let cfg = Config {
            stop_threshold: 0.0,
            ..Config::default()
        };
        let a = retrieve(&c, &idx, Policy::GraphAdaptive, &cfg);
        let b = retrieve(&c, &idx, Policy::GraphAdaptiveStop, &cfg);
        assert_eq!(a.selected, b.selected);
        let cfg = Config {
            stop_threshold: 2.0,
            min_reads_before_stop: 1,
            ..Config::default()
        };
        let t = retrieve(&c, &idx, Policy::GraphAdaptiveStop, &cfg);
        assert_eq!(t.selected.len(), 1);
        assert_eq!(t.stop_reason, "low_marginal_signal");
    }
    #[test]
    fn unicode_and_observed_frontier() {
        let c = Case {
            case_id: "unicode".into(),
            question: "café project".into(),
            documents: vec![
                Document {
                    id: "a".into(),
                    title: "Café Project".into(),
                    text: "See 東京 Research.".into(),
                },
                Document {
                    id: "b".into(),
                    title: "東京 Research".into(),
                    text: "Detailed source.".into(),
                },
            ],
        };
        let idx = Index::build(&c);
        let t = retrieve(&c, &idx, Policy::GraphFixed, &Config::default());
        assert_eq!(t.selected, vec!["a", "b"]);
        assert!(t.steps[1].via.is_some());
        assert!(t.steps[0].via.is_none());
        let cfg = Config {
            max_graph_hops: 0,
            ..Config::default()
        };
        assert_eq!(
            retrieve(&c, &idx, Policy::GraphFixed, &cfg).selected,
            vec!["a"]
        );
    }
    #[test]
    fn oversize_document_is_not_partially_counted() {
        let c = case();
        let cfg = Config {
            max_context_words: 1,
            ..Config::default()
        };
        let t = retrieve(&c, &Index::build(&c), Policy::Lexical, &cfg);
        assert_eq!(t.stop_reason, "context_budget");
        assert_eq!(t.context_words, 0);
    }
    #[test]
    fn evidence_state_roundtrips() {
        let c = case();
        let t = retrieve(
            &c,
            &Index::build(&c),
            Policy::GraphAdaptive,
            &Config::default(),
        );
        let text = serde_json::to_string(&t).unwrap();
        let restored: Trace = serde_json::from_str(&text).unwrap();
        assert_eq!(restored.steps.last().unwrap().state.selected, t.selected);
    }
}
