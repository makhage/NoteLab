//! The graph's search filter and colour groups. Query results are computed
//! once per notebook revision and query text, over one cached search corpus,
//! and kept until either changes: drawing a frame never runs a query. Each
//! query reads every note at most once (membership only, no ranking), on
//! several threads for large notebooks, within the search pattern budget.
use super::GraphData;
use crate::graph_preferences::{GraphGroup, GroupColor};
use crate::query::{self, Corpus, Limits, Matched, Query};
use crate::Snapshot;
use eframe::egui::Color32;
use std::{collections::HashMap, sync::Arc};

/// Results kept for queries no longer in use, at most.
const MAX_CACHED: usize = 32;

/// What one filter or group query keeps.
#[derive(Clone, Debug)]
pub(super) enum Outcome {
    /// Nothing typed: no filter, no colour.
    Empty,
    Kept(Arc<Matched>),
    /// The query could not be read or run; it is not applied.
    Invalid(String),
}
impl Outcome {
    pub(super) fn kept(&self) -> Option<&Matched> {
        match self {
            Outcome::Kept(m) => Some(m),
            _ => None,
        }
    }
}

/// Query results for one notebook revision, over a corpus synced only when
/// a query actually runs.
#[derive(Default)]
pub(super) struct QueryCache {
    corpus: Corpus,
    synced: bool,
    revision: String,
    notes: usize,
    results: HashMap<String, Outcome>,
    /// Queries run so far; tests check that frames alone run none.
    pub(super) runs: usize,
}
impl QueryCache {
    pub(super) fn evaluate(&mut self, s: &Snapshot, source: &str) -> Outcome {
        if self.revision != s.graph_revision || self.notes != s.notes.len() {
            self.revision.clone_from(&s.graph_revision);
            self.notes = s.notes.len();
            self.results.clear();
            self.synced = false;
        }
        if source.trim().is_empty() {
            return Outcome::Empty;
        }
        if let Some(found) = self.results.get(source) {
            return found.clone();
        }
        self.runs += 1;
        let outcome = match Query::parse(source) {
            Err(e) => Outcome::Invalid(match e.column {
                Some(c) => format!("Character {c}: {}", e.message),
                None => e.message,
            }),
            Ok(q) => {
                if !self.synced {
                    // Only notes whose text or path changed are folded again.
                    self.corpus.sync(&s.notes);
                    self.synced = true;
                }
                match query::matching(&q, &s.notes, &self.corpus, &Limits::default()) {
                    Ok(m) => Outcome::Kept(Arc::new(m)),
                    Err(e) => Outcome::Invalid(e.message),
                }
            }
        };
        if self.results.len() >= MAX_CACHED {
            self.results.clear();
        }
        self.results.insert(source.to_owned(), outcome.clone());
        outcome
    }
    /// Forget results of queries no longer in use.
    pub(super) fn retain(&mut self, used: &[&str]) {
        self.results.retain(|k, _| used.contains(&k.as_str()));
    }
}

/// One group in the legend.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LegendRow {
    pub query: String,
    pub color: GroupColor,
    /// Displayed notes this group colours (earlier groups win).
    pub count: usize,
    /// Why the group colours nothing, or reads only part of the notebook.
    pub problem: Option<String>,
}

/// Group colours for the displayed nodes, for one data generation and one
/// list of groups.
#[derive(Default)]
pub(super) struct GroupState {
    pub key: Option<(u64, Vec<GraphGroup>)>,
    /// Per displayed node: its group's colour.
    pub colors: Vec<Option<GroupColor>>,
    /// Graph navigation slice: per displayed node, its group's position.
    pub index: Vec<Option<u8>>,
    pub legend: Vec<LegendRow>,
}

/// Colour each displayed note by the first group whose query keeps it.
pub(super) fn assign(
    cache: &mut QueryCache,
    s: &Snapshot,
    data: &GraphData,
    groups: &[GraphGroup],
    generation: u64,
) -> GroupState {
    let mut per_note: Vec<Option<usize>> = vec![None; s.notes.len()];
    let mut legend = Vec::with_capacity(groups.len());
    for (k, group) in groups.iter().enumerate() {
        let problem = match cache.evaluate(s, &group.query) {
            Outcome::Empty => None,
            Outcome::Invalid(e) => Some(e),
            Outcome::Kept(m) => {
                for (slot, kept) in per_note.iter_mut().zip(&m.notes) {
                    if *kept && slot.is_none() {
                        *slot = Some(k);
                    }
                }
                m.stopped_early
                    .then(|| "Stopped early: some notes were not read".to_owned())
            }
        };
        legend.push(LegendRow {
            query: group.query.trim().to_owned(),
            color: group.color,
            count: 0,
            problem,
        });
    }
    let index: Vec<Option<u8>> = data
        .nodes
        .iter()
        .map(|n| {
            let k = n.note.and_then(|i| per_note.get(i).copied().flatten())?;
            legend[k].count += 1;
            Some(k as u8)
        })
        .collect();
    let colors = index
        .iter()
        .map(|k| k.map(|k| groups[k as usize].color))
        .collect();
    GroupState {
        key: Some((generation, groups.to_vec())),
        colors,
        index,
        legend,
    }
}

