//! graph_budget slice tests: the index (units, offsets, mentions), the
//! policy against the prototype on a small notebook, the reply and resolve.
use super::*;
use crate::graph::Note;

fn snapshot(notes: &[(&str, &str)]) -> Snapshot {
    Snapshot::new(
        notes
            .iter()
            .map(|(path, text)| Note::new(format!("id:{path}"), (*path).into(), (*text).into()))
            .collect(),
    )
}
fn index(s: &Snapshot) -> &BudgetIndex {
    let gn = s.graphnav.get_or_init(|| GraphNavIndex::new(s));
    s.graph_budget.get_or_init(|| BudgetIndex::new(s, gn))
}
fn at(s: &Snapshot, path: &str) -> usize {
    s.notes.iter().position(|n| n.path == path).expect("note")
}
/// The plain text of each unit of note `c`.
fn unit_texts(s: &Snapshot, c: usize) -> Vec<String> {
    let ix = index(s);
    let position: BTreeMap<&str, usize> = s
        .notes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    let plain = Plain::new(s, c, &position);
    ix.units[ix.unit_ptr[c]..ix.unit_ptr[c + 1]]
        .iter()
        .map(|u| plain.text[u.plain.0..u.plain.1].to_owned())
        .collect()
}
/// `raw` with each wiki link replaced by its display text.
fn strip_links(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(i) = rest.find("[[") {
        let Some(j) = rest[i..].find("]]") else { break };
        out.push_str(&rest[..i]);
        let inner = &rest[i + 2..i + j];
        out.push_str(inner.split_once('|').map_or(inner, |(_, shown)| shown));
        rest = &rest[i + j + 2..];
    }
    out.push_str(rest);
    out
}

#[test]
fn units_never_cut_inside_a_link_and_map_back_to_exact_file_ranges() {
    let s = snapshot(&[
        (
            "Case.md",
            "# Case\n\nSee [[Erie Railroad Co. v. Tompkins]]. Next one starts here. A link [[Other|ends the unit]]. Last.\n",
        ),
        ("Erie Railroad Co. v. Tompkins.md", "# Erie\n\nA case.\n"),
        ("Other.md", "# Other\n\nText.\n"),
    ]);
    let c = at(&s, "Case.md");
    // The prototype cuts after "v." inside the link; the index merges it back.
    assert_eq!(
        unit_texts(&s, c),
        [
            "See Erie Railroad Co. v. Tompkins.",
            "Next one starts here.",
            "A link ends the unit.",
            "Last."
        ]
    );
    let ix = index(&s);
    let note = &s.notes[c];
    let raw = |u: &Unit| &note.text[u.raw.0..u.raw.1];
    let units = &ix.units[ix.unit_ptr[c]..ix.unit_ptr[c + 1]];
    // A unit that starts or ends at a link includes the whole [[…]].
    assert_eq!(raw(&units[0]), "See [[Erie Railroad Co. v. Tompkins]].");
    assert_eq!(raw(&units[2]), "A link [[Other|ends the unit]].");
    assert!(units.iter().all(|u| u.lines == (3, 3)));
    // The first unit links to the case note, the third to Other.
    assert_eq!(units[0].links, [at(&s, "Erie Railroad Co. v. Tompkins.md")]);
    assert_eq!(units[2].links, [at(&s, "Other.md")]);
    assert!(units[1].links.is_empty());

    // Round trip on every unit of a notebook: the file range, links stripped,
    // is the unit's text; lines count the newlines before each end.
    let s = river();
    for c in 0..s.notes.len() {
        let ix = index(&s);
        let note = &s.notes[c];
        for (u, text) in ix.units[ix.unit_ptr[c]..ix.unit_ptr[c + 1]]
            .iter()
            .zip(unit_texts(&s, c))
        {
            assert_eq!(strip_links(&note.text[u.raw.0..u.raw.1]), text);
            assert_eq!(u.lines.0, note.text[..u.raw.0].matches('\n').count() + 1);
            assert_eq!(u.lines.1, note.text[..u.raw.1].matches('\n').count() + 1);
            let block = &note.blocks[u.block.expect("a passage")];
            assert!(block.byte_start <= u.raw.0 && u.raw.0 < block.byte_end);
        }
    }
}

