//! Original, deterministic graph primitives. These do not reproduce complete GraphRAG/HippoRAG systems.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Debug)]
pub struct Topology {
    pub outgoing: Vec<Vec<usize>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Diffusion {
    /// Random-walk mass, NOT evidence correctness or answer confidence.
    pub scores: Vec<f64>,
    pub distances: Vec<Option<usize>>,
    pub iterations: usize,
    pub residual_l1: f64,
    pub reached_nodes: usize,
    pub traversed_edges: usize,
}
impl Topology {
    pub fn directed(nodes: usize, edges: impl IntoIterator<Item = (usize, usize)>) -> Result<Self> {
        let mut outgoing = vec![BTreeSet::new(); nodes];
        for (a, b) in edges {
            if a >= nodes || b >= nodes {
                return Err(Error::Invalid(
                    "Graph endpoint is outside its node set".into(),
                ));
            }
            if a != b {
                outgoing[a].insert(b);
            }
        }
        Ok(Self {
            outgoing: outgoing
                .into_iter()
                .map(|s| s.into_iter().collect())
                .collect(),
        })
    }
    /// Personalized PageRank restricted to nodes within max_hops of positive seeds.
    /// Directed links, damping .85, max 64 iterations, L1 tolerance 1e-10.
    /// A dangling node sends mass back to the seed distribution, preserving total probability.
    pub fn personalized_pagerank(&self, seeds: &[f64], max_hops: usize) -> Result<Diffusion> {
        if seeds.len() != self.outgoing.len()
            || seeds.iter().any(|s| !s.is_finite() || *s < 0.0)
            || max_hops > 3
        {
            return Err(Error::Invalid(
                "PPR needs finite nonnegative node seeds and 0–3 hops".into(),
            ));
        }
        let total: f64 = seeds.iter().sum();
        if !total.is_finite() {
            return Err(Error::Invalid("Seed mass overflow".into()));
        }
        let reset: Vec<_> = seeds
            .iter()
            .map(|s| if total > 0.0 { s / total } else { 0.0 })
            .collect();
        let mut distances = vec![None; seeds.len()];
        let mut queue = VecDeque::new();
        for (i, s) in reset.iter().enumerate().filter(|(_, s)| **s > 0.0) {
            let _ = s;
            distances[i] = Some(0);
            queue.push_back(i);
        }
        while let Some(i) = queue.pop_front() {
            let d = distances[i].expect("queued nodes have distance");
            if d >= max_hops {
                continue;
            }
            for &j in &self.outgoing[i] {
                if distances[j].is_none() {
                    distances[j] = Some(d + 1);
                    queue.push_back(j);
                }
            }
        }
        let reached_nodes = distances.iter().filter(|d| d.is_some()).count();
        let adjacency: Vec<Vec<usize>> = self
            .outgoing
            .iter()
            .enumerate()
            .map(|(i, ns)| {
                if distances[i].is_some() {
                    ns.iter()
                        .copied()
                        .filter(|j| distances[*j].is_some())
                        .collect()
                } else {
                    vec![]
                }
            })
            .collect();
        let traversed_edges = adjacency.iter().map(Vec::len).sum();
        let mut scores = reset.clone();
        let mut residual_l1 = 0.0;
        let mut iterations = 0;
        if total > 0.0 {
            for step in 1..=64 {
                let mut next: Vec<_> = reset.iter().map(|s| 0.15 * s).collect();
                let mut dangling = 0.0;
                for (i, ns) in adjacency.iter().enumerate() {
                    if ns.is_empty() {
                        dangling += scores[i];
                    } else {
                        for &j in ns {
                            next[j] += 0.85 * scores[i] / ns.len() as f64;
                        }
                    }
                }
                for (i, r) in reset.iter().enumerate() {
                    next[i] += 0.85 * dangling * r;
                }
                residual_l1 = scores.iter().zip(&next).map(|(a, b)| (a - b).abs()).sum();
                scores = next;
                iterations = step;
                if residual_l1 < 1e-10 {
                    break;
                }
            }
        }
        Ok(Diffusion {
            scores,
            distances,
            iterations,
            residual_l1,
            reached_nodes,
            traversed_edges,
        })
    }