/// A preset group colour, lifted on dark paper.
pub(super) fn group_color(color: GroupColor) -> Color32 {
    let (light, dark) = match color {
        GroupColor::Red => ((196, 72, 66), (232, 112, 104)),
        GroupColor::Orange => ((206, 118, 44), (236, 154, 84)),
        GroupColor::Yellow => ((196, 156, 36), (228, 196, 84)),
        GroupColor::Green => ((70, 146, 84), (112, 196, 124)),
        GroupColor::Teal => ((30, 134, 136), (76, 190, 188)),
        GroupColor::Blue => ((58, 108, 206), (110, 156, 240)),
        GroupColor::Purple => ((128, 86, 192), (172, 136, 232)),
        GroupColor::Pink => ((200, 78, 148), (236, 128, 186)),
    };
    super::super::theme::pick(light, dark)
}
/// Attachment marks: a warm paper-brown, apart from folder and group tones.
pub(super) fn file_color() -> Color32 {
    super::super::theme::pick((150, 122, 84), (196, 170, 128))
}

#[cfg(test)]
mod tests {
    use super::super::Projection;
    use super::*;
    use crate::graph::Note;

    fn snapshot() -> Snapshot {
        Snapshot::new(vec![
            Note::new(
                "w1".into(),
                "Work/One.md".into(),
                "# One\n\n#work [[Two]]".into(),
            ),
            Note::new(
                "w2".into(),
                "Work/Two.md".into(),
                "# Two\n\n#work/deep".into(),
            ),
            Note::new(
                "h1".into(),
                "Home/Three.md".into(),
                "# Three\n\n#home apple".into(),
            ),
            Note::new(
                "h2".into(),
                "Home/Four.md".into(),
                "# Four\n\napple pie".into(),
            ),
        ])
    }
    fn group(query: &str, color: GroupColor) -> GraphGroup {
        GraphGroup {
            query: query.into(),
            color,
        }
    }
    fn titles(data: &GraphData) -> Vec<&str> {
        data.nodes.iter().map(|n| n.title.as_str()).collect()
    }

    #[test]
    fn the_filter_keeps_matching_notes_and_only_the_links_between_them() {
        let s = snapshot();
        let mut cache = QueryCache::default();
        let project = |outcome: &Outcome| {
            GraphData::project(
                &s,
                &Projection {
                    keep: outcome.kept().map(|m| m.notes.as_slice()),
                    ..Projection::default()
                },
            )
        };
        let all = project(&cache.evaluate(&s, "  "));
        assert_eq!(all.nodes.len(), 4);
        let work = project(&cache.evaluate(&s, "tag:#work"));
        assert_eq!(titles(&work), vec!["One", "Two"]);
        assert_eq!(
            work.nodes
                .iter()
                .map(|n| n.path.as_str())
                .collect::<Vec<_>>(),
            vec!["Work/One.md", "Work/Two.md"]
        );
        assert_eq!(
            work.edges,
            vec![(0, 1)],
            "the link between two kept notes stays"
        );
        let apple = project(&cache.evaluate(&s, "apple -tag:#home"));
        assert_eq!(titles(&apple), vec!["Four"]);
        assert!(apple.edges.is_empty());
        // An unreadable query is reported and not applied.
        let invalid = cache.evaluate(&s, "\"open");
        assert!(matches!(invalid, Outcome::Invalid(_)));
        assert_eq!(project(&invalid).nodes.len(), 4);
    }

    #[test]
    fn groups_colour_by_the_first_matching_rule_and_results_are_cached() {
        let s = snapshot();
        let data = GraphData::project(&s, &Projection::default());
        let mut cache = QueryCache::default();
        let groups = vec![
            group("apple", GroupColor::Green),
            group("tag:#home OR tag:#work", GroupColor::Blue),
            group("(", GroupColor::Red),
            group("", GroupColor::Pink),
        ];
        let state = assign(&mut cache, &s, &data, &groups, 7);
        // Paths sort Home/Four, Home/Three, Work/One, Work/Two.
        assert_eq!(
            state.colors,
            vec![
                Some(GroupColor::Green),
                Some(GroupColor::Green),
                Some(GroupColor::Blue),
                Some(GroupColor::Blue),
            ]
        );
        let counts: Vec<_> = state.legend.iter().map(|r| r.count).collect();
        assert_eq!(counts, vec![2, 2, 0, 0]);
        assert!(state.legend[2].problem.is_some());
        assert!(state.legend[3].problem.is_none());
        assert_eq!(state.key, Some((7, groups.clone())));
        assert_eq!(cache.runs, 3, "an empty group runs nothing");
        // Reordering reuses every result; only the order decides colours.
        let reordered = vec![groups[1].clone(), groups[0].clone()];
        let again = assign(&mut cache, &s, &data, &reordered, 8);
        assert_eq!(cache.runs, 3);
        assert_eq!(
            again.colors,
            vec![
                Some(GroupColor::Green),
                Some(GroupColor::Blue),
                Some(GroupColor::Blue),
                Some(GroupColor::Blue),
            ],
            "Three is tagged, so the tag group now wins; Four has no tag"
        );
        // A new revision runs queries again.
        let changed = Snapshot::new(vec![Note::new("x".into(), "X.md".into(), "apple".into())]);
        cache.evaluate(&changed, "apple");
        assert_eq!(cache.runs, 4);
        cache.retain(&["apple"]);
        cache.evaluate(&changed, "apple");
        assert_eq!(cache.runs, 4);
    }
}