/// A notebook with links, an alias, two notes titled "Mercury" and a
/// multi-line note; the prototype's outputs on it are in the tests below.
fn river() -> Snapshot {
    snapshot(&[
        ("Ruritania.md", "# Ruritania\n\nRuritania is a small kingdom in central Europe. Its capital is [[Strelsau]], seat of the court. King Rudolf V. Elphberg was crowned there in 1880.\n"),
        ("Strelsau.md", "# Strelsau\n\nStrelsau is an old city on the banks of the [[Elbe River|Elbe]]. Its observatory tracked the orbit of Mercury around the Sun. St. Louis is its sister city.\n"),
        ("Elbe River.md", "# Elbe River\n\nThe Elbe is one of the major rivers of central Europe.\nIt flows into the North Sea near Hamburg.\n"),
        ("Mercury (planet).md", "# Mercury\n\nMercury is the smallest planet and the closest to the Sun. Its orbit takes 88 days.\n"),
        ("Mercury (element).md", "# Mercury\n\nMercury is a chemical element with the symbol Hg. It is a liquid metal at room temperature.\n"),
        ("Capital city.md", "# Capital city\n\nA capital is the city where a government sits. Every capital has a river or a coast.\n"),
        ("Kingdom.md", "# Kingdom\n\nA kingdom is ruled by a monarch.\n"),
    ])
}

#[test]
fn ambiguous_titles_become_context_weighted_mention_edges() {
    let s = river();
    let ix = index(&s);
    let (strelsau, planet, element) = (
        at(&s, "Strelsau.md"),
        at(&s, "Mercury (planet).md"),
        at(&s, "Mercury (element).md"),
    );
    // Strelsau mentions "Mercury" in its second sentence, next to "orbit" and "Sun":
    // the planet gets the full weight, the element a share by context.
    let routes: BTreeMap<usize, f64> = ix.routes[strelsau]
        .iter()
        .map(|r| (r.target, r.weight))
        .collect();
    assert_eq!(routes[&at(&s, "Elbe River.md")], 1.0);
    assert_eq!(routes[&planet], MENT);
    // The element note shares no context term: weight 0, no edge (as the prototype).
    assert!(!routes.contains_key(&element));
    let units = &ix.units[ix.unit_ptr[strelsau]..ix.unit_ptr[strelsau + 1]];
    assert_eq!(units[1].links, [element.min(planet), element.max(planet)]);
    // Each Mercury note names itself: no edge to itself or its namesake.
    assert!(ix.routes[planet].is_empty() && ix.routes[element].is_empty());
    // Mention edges count in the PageRank graph both ways.
    assert!(ix.linked[planet].contains(&strelsau) && ix.linked[strelsau].contains(&planet));
}

/// Delivered (path, unit indexes within the note) of a graph_budget bundle.
fn delivered(s: &Snapshot, b: &ContextBundle) -> Vec<(String, Vec<usize>)> {
    let ix = index(s);
    b.evidence
        .iter()
        .map(|e| {
            let c = at(s, &e.citation.path);
            let units = &ix.units[ix.unit_ptr[c]..ix.unit_ptr[c + 1]];
            let spans = &e.sentences.as_ref().expect("sentence delivery").spans;
            let idx = spans
                .iter()
                .map(|sp| {
                    units
                        .iter()
                        .position(|u| u.raw == (sp.byte_start, sp.byte_end))
                        .expect("a unit")
                })
                .collect();
            (e.citation.path.clone(), idx)
        })
        .collect()
}
fn tokens(b: usize, adaptive: bool) -> TokenBudget {
    TokenBudget {
        max_evidence_tokens: Some(b),
        adaptive,
    }
}
type Expected<'a> = &'a [(&'a str, &'a [usize])];
fn same(got: &[(String, Vec<usize>)], want: Expected) -> bool {
    got.len() == want.len()
        && got
            .iter()
            .zip(want)
            .all(|((p, u), (wp, wu))| p == wp && u.as_slice() == *wu)
}

const Q1: &str = "Which river flows through the capital of Ruritania?";
const Q2: &str = "What did the observatory in the capital of Ruritania track of Mercury?";
const Q3: &str = "Who was crowned king of Ruritania?";