    /// Bounded Louvain-style modularity optimization with aggregation. Link direction and
    /// repeated references do not inflate communities. At most four levels / 20 sweeps each.
    /// Returned partitions contain original node indices, from fine to coarse.
    pub fn community_levels(&self) -> Vec<Vec<Vec<usize>>> {
        if self.outgoing.is_empty() {
            return vec![];
        }
        let mut pairs = BTreeSet::new();
        for (i, ns) in self.outgoing.iter().enumerate() {
            for &j in ns {
                pairs.insert((i.min(j), i.max(j)));
            }
        }
        let mut graph = vec![BTreeMap::<usize, f64>::new(); self.outgoing.len()];
        for (i, j) in pairs {
            *graph[i].entry(j).or_default() += 1.0;
            *graph[j].entry(i).or_default() += 1.0;
        }
        let mut members: Vec<Vec<usize>> = (0..graph.len()).map(|i| vec![i]).collect();
        let mut levels = Vec::new();
        for _ in 0..4 {
            let labels = local_partition(&graph);
            let mut groups = BTreeMap::<usize, Vec<usize>>::new();
            for (i, c) in labels.iter().enumerate() {
                groups.entry(*c).or_default().extend(&members[i]);
            }
            let mut partition: Vec<_> = groups.into_values().collect();
            for p in &mut partition {
                p.sort_unstable();
            }
            partition.sort_by_key(|p| p[0]);
            if levels.last() != Some(&partition) {
                levels.push(partition.clone());
            }
            if partition.len() == graph.len() || partition.len() == 1 {
                break;
            }
            let mut original_to_new = vec![0; self.outgoing.len()];
            for (group, ns) in partition.iter().enumerate() {
                for &n in ns {
                    original_to_new[n] = group;
                }
            }
            let old_to_new: Vec<_> = members.iter().map(|m| original_to_new[m[0]]).collect();
            let mut aggregated = vec![BTreeMap::<usize, f64>::new(); partition.len()];
            for (i, ns) in graph.iter().enumerate() {
                for (j, w) in ns {
                    *aggregated[old_to_new[i]].entry(old_to_new[*j]).or_default() += w;
                }
            }
            members = partition;
            graph = aggregated;
        }
        levels
    }
}

fn local_partition(graph: &[BTreeMap<usize, f64>]) -> Vec<usize> {
    let degree: Vec<f64> = graph.iter().map(|ns| ns.values().sum()).collect();
    let total: f64 = degree.iter().sum();
    let mut labels: Vec<_> = (0..graph.len()).collect();
    if total == 0.0 {
        return labels;
    }
    let mut community_degree = degree.clone();
    for _ in 0..20 {
        let mut changed = false;
        for i in 0..graph.len() {
            let original = labels[i];
            let k = degree[i];
            if k == 0.0 {
                continue;
            }
            let mut weights = BTreeMap::<usize, f64>::new();
            for (&j, &w) in &graph[i] {
                if j != i {
                    *weights.entry(labels[j]).or_default() += w;
                }
            }
            community_degree[original] -= k;
            let score = |c: usize| {
                weights.get(&c).copied().unwrap_or(0.0) - k * community_degree[c] / total
            };
            let mut best = original;
            let mut best_score = score(original);
            for &c in weights.keys() {
                let candidate = score(c);
                if candidate > best_score + 1e-12 {
                    best = c;
                    best_score = candidate;
                }
            }
            community_degree[best] += k;
            labels[i] = best;
            changed |= best != original;
        }
        if !changed {
            break;
        }
    }
    labels
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pagerank_matches_two_node_stationary_distribution() {
        let g = Topology::directed(2, [(0, 1), (1, 0)]).unwrap();
        let p = g.personalized_pagerank(&[1.0, 0.0], 2).unwrap();
        assert!((p.scores[0] - 1.0 / 1.85).abs() < 2e-5);
        assert!((p.scores.iter().sum::<f64>() - 1.0).abs() < 1e-10);
        assert_eq!(p.distances, vec![Some(0), Some(1)]);
    }
    #[test]
    fn dangling_mass_hop_boundary_and_zero_signal_are_explicit() {
        let g = Topology::directed(4, [(0, 1), (1, 2), (2, 3)]).unwrap();
        let p = g.personalized_pagerank(&[1.0, 0.0, 0.0, 0.0], 1).unwrap();
        assert!(p.scores[1] > 0.0);
        assert_eq!(p.scores[2], 0.0);
        assert_eq!(p.scores[3], 0.0);
        assert!((p.scores.iter().sum::<f64>() - 1.0).abs() < 1e-10);
        assert_eq!(g.personalized_pagerank(&[0.0; 4], 2).unwrap().iterations, 0);
        assert!(g.personalized_pagerank(&[f64::NAN; 4], 2).is_err());
    }
    #[test]
    fn community_hierarchy_covers_nodes_and_separates_dense_groups() {
        let edges = [(0, 1), (1, 2), (2, 0), (3, 4), (4, 5), (5, 3), (2, 3)];
        let g = Topology::directed(7, edges).unwrap();
        let levels = g.community_levels();
        assert_eq!(
            levels.last().unwrap(),
            &vec![vec![0, 1, 2], vec![3, 4, 5], vec![6]]
        );
        for p in &levels {
            let mut nodes: Vec<_> = p.iter().flatten().copied().collect();
            nodes.sort_unstable();
            assert_eq!(nodes, (0..7).collect::<Vec<_>>());
        }
        let duplicate = Topology::directed(
            7,
            edges
                .into_iter()
                .chain(edges)
                .chain(edges.into_iter().map(|(a, b)| (b, a))),
        )
        .unwrap();
        assert_eq!(levels, duplicate.community_levels());
    }
    #[test]
    fn disconnected_nodes_do_not_form_invented_communities() {
        assert_eq!(
            Topology::directed(3, []).unwrap().community_levels(),
            vec![vec![vec![0], vec![1], vec![2]]]
        );
        assert!(Topology::directed(0, [])
            .unwrap()
            .community_levels()
            .is_empty());
    }
}
