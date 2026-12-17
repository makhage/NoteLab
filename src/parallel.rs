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

/// `items.into_iter().map(work).collect()`, on up to four scoped threads when
/// there are many items. Each thread consumes its own part, so no item has to
/// be cloned for `work`. Results keep the input order.
pub(crate) fn map_owned<T: Send, R: Send>(items: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    let workers = workers();
    if items.len() < PARALLEL_FROM || workers < 2 {
        return items.into_iter().map(work).collect();
    }
    let chunk = items.len().div_ceil(workers);
    let mut parts: Vec<Vec<T>> = Vec::with_capacity(workers);
    let mut items = items;
    while items.len() > chunk {
        let rest = items.split_off(chunk);
        parts.push(std::mem::replace(&mut items, rest));
    }
    parts.push(items);
    let work = &work;
    std::thread::scope(|scope| {
        let handles: Vec<_> = parts
            .into_iter()
            .map(|part| scope.spawn(move || part.into_iter().map(work).collect::<Vec<_>>()))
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
    fn owned_map_keeps_order_and_consumes_each_item_once() {
        for n in [
            0,
            3,
            super::PARALLEL_FROM - 1,
            super::PARALLEL_FROM,
            5000,
            5001,
        ] {
            let items: Vec<String> = (0..n).map(|i| i.to_string()).collect();
            let expected: Vec<usize> = (0..n).map(|i| i * 2).collect();
            let got = super::map_owned(items, |s| s.parse::<usize>().unwrap() * 2);
            assert_eq!(got, expected, "{n} items");
        }
    }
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
