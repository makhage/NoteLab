//! MCP speed slice: run independent per-item work on a few threads.

/// From this many items the work is split across threads.
const PARALLEL_FROM: usize = 1024;
/// Beyond about four threads, stat calls and parsing stop scaling here.
const MAX_WORKERS: usize = 4;

/// `items.iter().map(work).collect()`, on up to four scoped threads when
/// there are many items. Results keep the input order; a panic in `work`
/// propagates.
pub(crate) fn map<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    map_with(items, || (), |_, item| work(item))
}

/// How many threads parallel work uses here.
fn workers() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(MAX_WORKERS)
}

/// `map` with a scratch value per thread, made by `init`.
pub(crate) fn map_with<T: Sync, R: Send, S>(
    items: &[T],
    init: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, &T) -> R + Sync,
) -> Vec<R> {
    let workers = workers();
    if items.len() < PARALLEL_FROM || workers < 2 {
        let mut scratch = init();
        return items.iter().map(|item| work(&mut scratch, item)).collect();
    }
    let chunk = items.len().div_ceil(workers);
    let (init, work) = (&init, &work);
    std::thread::scope(|scope| {
        let handles: Vec<_> = items
            .chunks(chunk)
            .map(|part| {
                scope.spawn(move || {
                    let mut scratch = init();
                    part.iter()
                        .map(|item| work(&mut scratch, item))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn keeps_order_above_and_below_the_threshold() {
        for n in [0, 3, super::PARALLEL_FROM - 1, super::PARALLEL_FROM, 5000] {
            let items: Vec<usize> = (0..n).collect();
            assert_eq!(
                super::map(&items, |x| x * 2),
                items.iter().map(|x| x * 2).collect::<Vec<_>>()
            );
        }
    }
}