#[test]
fn ranks_and_packs_like_the_prototype() {
    // Stage-1 picks with their exact step scores, and deliveries, printed by
    // the prototype (sel.rank_notes, pack.pack_snip, frozen config) on this notebook.
    let s = river();
    let ix = index(&s);
    let gn = s.graphnav.get().unwrap();
    let stage1: [(&str, &[(&str, f64)]); 3] = [
        (
            Q1,
            &[
                ("Ruritania.md", 0.8212294379165773),
                ("Strelsau.md", 0.8504568576173166),
                ("Elbe River.md", 0.8377295749225064),
                ("Capital city.md", 0.34316464449313927),
                ("Mercury (planet).md", 0.3404316119130612),
            ],
        ),
        (
            Q2,
            &[
                ("Ruritania.md", 0.8285503392149587),
                ("Strelsau.md", 1.0519976997677332),
                ("Mercury (planet).md", 0.5363854540467918),
                ("Elbe River.md", 0.4833093920734424),
                ("Capital city.md", 0.22458102524883983),
                ("Mercury (element).md", 0.19060961942418675),
            ],
        ),
        (
            Q3,
            &[
                ("Ruritania.md", 0.8547345440154158),
                ("Strelsau.md", 0.8054630297811247),
                ("Elbe River.md", 0.480227062805485),
                ("Mercury (planet).md", 0.3424595041153322),
            ],
        ),
    ];
    for (question, want) in stage1 {
        let q: Vec<String> = s.query(question).unwrap().into_iter().collect();
        let query = Query::new(&s, gn, ix, &q, question);
        let picks = ix.rank(&s, &query, 16, 2, None);
        let got: Vec<(&str, f64)> = picks
            .iter()
            .map(|p| (s.notes[p.note].path.as_str(), p.score))
            .collect();
        assert_eq!(got, want, "{question}");
    }
    let r = |p: &'static str, u: &'static [usize]| (p, u);
    let rur = |u| r("Ruritania.md", u);
    let str_ = |u| r("Strelsau.md", u);
    let elbe = |u| r("Elbe River.md", u);
    let cap = |u| r("Capital city.md", u);
    let planet = |u| r("Mercury (planet).md", u);
    let element = |u| r("Mercury (element).md", u);
    let cases: Vec<(&str, usize, bool, Vec<(&str, &[usize])>)> = vec![
        (Q1, 30, false, vec![rur(&[0, 1])]),
        (Q1, 60, false, vec![rur(&[0, 1]), str_(&[0]), elbe(&[0])]),
        (
            Q1,
            120,
            false,
            vec![rur(&[0, 1, 2]), str_(&[0, 1, 2]), elbe(&[0, 1]), cap(&[0])],
        ),
        (
            Q1,
            400,
            false,
            vec![
                rur(&[0, 1, 2]),
                str_(&[0, 1, 2]),
                elbe(&[0, 1]),
                cap(&[0, 1]),
                planet(&[0, 1]),
            ],
        ),
        (
            Q1,
            400,
            true,
            vec![
                rur(&[0, 1, 2]),
                str_(&[0, 1, 2]),
                elbe(&[0, 1]),
                cap(&[0, 1]),
                planet(&[0]),
            ],
        ),
        (Q2, 30, false, vec![rur(&[0]), str_(&[0])]),
        (Q2, 60, true, vec![rur(&[0, 1]), str_(&[0, 1])]),
        (
            Q2,
            120,
            false,
            vec![
                rur(&[0, 1, 2]),
                str_(&[0, 1, 2]),
                planet(&[0, 1]),
                elbe(&[0]),
            ],
        ),
        (
            Q2,
            400,
            false,
            vec![
                rur(&[0, 1, 2]),
                str_(&[0, 1, 2]),
                planet(&[0, 1]),
                elbe(&[0, 1]),
                cap(&[0, 1]),
                element(&[0, 1]),
            ],
        ),
        (
            Q2,
            1300,
            true,
            vec![
                rur(&[0, 1, 2]),
                str_(&[0, 1, 2]),
                planet(&[0, 1]),
                elbe(&[0, 1]),
                cap(&[0]),
                element(&[0]),
            ],
        ),
        (Q3, 30, false, vec![rur(&[0, 2])]),
        (Q3, 60, false, vec![rur(&[0, 1, 2]), str_(&[0])]),
        (
            Q3,
            120,
            false,
            vec![
                rur(&[0, 1, 2]),
                str_(&[0, 1, 2]),
                elbe(&[0, 1]),
                planet(&[0]),
            ],
        ),
        (
            Q3,
            120,
            true,
            vec![rur(&[0, 1, 2]), str_(&[0, 1]), elbe(&[0])],
        ),
        (
            Q3,
            1300,
            true,
            vec![rur(&[0, 1, 2]), str_(&[0, 1]), elbe(&[0])],
        ),
    ];
    for (question, budget, adaptive, want) in cases {
        let b = s
            .build_context_tokens(question, graph_budget_defaults(), tokens(budget, adaptive))
            .unwrap();
        let got = delivered(&s, &b);
        assert!(same(&got, &want), "{question} {budget} {adaptive}: {got:?}");
        let used = b.token_budget.as_ref().unwrap();
        assert!(used.used_evidence_tokens_est <= budget as f64);
        assert_eq!(used.max_evidence_tokens, budget);
        assert!(b.experimental && matches!(b.policy, Policy::GraphBudget));
    }
    // Stop reasons: the adaptive stop ends once the evidence looks complete.
    let b = s
        .build_context_tokens(Q3, graph_budget_defaults(), tokens(1300, true))
        .unwrap();
    assert_eq!(b.stop_reason, "evidence_complete");
    let b = s
        .build_context_tokens(Q3, graph_budget_defaults(), tokens(60, false))
        .unwrap();
    assert_eq!(b.stop_reason, "token_budget");
    let b = s
        .build_context_tokens(Q1, graph_budget_defaults(), tokens(1300, false))
        .unwrap();
    assert_eq!(b.stop_reason, "corpus_exhausted");
    // Default budgets: 900 tokens, 1300 adaptive; K = budget.max_passages.
    assert_eq!(TokenBudget::default().tokens(), 900);
    assert!(s
        .build_context_tokens(Q1, graph_budget_defaults(), tokens(0, false))
        .is_err());
    let two = RetrievalBudget {
        max_passages: 2,
        ..graph_budget_defaults()
    };
    let b = s.build_context(Q1, Policy::GraphBudget, two).unwrap();
    assert!(same(
        &delivered(&s, &b),
        &[rur(&[0, 1, 2]), str_(&[0, 1, 2])]
    ));
    // No signal at all.
    let b = s
        .build_context_tokens(
            "xylophone quartz",
            graph_budget_defaults(),
            tokens(400, false),
        )
        .unwrap();
    assert!(b.evidence.is_empty());
    assert_eq!(b.stop_reason, "no_retrieval_signal");
}

