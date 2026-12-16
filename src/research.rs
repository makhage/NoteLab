//! DRIFT-inspired, agent-driven broad-to-local navigation. Extractive primers, no hidden LLM calls.
//! A host agent supplies follow-up questions. This is not a full DRIFT reproduction or answer scorer.
use crate::{
    graph_algorithms::Topology, retrieval::Citation, revision, Error, Policy, Result,
    RetrievalBudget, Snapshot,
};
#[cfg(feature = "mcp")]
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize)]
pub struct Community {
    pub id: String,
    pub level: usize,
    pub parent_id: Option<String>,
    pub note_count: usize,
    pub representative_titles: Vec<String>,
    /// Modularity groups are structural, not validated semantic themes.
    pub basis: String,
    #[serde(skip)]
    pub members: BTreeSet<String>,
}
impl Snapshot {
    pub fn communities(&self) -> Result<Vec<Community>> {
        let positions: BTreeMap<_, _> = self
            .notes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();
        let edges = self.connections.iter().filter_map(|c| {
            Some((
                *positions.get(c.source_id.as_str())?,
                *positions.get(c.target_id.as_deref()?)?,
            ))
        });
        let topology = Topology::directed(self.notes.len(), edges)?;
        let levels = topology.community_levels();
        let mut communities = Vec::new();
        let mut degree = vec![0; self.notes.len()];
        for (i, ns) in topology.outgoing.iter().enumerate() {
            degree[i] += ns.len();
            for &j in ns {
                degree[j] += 1;
            }
        }
        for (level, groups) in levels.iter().enumerate() {
            for group in groups {
                let members: BTreeSet<_> =
                    group.iter().map(|i| self.notes[*i].id.clone()).collect();
                let id = revision(&format!(
                    "community-v1:{level}:{}",
                    members.iter().cloned().collect::<Vec<_>>().join(",")
                ));
                let mut representatives = group.clone();
                representatives.sort_by(|a, b| {
                    degree[*b]
                        .cmp(&degree[*a])
                        .then(self.notes[*a].path.cmp(&self.notes[*b].path))
                });
                let representative_titles = representatives
                    .iter()
                    .take(3)
                    .map(|i| self.notes[*i].title.clone())
                    .collect();
                communities.push(Community {
                    id,
                    level,
                    parent_id: None,
                    note_count: members.len(),
                    representative_titles,
                    basis: "bounded_louvain_on_undirected_explicit_links".into(),
                    members,
                });
            }
        }
        for i in 0..communities.len() {
            let next = communities[i].level + 1;
            let first = communities[i].members.first().expect("nonempty community");
            let parent = communities
                .iter()
                .find(|c| c.level == next && c.members.contains(first))
                .map(|c| c.id.clone());
            communities[i].parent_id = parent;
        }
        Ok(communities)
    }
    /// Ranked coarsest-level communities by maximum member-passage BM25; zero-signal ties use size.
    pub fn community_overview(
        &self,
        query: &str,
        limit: usize,
        parent: Option<&str>,
    ) -> Result<Vec<Community>> {
        if !(1..=20).contains(&limit) {
            return Err(Error::Invalid("Community limit must be 1–20".into()));
        }
        let all = self.communities()?;
        if let Some(parent) = parent {
            if !all.iter().any(|c| c.id == parent) {
                return Err(Error::Missing(parent.into()));
            }
        }
        let mut scores = BTreeMap::<&str, f64>::new();
        for (n, _, score) in self.ranked_passages(query)? {
            scores
                .entry(n.id.as_str())
                .and_modify(|s| *s = s.max(score))
                .or_insert(score);
        }
        let mut candidates: Vec<_> = all
            .into_iter()
            .filter(|c| c.parent_id.as_deref() == parent)
            .collect();
        let score = |c: &Community| {
            c.members
                .iter()
                .filter_map(|id| scores.get(id.as_str()))
                .copied()
                .fold(0.0_f64, f64::max)
        };
        candidates.sort_by(|a, b| {
            score(b)
                .total_cmp(&score(a))
                .then(b.note_count.cmp(&a.note_count))
                .then(a.id.cmp(&b.id))
        });
        candidates.truncate(limit);
        Ok(candidates)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ResearchBudget {
    pub max_follow_ups: usize,
    pub max_passages: usize,
    pub max_context_words: usize,
    pub max_graph_hops: usize,
}
impl Default for ResearchBudget {
    fn default() -> Self {
        Self {
            max_follow_ups: 6,
            max_passages: 12,
            max_context_words: 2400,
            max_graph_hops: 2,
        }
    }
}
impl ResearchBudget {
    fn validate(&self) -> Result<()> {
        if !(1..=12).contains(&self.max_follow_ups)
            || !(1..=40).contains(&self.max_passages)
            || !(1..=6000).contains(&self.max_context_words)
            || self.max_graph_hops > 3
        {
            return Err(Error::Invalid("Research limits: 1–12 follow-ups, 1–40 passages, 1–6000 unique source words, 0–3 hops".into()));
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct ResearchEvidence {
    pub citation: Citation,
    pub granularity: String,
    pub text: String,
    pub community_id: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct ResearchStep {
    pub id: usize,
    pub parent_id: Option<usize>,
    pub question: String,
    pub community_id: Option<String>,
    pub evidence: Vec<ResearchEvidence>,
    pub stop_reason: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct ResearchProgress {
    pub session_id: String,
    pub graph_revision: String,
    pub mode: String,
    pub budget: ResearchBudget,
    pub used_passages: usize,
    pub used_context_words: usize,
    pub remaining_follow_ups: usize,
    pub remaining_passages: usize,
    pub remaining_context_words: usize,
    pub caveat: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct ResearchReply {
    pub progress: ResearchProgress,
    pub step: ResearchStep,
    pub communities: Vec<Community>,
}

pub struct ResearchSession {
    pub id: String,
    graph_revision: String,
    budget: ResearchBudget,
    steps: Vec<ResearchStep>,
    seen: BTreeSet<String>,
    used_words: usize,
    // Request IDs provide retry-safe observation without charging the same action twice.
    receipts: BTreeMap<String, (String, ResearchReply)>,
}
impl ResearchSession {
    pub fn start(
        snapshot: &Snapshot,
        query: &str,
        budget: ResearchBudget,
    ) -> Result<(Self, ResearchReply)> {
        budget.validate()?;
        let communities = snapshot.community_overview(query, 3, None)?;
        let ranked = snapshot.ranked_passages(query)?;
        let mut session = Self {
            id: uuid::Uuid::new_v4().to_string(),
            graph_revision: snapshot.graph_revision.clone(),
            budget,
            steps: vec![],
            seen: BTreeSet::new(),
            used_words: 0,
            receipts: BTreeMap::new(),
        };
        let mut evidence = Vec::new();
        for community in &communities {
            if evidence.len() >= session.budget.max_passages {
                break;
            }
            let candidates: Vec<_> = ranked
                .iter()
                .filter(|(n, b, _)| {
                    community.members.contains(&n.id) && !session.seen.contains(&b.id)
                })
                .collect();
            let chosen = candidates
                .iter()
                .find(|(_, b, _)| b.text.split_whitespace().count() >= 8)
                .or_else(|| candidates.first());
            if let Some((n, b, _)) = chosen {
                let cost = n.title.split_whitespace().count() + b.text.split_whitespace().count();
                if session.used_words + cost > session.budget.max_context_words {
                    continue;
                }
                session.seen.insert(b.id.clone());
                session.used_words += cost;
                evidence.push(ResearchEvidence {
                    citation: Citation::new(n, b),
                    granularity: "passage".into(),
                    text: b.text.to_string(),
                    community_id: Some(community.id.clone()),
                });
            }
        }
        let step = ResearchStep {
            id: 0,
            parent_id: None,
            question: query.into(),
            community_id: None,
            evidence,
            stop_reason: "extractive_primer_complete".into(),
        };
        session.steps.push(step.clone());
        let reply = ResearchReply {
            progress: session.progress(),
            step,
            communities,
        };
        Ok((session, reply))
    }
    pub fn follow_up(
        &mut self,
        snapshot: &Snapshot,
        action_id: &str,
        parent_id: usize,
        question: &str,
        community_id: Option<&str>,
    ) -> Result<ResearchReply> {
        snapshot.verify_revision(Some(&self.graph_revision))?;
        if action_id.is_empty() || action_id.len() > 128 {
            return Err(Error::Invalid(
                "Use a 1–128 byte action_id for retry-safe follow-ups".into(),
            ));
        }
        let signature = revision(&serde_json::to_string(&(
            parent_id,
            question,
            community_id,
        ))?);
        if let Some((prior, reply)) = self.receipts.get(action_id) {
            if prior != &signature {
                return Err(Error::Invalid(
                    "That action_id was already used for different parameters".into(),
                ));
            }
            return Ok(reply.clone());
        }
        if parent_id >= self.steps.len() {
            return Err(Error::Missing("Parent question does not exist".into()));
        }
        let progress = self.progress();
        if progress.remaining_follow_ups == 0
            || progress.remaining_passages == 0
            || progress.remaining_context_words == 0
        {
            return Err(Error::Invalid(
                "Research budget exhausted; use research_status to inspect the evidence tree"
                    .into(),
            ));
        }
        let community = if let Some(id) = community_id {
            Some(
                snapshot
                    .communities()?
                    .into_iter()
                    .find(|c| c.id == id)
                    .ok_or_else(|| Error::Missing(id.into()))?,
            )
        } else {
            None
        };
        let bundle = snapshot.build_context_scoped(
            question,
            Policy::GraphFixed,
            RetrievalBudget {
                max_passages: progress.remaining_passages.min(3),
                max_context_words: progress.remaining_context_words,
                max_graph_hops: self.budget.max_graph_hops,
            },
            community.as_ref().map(|c| &c.members),
            &self.seen,
        )?;
        self.used_words += bundle.state.used_context_words;
        let evidence = bundle
            .evidence
            .into_iter()
            .map(|e| {
                self.seen.insert(e.citation.block_id.clone());
                ResearchEvidence {
                    citation: e.citation,
                    granularity: e.granularity,
                    text: e.text,
                    community_id: community_id.map(str::to_owned),
                }
            })
            .collect();
        let step = ResearchStep {
            id: self.steps.len(),
            parent_id: Some(parent_id),
            question: question.into(),
            community_id: community_id.map(str::to_owned),
            evidence,
            stop_reason: bundle.stop_reason,
        };
        self.steps.push(step.clone());
        let reply = ResearchReply {
            progress: self.progress(),
            step,
            communities: vec![],
        };
        self.receipts
            .insert(action_id.into(), (signature, reply.clone()));
        Ok(reply)
    }
    pub fn progress(&self) -> ResearchProgress {
        ResearchProgress{session_id:self.id.clone(),graph_revision:self.graph_revision.clone(),mode:"drift_inspired_agent_driven_extractive".into(),budget:self.budget.clone(),used_passages:self.seen.len(),used_context_words:self.used_words,remaining_follow_ups:self.budget.max_follow_ups.saturating_sub(self.steps.len().saturating_sub(1)),remaining_passages:self.budget.max_passages.saturating_sub(self.seen.len()),remaining_context_words:self.budget.max_context_words.saturating_sub(self.used_words),caveat:"Structural communities and exact excerpts, not generated semantic reports. Host agent supplies follow-ups and synthesis. Unique source words exclude metadata, question text and retry/repeated delivery; model tokens and answer quality are unmeasured. No automatic sufficiency judgment.".into()}
    }
    pub fn status(&self) -> serde_json::Value {
        // Return citations without repeating passage text that the agent already received.
        let steps:Vec<_>=self.steps.iter().map(|s|serde_json::json!({"id":s.id,"parent_id":s.parent_id,"question":s.question,"community_id":s.community_id,"citations":s.evidence.iter().map(|e|&e.citation).collect::<Vec<_>>(),"stop_reason":s.stop_reason})).collect();
        serde_json::json!({"progress":self.progress(),"steps":steps})
    }
}
