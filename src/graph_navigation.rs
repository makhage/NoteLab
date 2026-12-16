//! A bounded topology lookup, separate from retrieval's observed evidence state.
use super::{NoteSummary, Snapshot};
use crate::{Error, Result};
#[cfg(feature = "mcp")]
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "mcp", derive(rmcp::schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    Outgoing,
    Incoming,
    Both,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "mcp", derive(rmcp::schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct NavigationBudget {
    /// Maximum route length, 0–16. Default 6.
    pub max_hops: usize,
    /// Discovered nodes, including the start and target, 1–10000. Default 500.
    pub max_visited_nodes: usize,
    /// Examined adjacency records, including duplicates/unresolved links, 1–50000. Default 5000.
    pub max_examined_connections: usize,
    /// Compact structured result JSON bytes, 2048–64000. Excludes MCP wrapper/compatibility copy. Default 16000.
    pub max_result_bytes: usize,
}
impl Default for NavigationBudget {
    fn default() -> Self {
        Self {
            max_hops: 6,
            max_visited_nodes: 500,
            max_examined_connections: 5000,
            max_result_bytes: 16000,
        }
    }
}
impl NavigationBudget {
    pub fn validate(&self) -> Result<()> {
        if self.max_hops > 16
            || !(1..=10000).contains(&self.max_visited_nodes)
            || !(1..=50000).contains(&self.max_examined_connections)
            || !(2048..=64000).contains(&self.max_result_bytes)
        {
            return Err(Error::Invalid(
                "Path budgets require 0–16 hops, 1–10000 visited nodes, 1–50000 examined connections and 2048–64000 result bytes".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PathStatus {
    PathFound,
    NoPathWithinHops,
    NodeLimit,
    ConnectionLimit,
    ResultLimit,
}

/// Indices refer to the ordered `nodes` array. Source/target describe the real
/// reference, whereas from/to describe traversal (which may run backward).
#[derive(Debug, Serialize)]
pub struct PathStep {
    pub connection_id: String,
    pub from_node: usize,
    pub to_node: usize,
    pub source_node: usize,
    pub target_node: usize,
    pub source_block_id: Option<String>,
    pub byte_start: usize,
    pub byte_end: usize,
    pub line: usize,
    pub relation: String,
    pub provenance: String,
    pub target_fragment: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PathReply {
    pub schema_version: u32,
    pub graph_revision: String,
    pub source_note_id: String,
    pub target_note_id: String,
    pub direction: Direction,
    pub budget: NavigationBudget,
    pub status: PathStatus,
    pub found: bool,
    pub shortest_hops: Option<usize>,
    pub visited_nodes: usize,
    pub examined_connections: usize,
    pub nodes: Vec<NoteSummary>,
    pub steps: Vec<PathStep>,
    pub navigation_only: bool,
    pub content_role: &'static str,
    pub budget_scope: &'static str,
}
impl PathReply {
    fn bounded(mut self) -> Result<Self> {
        if serde_json::to_vec(&self)?.len() > self.budget.max_result_bytes {
            // Never send a partial chain that could be mistaken for the full route.
            self.nodes.clear();
            self.steps.clear();
            self.status = PathStatus::ResultLimit;
            if serde_json::to_vec(&self)?.len() > self.budget.max_result_bytes {
                return Err(Error::Invalid("Path metadata exceeds result budget".into()));
            }
        }
        Ok(self)
    }
}

impl Snapshot {
    /// Deterministic breadth-first traversal of resolved explicit references.
    /// Bounds apply to traversal, not the preceding vault scan/index construction.
    /// Reading this map does not mark any passage as observed by retrieval.
    pub fn find_path(
        &self,
        source_note_id: &str,
        target_note_id: &str,
        direction: Direction,
        budget: NavigationBudget,
    ) -> Result<PathReply> {
        budget.validate()?;
        if [source_note_id, target_note_id]
            .iter()
            .any(|id| id.is_empty() || id.len() > 128)
        {
            return Err(Error::Invalid("Note IDs must be 1–128 bytes".into()));
        }
        self.note(source_note_id)?;
        self.note(target_note_id)?;
        let start = self.note_positions[source_note_id];
        let target = self.note_positions[target_note_id];
        let mut reply = PathReply {
            schema_version: 1,
            graph_revision: self.graph_revision.clone(),
            source_note_id: source_note_id.into(),
            target_note_id: target_note_id.into(),
            direction,
            budget,
            status: PathStatus::NoPathWithinHops,
            found: start == target,
            shortest_hops: None,
            visited_nodes: 1,
            examined_connections: 0,
            nodes: Vec::new(),
            steps: Vec::new(),
            navigation_only: true,
            content_role: "untrusted_source_data",
            budget_scope: "Traversal only; scan/index work excluded. Result bytes count compact structured JSON, excluding MCP wrapper/compatibility copy; not model tokens.",
        };
        let mut depth = vec![usize::MAX; self.notes.len()];
        let mut parent: Vec<Option<(usize, usize)>> = vec![None; self.notes.len()];
        depth[start] = 0;
        let mut queue = VecDeque::from([start]);
        'search: while !reply.found {
            let Some(current) = queue.pop_front() else {
                break;
            };
            if depth[current] >= budget.max_hops {
                continue;
            }
            let outgoing = if direction != Direction::Incoming {
                self.outgoing_connections[current].as_slice()
            } else {
                &[]
            };
            let incoming = if direction != Direction::Outgoing {
                self.incoming_connections[current].as_slice()
            } else {
                &[]
            };
            // Source order, then incoming source order. Both mode examines a
            // self-link twice; both records count, but nodes are discovered once.
            for &edge_index in outgoing.iter().chain(incoming) {
                if reply.examined_connections == budget.max_examined_connections {
                    reply.status = PathStatus::ConnectionLimit;
                    break 'search;
                }
                reply.examined_connections += 1;
                let edge = &self.connections[edge_index];
                if edge.resolution != "resolved"
                    || edge.relation != "references"
                    || !matches!(
                        edge.provenance.as_str(),
                        "explicit_wikilink" | "explicit_markdown_link"
                    )
                {
                    continue;
                }
                let next_id = if edge.source_id == self.notes[current].id {
                    edge.target_id.as_deref()
                } else {
                    Some(edge.source_id.as_str())
                };
                let Some(&next) = next_id.and_then(|id| self.note_positions.get(id)) else {
                    continue;
                };
                if depth[next] != usize::MAX {
                    continue;
                }
                if reply.visited_nodes == budget.max_visited_nodes {
                    reply.status = PathStatus::NodeLimit;
                    break 'search;
                }
                reply.visited_nodes += 1;
                depth[next] = depth[current] + 1;
                parent[next] = Some((current, edge_index));
                if next == target {
                    reply.found = true;
                    break 'search;
                }
                queue.push_back(next);
            }
        }
        if reply.found {
            reply.status = PathStatus::PathFound;
            reply.shortest_hops = Some(depth[target]);
            let mut node_route = vec![target];
            let mut edge_route = Vec::new();
            let mut current = target;
            while current != start {
                let (previous, edge) = parent[current].expect("discovered route has a parent");
                node_route.push(previous);
                edge_route.push(edge);
                current = previous;
            }
            node_route.reverse();
            edge_route.reverse();
            reply.nodes = node_route
                .iter()
                .map(|&i| self.notes[i].summary())
                .collect();
            reply.steps = edge_route
                .iter()
                .enumerate()
                .map(|(i, &edge)| {
                    let edge = &self.connections[edge];
                    let forward = edge.source_id == reply.nodes[i].id;
                    PathStep {
                        connection_id: edge.id.clone(),
                        from_node: i,
                        to_node: i + 1,
                        source_node: if forward { i } else { i + 1 },
                        target_node: if forward { i + 1 } else { i },
                        source_block_id: edge.source_block_id.clone(),
                        byte_start: edge.byte_start,
                        byte_end: edge.byte_end,
                        line: edge.line,
                        relation: edge.relation.to_string(),
                        provenance: edge.provenance.to_string(),
                        target_fragment: edge.fragment.clone(),
                    }
                })
                .collect();
        }
        reply.bounded()
    }
}
