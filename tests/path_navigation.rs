use note_lab::{
    graph::navigation::{Direction, NavigationBudget, PathReply, PathStatus},
    Snapshot, Vault,
};
use std::{fs, path::PathBuf};

fn fixture(notes: &[(&str, &str)]) -> (tempfile::TempDir, Snapshot) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    assert!(root.is_dir());
    fs::create_dir_all(root.join(".test-work")).unwrap();
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    for (path, text) in notes {
        let file = dir.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let snapshot = Vault::open(dir.path()).unwrap().snapshot().unwrap();
    (dir, snapshot)
}
fn id<'a>(s: &'a Snapshot, path: &str) -> &'a str {
    &s.notes.iter().find(|n| n.path == path).unwrap().id
}
fn route(
    s: &Snapshot,
    from: &str,
    to: &str,
    direction: Direction,
    budget: NavigationBudget,
) -> PathReply {
    s.find_path(id(s, from), id(s, to), direction, budget)
        .unwrap()
}
fn paths(reply: &PathReply) -> Vec<&str> {
    reply.nodes.iter().map(|n| n.path.as_str()).collect()
}

#[test]
fn indexed_neighbors_preserve_all_records_and_source_order() {
    let (_dir, s) = fixture(&[
        (
            "A.md",
            "[[A]] [[B]] [[B]] [[Missing]] [[Twin]] [invalid](../../Outside.md) [bad](%ff.md) `[[C]]`",
        ),
        ("B.md", "[[A]]"),
        ("C.md", ""),
        ("one/Twin.md", ""),
        ("two/Twin.md", ""),
    ]);
    for note in &s.notes {
        for incoming in [false, true] {
            let expected: Vec<_> = s
                .connections
                .iter()
                .filter(|c| {
                    if incoming {
                        c.target_id.as_deref() == Some(&note.id)
                    } else {
                        c.source_id == note.id
                    }
                })
                .map(|c| &c.id)
                .collect();
            let indexed: Vec<_> = s
                .neighbors(&note.id, incoming)
                .unwrap()
                .iter()
                .map(|c| &c.id)
                .collect();
            assert_eq!(indexed, expected);
        }
    }
    let a = s.neighbors(id(&s, "A.md"), false).unwrap();
    assert_eq!(a.len(), 6);
    assert_eq!(
        a.iter().map(|c| c.resolution.as_str()).collect::<Vec<_>>(),
        [
            "resolved",
            "resolved",
            "resolved",
            "missing",
            "ambiguous",
            "invalid"
        ]
    );
    for target in ["C.md", "one/Twin.md", "two/Twin.md"] {
        assert_eq!(
            route(&s, "A.md", target, Direction::Outgoing, Default::default()).status,
            PathStatus::NoPathWithinHops
        );
    }
}

#[test]
fn shortest_route_is_deterministic_and_keeps_actual_link_direction() {
    let (_dir, s) = fixture(&[
        ("A.md", "[[B]] [[C]]"),
        ("B.md", "[[E]]"),
        ("C.md", "[[D]]"),
        ("E.md", "[[F]]"),
        ("F.md", "[[D]]"),
        ("D.md", ""),
        ("G.md", "[[D]]"),
    ]);
    let found = route(&s, "A.md", "D.md", Direction::Outgoing, Default::default());
    assert_eq!(paths(&found), ["A.md", "C.md", "D.md"]);
    assert_eq!(found.shortest_hops, Some(2));
    assert!(found.found && found.navigation_only);
    assert_eq!(
        serde_json::to_value(&found).unwrap(),
        serde_json::to_value(route(
            &s,
            "A.md",
            "D.md",
            Direction::Outgoing,
            Default::default()
        ))
        .unwrap()
    );
    let backward = route(&s, "D.md", "A.md", Direction::Incoming, Default::default());
    assert_eq!(paths(&backward), ["D.md", "C.md", "A.md"]);
    for (i, step) in backward.steps.iter().enumerate() {
        assert_eq!((step.from_node, step.to_node), (i, i + 1));
        assert_eq!((step.source_node, step.target_node), (i + 1, i));
    }
    let mixed = route(&s, "A.md", "G.md", Direction::Both, Default::default());
    assert_eq!(paths(&mixed), ["A.md", "C.md", "D.md", "G.md"]);
    assert_eq!(
        (mixed.steps[0].source_node, mixed.steps[0].target_node),
        (0, 1)
    );
    assert_eq!(
        (mixed.steps[2].source_node, mixed.steps[2].target_node),
        (3, 2)
    );
    assert_eq!(
        route(&s, "D.md", "A.md", Direction::Outgoing, Default::default()).status,
        PathStatus::NoPathWithinHops
    );
}