#[test]
fn max_context_words_is_a_separate_cap() {
    let s = river();
    let capped = RetrievalBudget {
        max_context_words: 20,
        ..graph_budget_defaults()
    };
    let b = s
        .build_context_tokens(Q1, capped, tokens(400, false))
        .unwrap();
    assert!(b.state.used_context_words <= 20);
    assert!(!b.evidence.is_empty());
    let words: usize = b
        .evidence
        .iter()
        .map(|e| e.citation.title.split_whitespace().count() + e.text.split_whitespace().count())
        .sum();
    assert_eq!(words, b.state.used_context_words);
}

#[test]
fn concise_reply_has_one_handle_per_note_and_marks_trimmed_notes() {
    let s = river();
    let b = s
        .build_context_tokens(Q1, graph_budget_defaults(), tokens(60, false))
        .unwrap();
    assert_eq!(
        crate::retrieval_log::concise_text(&b, 3, None),
        "[c3.1] Ruritania — Ruritania.md#L3-3 (2 of 3 sentences)\n\
         Ruritania is a small kingdom in central Europe. Its capital is Strelsau, seat of the court.\n\n\
         [c3.2] Strelsau — Strelsau.md#L3-3 (1 of 3 sentences)\n\
         Strelsau is an old city on the banks of the Elbe.\n\n\
         [c3.3] Elbe River — Elbe River.md#L3-3 (1 of 2 sentences)\n\
         The Elbe is one of the major rivers of central Europe.\n\n\
         stopped: token_budget; uncovered: flows, through"
    );
    // Skipped sentences are marked with " … "; a whole note has no count; lines
    // span the hull of the delivered sentences.
    let b = s
        .build_context_tokens(Q3, graph_budget_defaults(), tokens(30, false))
        .unwrap();
    assert_eq!(b.evidence.len(), 1);
    assert_eq!(
        b.evidence[0].text,
        "Ruritania is a small kingdom in central Europe. … King Rudolf V. Elphberg was crowned there in 1880."
    );
    let b = s
        .build_context_tokens(Q1, graph_budget_defaults(), tokens(120, false))
        .unwrap();
    let text = crate::retrieval_log::concise_text(&b, 4, None);
    assert!(text.contains(
        "[c4.3] Elbe River — Elbe River.md#L3-4\nThe Elbe is one of the major rivers of central Europe. It flows into the North Sea near Hamburg.\n\n"
    ));
    // detail=full: sentence granularity, spans with exact bytes, prize and the token budget.
    let full = crate::retrieval_log::full_value(&b, false).unwrap();
    let e = &full["evidence"][2];
    assert_eq!(e["granularity"], "sentences");
    assert_eq!(e["units"], json!({"delivered": 2, "total": 2}));
    let elbe = &s.notes[at(&s, "Elbe River.md")];
    let spans = e["spans"].as_array().unwrap();
    assert_eq!(spans.len(), 2);
    let (a, z) = (
        spans[0]["byte_start"].as_u64().unwrap() as usize,
        spans[1]["byte_end"].as_u64().unwrap() as usize,
    );
    assert_eq!(
        &elbe.text[a..z],
        "The Elbe is one of the major rivers of central Europe.\nIt flows into the North Sea near Hamburg."
    );
    assert_eq!(e["citation"]["byte_start"], a);
    assert_eq!(e["citation"]["line_end"], 4);
    assert!(e["prize"].as_f64().unwrap() > 0.0);
    assert_eq!(full["token_budget"]["max_evidence_tokens"], 120);
    assert!(
        full["token_budget"]["used_evidence_tokens_est"]
            .as_f64()
            .unwrap()
            <= 120.0
    );
    // Other policies' replies keep their exact shape.
    let other = crate::retrieval_log::full_value(
        &s.build_context(Q1, Policy::GraphNotebook, RetrievalBudget::default())
            .unwrap(),
        false,
    )
    .unwrap();
    assert!(other.get("token_budget").is_none());
    assert!(other["evidence"][0].get("spans").is_none());
}

