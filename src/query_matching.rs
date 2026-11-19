//! Which notes a query keeps, without ranking, counting or snippets. The
//! graph view's filter and groups need only membership, so this reads each
//! note once (stopping at the first deciding match), where `search` reads
//! the notes it keeps a second time to collect every match.
use super::*;

/// The notes a query keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Matched {
    /// One flag per note, in the order given.
    pub notes: Vec<bool>,
    /// The pattern-matching budget ran out before every note was read; the
    /// notes not read count as not kept.
    pub stopped_early: bool,
}
impl Matched {
    pub fn count(&self) -> usize {
        self.notes.iter().filter(|k| **k).count()
    }
}

/// Run `query` over `notes` for membership only. `corpus` should have been
/// synced with the same notes (a stale one is replaced for this call). An
/// empty query keeps nothing. Notebooks with at least `limits.parallel_from`
/// notes are read on several threads; `limits.budget` bounds pattern work.
/// The result matches `search` with an unlimited `max_notes`.
pub fn matching(
    query: &Query,
    notes: &[Note],
    corpus: &Corpus,
    limits: &Limits,
) -> Result<Matched, QueryError> {
    let mut out = Matched {
        notes: vec![false; notes.len()],
        stopped_early: false,
    };
    let Some(root) = query.root() else {
        return Ok(out);
    };
    let temporary;
    let corpus = if corpus.aligned(notes) {
        corpus
    } else {
        temporary = Corpus::new(notes);
        &temporary
    };
    let order: Vec<usize> = (0..notes.len()).collect();
    let threads = if notes.len() >= limits.parallel_from {
        std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
    } else {
        1
    };
    let (parts, _) = in_parts(&order, threads, &limits.budget, |part, budget| {
        let mut kept = Vec::new();
        for &i in part {
            match Cx::new(&notes[i], &corpus.docs[i]).eval(root, Field::Any, None, budget, None) {
                Ok(true) => kept.push(i),
                Ok(false) => {}
                Err(stop) => return (kept, Some(stop)),
            }
        }
        (kept, None)
    });
    for (kept, stop) in parts {
        match stop {
            Some(Stop::TooComplex) => return Err(QueryError::plain(TOO_COMPLEX)),
            Some(Stop::Exhausted) => out.stopped_early = true,
            None => {}
        }
        for i in kept {
            out.notes[i] = true;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes() -> Vec<Note> {
        (0..40)
            .map(|i| {
                let tag = ["#work", "#home", "#work/deep"][i % 3];
                Note::new(
                    format!("n{i:02}"),
                    format!("{}/N{i:02}.md", ["Work", "Home"][i % 2]),
                    format!("# Note {i}\n\nSome {tag} text with apple{}\n", i % 5),
                )
            })
            .collect()
    }

    #[test]
    fn membership_equals_search_on_every_thread_count() {
        let notes = notes();
        let corpus = Corpus::new(&notes);
        let unlimited = Limits {
            max_notes: usize::MAX - 1,
            ..Limits::default()
        };
        for source in [
            "apple1",
            "tag:#work",
            "path:Home -apple2",
            "\"note 1\" OR /apple[34]/",
            "[missing]",
            "file:N0",
        ] {
            let query = Query::parse(source).unwrap();
            let expected: Vec<bool> = {
                let hits = search(&query, &notes, &corpus, &unlimited).unwrap();
                let ids: Vec<_> = hits.hits.iter().map(|h| h.note.id.as_str()).collect();
                notes.iter().map(|n| ids.contains(&n.id.as_str())).collect()
            };
            for parallel_from in [1, usize::MAX] {
                let limits = Limits {
                    parallel_from,
                    ..Limits::default()
                };
                let got = matching(&query, &notes, &corpus, &limits).unwrap();
                assert_eq!(got.notes, expected, "{source} ({parallel_from})");
                assert!(!got.stopped_early);
            }
        }
        // An empty query keeps nothing; a stale corpus is not trusted.
        let empty = matching(
            &Query::parse("  ").unwrap(),
            &notes,
            &corpus,
            &Limits::default(),
        );
        assert_eq!(empty.unwrap().count(), 0);
        let stale = Corpus::new(&notes[..3]);
        let query = Query::parse("tag:#home").unwrap();
        assert_eq!(
            matching(&query, &notes, &stale, &Limits::default())
                .unwrap()
                .count(),
            13
        );
    }

    #[test]
    fn pattern_work_is_bounded_and_reported() {
        let notes = notes();
        let corpus = Corpus::new(&notes);
        let tiny = Limits {
            budget: Budget {
                remaining: 50,
                per_attempt: 100_000,
            },
            ..Limits::default()
        };
        let query = Query::parse("/a.*e.*x/").unwrap();
        let got = matching(&query, &notes, &corpus, &tiny).unwrap();
        assert!(got.stopped_early);
        assert_eq!(got.count(), 0);
    }
}