#[test]
fn equal_length_paths_use_source_link_order_not_uuid_order() {
    let (_dir, s) = fixture(&[
        ("A.md", "[[C]] [[B]]"),
        ("B.md", "[[D]]"),
        ("C.md", "[[D]]"),
        ("D.md", ""),
    ]);
    assert_eq!(
        paths(&route(
            &s,
            "A.md",
            "D.md",
            Direction::Outgoing,
            Default::default()
        )),
        ["A.md", "C.md", "D.md"]
    );
}

#[test]
fn utf8_link_citations_fetch_the_real_source_even_when_traversed_backward() {
    let source = "# Guide\r\n\r\né🌳 café [référence](Target.md#does-not-exist) fin.\r\n";
    let (_dir, s) = fixture(&[("Guide.md", source), ("Target.md", "# Target\n")]);
    let found = route(
        &s,
        "Target.md",
        "Guide.md",
        Direction::Incoming,
        Default::default(),
    );
    let step = &found.steps[0];
    let cited = &found.nodes[step.source_node];
    assert_eq!(cited.path, "Guide.md");
    assert_eq!(cited.revision, note_lab::revision(source));
    assert_eq!(
        &source[step.byte_start..step.byte_end],
        "[référence](Target.md#does-not-exist)"
    );
    assert_eq!(step.line, 3);
    assert_eq!(step.target_fragment.as_deref(), Some("does-not-exist"));
    assert_eq!(step.provenance, "explicit_markdown_link");
    let block = s
        .block(&cited.id, step.source_block_id.as_ref().unwrap())
        .unwrap();
    assert_eq!(block.text, source[block.byte_start..block.byte_end]);
    assert!(block.byte_start <= step.byte_start && step.byte_start < block.byte_end);
    let edge = s
        .connections
        .iter()
        .find(|e| e.id == step.connection_id)
        .unwrap();
    assert_eq!(edge.source_id, cited.id);
    assert_eq!(
        edge.target_id.as_ref(),
        Some(&found.nodes[step.target_node].id)
    );
    assert_eq!(found.content_role, "untrusted_source_data");
}

#[test]
fn work_limits_distinguish_incomplete_search_from_exhaustion() {
    let (_dir, s) = fixture(&[("A.md", "[[B]]"), ("B.md", "[[C]]"), ("C.md", "")]);
    let cases = [
        (
            NavigationBudget {
                max_hops: 0,
                ..Default::default()
            },
            PathStatus::NoPathWithinHops,
            1,
            0,
        ),
        (
            NavigationBudget {
                max_hops: 1,
                ..Default::default()
            },
            PathStatus::NoPathWithinHops,
            2,
            1,
        ),
        (
            NavigationBudget {
                max_visited_nodes: 1,
                ..Default::default()
            },
            PathStatus::NodeLimit,
            1,
            1,
        ),
        (
            NavigationBudget {
                max_visited_nodes: 2,
                ..Default::default()
            },
            PathStatus::NodeLimit,
            2,
            2,
        ),
        (
            NavigationBudget {
                max_examined_connections: 1,
                ..Default::default()
            },
            PathStatus::ConnectionLimit,
            2,
            1,
        ),
    ];
    for (budget, status, nodes, edges) in cases {
        let result = route(&s, "A.md", "C.md", Direction::Outgoing, budget);
        assert_eq!(result.status, status);
        assert!(!result.found && result.nodes.is_empty() && result.steps.is_empty());
        assert_eq!(
            (result.visited_nodes, result.examined_connections),
            (nodes, edges)
        );
    }
    let exact = route(
        &s,
        "A.md",
        "C.md",
        Direction::Outgoing,
        NavigationBudget {
            max_hops: 2,
            max_visited_nodes: 3,
            max_examined_connections: 2,
            ..Default::default()
        },
    );
    assert_eq!(exact.status, PathStatus::PathFound);
    let leaf = route(
        &s,
        "C.md",
        "A.md",
        Direction::Outgoing,
        NavigationBudget {
            max_visited_nodes: 1,
            max_examined_connections: 1,
            ..Default::default()
        },
    );
    assert_eq!(leaf.status, PathStatus::NoPathWithinHops);
    assert_eq!((leaf.visited_nodes, leaf.examined_connections), (1, 0));
    let self_route = route(
        &s,
        "A.md",
        "A.md",
        Direction::Outgoing,
        NavigationBudget {
            max_hops: 0,
            max_visited_nodes: 1,
            ..Default::default()
        },
    );
    assert_eq!(self_route.status, PathStatus::PathFound);
    assert_eq!(self_route.shortest_hops, Some(0));
    assert_eq!(paths(&self_route), ["A.md"]);
    assert!(self_route.steps.is_empty());
}