#[test]
fn resolve_returns_sentence_spans_and_relocates_them_when_stale() {
    let dir = tempfile::tempdir().unwrap();
    let vault = crate::Vault::open(dir.path()).unwrap();
    vault
        .create(
            "Notes.md",
            "# Notes\n\nA first paragraph about apples.\n\nThe zircon mine opened in 1901. Nothing else.\n",
        )
        .unwrap();
    vault
        .create("Other.md", "# Other\n\nPears grow here.\n")
        .unwrap();
    let snapshot = vault.snapshot().unwrap();
    let b = snapshot
        .build_context_tokens("zircon mine", graph_budget_defaults(), tokens(60, false))
        .unwrap();
    let call = vault.log_retrieval("zircon mine", &b).unwrap();
    let handle = crate::retrieval_log::handle(call, 0);
    let log = vault.retrieval_log().unwrap();
    let reply = crate::retrieval_log::resolve(&log, &snapshot, &[handle.clone()]).unwrap();
    let record = &reply["records"][0];
    assert_eq!(record["status"], "current");
    let note = snapshot.note(&b.evidence[0].citation.note_id).unwrap();
    let spans = record["spans"].as_array().unwrap();
    let span = spans
        .iter()
        .find(|sp| {
            let (a, z) = (
                sp["byte_start"].as_u64().unwrap() as usize,
                sp["byte_end"].as_u64().unwrap() as usize,
            );
            &note.text[a..z] == "The zircon mine opened in 1901."
        })
        .expect("the zircon sentence");
    assert_eq!(span["line_start"], 5);
    assert!(record.get("current_spans").is_none());
    assert!(record.get("text").is_none());

    // Edit the first paragraph: the sentence's passage is unchanged, so it is found again.
    let edited = vault
        .save(
            &note.id,
            &note.revision,
            "# Notes\n\nA much longer first paragraph about apples and pears.\nIt has two lines now.\n\nThe zircon mine opened in 1901. Nothing else.\n",
        )
        .unwrap();
    let snapshot = vault.snapshot().unwrap();
    let reply = crate::retrieval_log::resolve(&log, &snapshot, &[handle.clone()]).unwrap();
    let record = &reply["records"][0];
    assert_eq!(record["status"], "stale");
    let k = spans.iter().position(|sp| sp == span).unwrap();
    let now = &record["current_spans"][k];
    assert_eq!(now["present"], true);
    let (a, z) = (
        now["byte_start"].as_u64().unwrap() as usize,
        now["byte_end"].as_u64().unwrap() as usize,
    );
    assert_eq!(&edited.text[a..z], "The zircon mine opened in 1901.");
    assert_eq!(now["line_start"], 6);
    // Edit the sentence itself: its passage is gone.
    let snapshot_note = snapshot.note(&note.id).unwrap();
    vault
        .save(
            &note.id,
            &snapshot_note.revision,
            "# Notes\n\nA first paragraph about apples.\n\nThe zircon mine closed in 1950.\n",
        )
        .unwrap();
    let snapshot = vault.snapshot().unwrap();
    let reply = crate::retrieval_log::resolve(&log, &snapshot, &[handle]).unwrap();
    assert_eq!(reply["records"][0]["current_spans"][k]["present"], false);
}