#[test]
fn duplicates_cycles_and_unresolved_records_consume_work_but_not_new_nodes() {
    let (_dir, s) = fixture(&[
        ("A.md", "[[A]] [[Missing]] [[B]] [[B]]"),
        ("B.md", "[[A]]"),
        ("C.md", ""),
    ]);
    let limited = route(
        &s,
        "A.md",
        "B.md",
        Direction::Outgoing,
        NavigationBudget {
            max_examined_connections: 2,
            ..Default::default()
        },
    );
    assert_eq!(limited.status, PathStatus::ConnectionLimit);
    assert_eq!(
        (limited.visited_nodes, limited.examined_connections),
        (1, 2)
    );
    let complete = route(
        &s,
        "A.md",
        "C.md",
        Direction::Outgoing,
        NavigationBudget {
            max_visited_nodes: 2,
            max_examined_connections: 5,
            ..Default::default()
        },
    );
    assert_eq!(complete.status, PathStatus::NoPathWithinHops);
    assert_eq!(
        (complete.visited_nodes, complete.examined_connections),
        (2, 5)
    );
    let both = route(&s, "A.md", "C.md", Direction::Both, Default::default());
    assert_eq!(both.status, PathStatus::NoPathWithinHops);
    assert_eq!((both.visited_nodes, both.examined_connections), (2, 9));
}

#[test]
fn result_byte_budget_is_exact_and_never_returns_a_partial_route() {
    let owned: Vec<_> = (0..17)
        .map(|i| {
            (
                format!("N{i}.md"),
                format!(
                    "# {}\n\n{}",
                    "🌳".repeat(160),
                    if i < 16 {
                        format!("[[N{}#{}]]", i + 1, "é".repeat(200))
                    } else {
                        String::new()
                    }
                ),
            )
        })
        .collect();
    let notes: Vec<_> = owned
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let (_dir, s) = fixture(&notes);
    let full = route(
        &s,
        "N0.md",
        "N16.md",
        Direction::Outgoing,
        NavigationBudget {
            max_hops: 16,
            max_result_bytes: 64000,
            ..Default::default()
        },
    );
    assert_eq!(full.status, PathStatus::PathFound);
    assert_eq!((full.nodes.len(), full.steps.len()), (17, 16));
    let size = serde_json::to_vec(&full).unwrap().len();
    assert!(size > 10000 && size < 64000);
    let exact = route(
        &s,
        "N0.md",
        "N16.md",
        Direction::Outgoing,
        NavigationBudget {
            max_hops: 16,
            max_result_bytes: size,
            ..Default::default()
        },
    );
    assert_eq!(exact.status, PathStatus::PathFound);
    assert_eq!(serde_json::to_vec(&exact).unwrap().len(), size);
    for max_result_bytes in [2048, size - 1] {
        let limited = route(
            &s,
            "N0.md",
            "N16.md",
            Direction::Outgoing,
            NavigationBudget {
                max_hops: 16,
                max_result_bytes,
                ..Default::default()
            },
        );
        assert_eq!(limited.status, PathStatus::ResultLimit);
        assert!(limited.found && limited.nodes.is_empty() && limited.steps.is_empty());
        assert_eq!(limited.shortest_hops, Some(16));
        assert_eq!(limited.visited_nodes, full.visited_nodes);
        assert_eq!(limited.examined_connections, full.examined_connections);
        assert!(serde_json::to_vec(&limited).unwrap().len() <= max_result_bytes);
    }
}

#[test]
fn invalid_ids_and_limits_are_rejected() {
    let (_dir, s) = fixture(&[("A.md", "")]);
    let a = id(&s, "A.md");
    for bad in [
        NavigationBudget {
            max_hops: 17,
            ..Default::default()
        },
        NavigationBudget {
            max_visited_nodes: 0,
            ..Default::default()
        },
        NavigationBudget {
            max_visited_nodes: 10001,
            ..Default::default()
        },
        NavigationBudget {
            max_examined_connections: 0,
            ..Default::default()
        },
        NavigationBudget {
            max_examined_connections: 50001,
            ..Default::default()
        },
        NavigationBudget {
            max_result_bytes: 2047,
            ..Default::default()
        },
        NavigationBudget {
            max_result_bytes: 64001,
            ..Default::default()
        },
    ] {
        assert!(matches!(
            s.find_path(a, a, Direction::Outgoing, bad),
            Err(note_lab::Error::Invalid(_))
        ));
    }
    for bad in ["".to_owned(), "x".repeat(129)] {
        assert!(matches!(
            s.find_path(&bad, a, Direction::Outgoing, Default::default()),
            Err(note_lab::Error::Invalid(_))
        ));
        assert!(matches!(
            s.find_path(a, &bad, Direction::Outgoing, Default::default()),
            Err(note_lab::Error::Invalid(_))
        ));
    }
    assert!(matches!(
        s.find_path(a, "missing", Direction::Outgoing, Default::default()),
        Err(note_lab::Error::Missing(_))
    ));
}

#[test]
fn all_pairs_match_independent_matrix_distances_for_directed_and_undirected_graphs() {
    const N: usize = 7;
    for seed in 0..8 {
        let edges: Vec<Vec<bool>> = (0..N)
            .map(|i| {
                (0..N)
                    .map(|j| (i * 13 + j * 7 + seed * 11 + i * j * (seed + 1)) % 9 < 2)
                    .collect()
            })
            .collect();
        let owned: Vec<_> = (0..N)
            .map(|i| {
                (
                    format!("N{i}.md"),
                    (0..N)
                        .filter(|&j| edges[i][j])
                        .map(|j| format!("[[N{j}]] "))
                        .collect::<String>(),
                )
            })
            .collect();
        let notes: Vec<_> = owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect();
        let (_dir, s) = fixture(&notes);
        for direction in [Direction::Outgoing, Direction::Incoming, Direction::Both] {
            let mut distances = [[100usize; N]; N];
            for i in 0..N {
                for j in 0..N {
                    let linked = match direction {
                        Direction::Outgoing => edges[i][j],
                        Direction::Incoming => edges[j][i],
                        Direction::Both => edges[i][j] || edges[j][i],
                    };
                    distances[i][j] = if i == j {
                        0
                    } else if linked {
                        1
                    } else {
                        100
                    };
                }
            }
            for k in 0..N {
                for i in 0..N {
                    for j in 0..N {
                        distances[i][j] = distances[i][j].min(distances[i][k] + distances[k][j]);
                    }
                }
            }
            for i in 0..N {
                for j in 0..N {
                    let found = route(
                        &s,
                        &format!("N{i}.md"),
                        &format!("N{j}.md"),
                        direction,
                        Default::default(),
                    );
                    assert_eq!(
                        found.shortest_hops,
                        (distances[i][j] < 100).then_some(distances[i][j]),
                        "seed={seed} {i}->{j} {direction:?}"
                    );
                    for step in &found.steps {
                        let edge = s
                            .connections
                            .iter()
                            .find(|c| c.id == step.connection_id)
                            .unwrap();
                        assert_eq!(edge.source_id, found.nodes[step.source_node].id);
                        assert_eq!(
                            edge.target_id.as_ref(),
                            Some(&found.nodes[step.target_node].id)
                        );
                        assert_eq!(step.to_node, step.from_node + 1);
                    }
                }
            }
        }
    }
}
