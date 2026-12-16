//! graph_budget slice, stage 2: choose sentence units of the ranked notes
//! under an estimated-token budget (the prototype's `pack.pack_snip` with
//! its frozen settings, value `add`).
//!
//! Each ranked note j has a prize π_j (its stage-1 step score over the first
//! one, times decay^j). A unit's value is π_j·min(1, p) plus lam_q times the
//! idf share of the query terms it adds (an unopened note's title terms
//! count too); its cost is its estimated tokens plus one, plus the title's
//! when it opens the note. Greedy by value per token among the units that
//! still fit, then the best single unit (with its title) replaces the whole
//! greedy set when it alone is worth more: the usual fix that bounds the
//! knapsack loss. The adaptive stop ends early when the best ratio falls
//! below `tau`, or below `tau_done` once every query term is covered and the
//! opened notes are linked into one piece.

/// Query-term sets, one bit per query term (any number of terms).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Bits(Vec<u64>);
impl Bits {
    pub(super) fn new(terms: usize) -> Self {
        Self(vec![0; terms.div_ceil(64)])
    }
    pub(super) fn full(terms: usize) -> Self {
        let mut bits = Self::new(terms);
        for a in 0..terms {
            bits.set(a);
        }
        bits
    }
    pub(super) fn set(&mut self, a: usize) {
        self.0[a / 64] |= 1 << (a % 64);
    }
    pub(super) fn get(&self, a: usize) -> bool {
        self.0[a / 64] >> (a % 64) & 1 == 1
    }
    pub(super) fn union(&mut self, other: &Bits) {
        for (x, y) in self.0.iter_mut().zip(&other.0) {
            *x |= y;
        }
    }
    /// Some term of `self` is not in `other`.
    pub(super) fn any_outside(&self, other: &Bits) -> bool {
        self.0.iter().zip(&other.0).any(|(x, y)| x & !y != 0)
    }
    /// Σ weight[a] over the terms in `self` (or `self ∪ extra`) and not in
    /// `minus`, adding in term order as the prototype does.
    pub(super) fn weight(&self, extra: Option<&Bits>, minus: Option<&Bits>, weight: &[f64]) -> f64 {
        let mut sum = 0.0;
        for (word, &x) in self.0.iter().enumerate() {
            let mut x = x | extra.map_or(0, |e| e.0[word]);
            x &= !minus.map_or(0, |m| m.0[word]);
            while x != 0 {
                sum += weight[word * 64 + x.trailing_zeros() as usize];
                x &= x - 1;
            }
        }
        sum
    }
}

/// One ranked note as stage 2 sees it.
pub(super) struct Candidate {
    pub prize: f64,
    pub title_mask: Bits,
    /// Estimated tokens to open the note (its title).
    pub title_cost: f64,
    pub title_words: usize,
    /// Other candidates linked to this one, explicitly or by a mention edge.
    pub linked: Vec<usize>,
}
/// One sentence unit of a candidate, in document order.
pub(super) struct Unit {
    pub candidate: usize,
    /// Estimated tokens plus the separator.
    pub cost: f64,
    /// Evidence probability before the cap at 1.
    pub p: f64,
    pub mask: Bits,
    pub words: usize,
}
pub(super) struct Settings {
    /// Estimated-token budget B.
    pub budget: f64,
    /// Independent cap on delivered words (titles plus units).
    pub max_words: usize,
    pub lam_q: f64,
    pub tau: f64,
    pub tau_done: f64,
}
pub(super) struct Packed {
    /// Per unit: delivered.
    pub taken: Vec<bool>,
    /// Estimated tokens of what is delivered (the budget's measure).
    pub used: f64,
    pub stop: &'static str,
}

// Frozen unit probabilities (pack.PACK merged with frozen_config.json).
const TH0: f64 = 0.05;
const TH_LEAD: f64 = 0.6;
const TH_Q: f64 = 0.5;
const TH_BR: f64 = 0.3;
const TH_FRESH: f64 = 0.0;
/// Prize = (step score / first step score)^GAMMA · DECAY^rank.
const GAMMA: f64 = 1.0;
const DECAY: f64 = 0.6;

/// p of a unit: base, first unit of its note, idf share `qm` of the query
/// terms in it, links or mentions another candidate, adds a query term.
pub(super) fn unit_probability(first: bool, qm: f64, bridges: bool, fresh: bool) -> f64 {
    let flag = |b: bool| if b { 1.0 } else { 0.0 };
    TH0 + TH_LEAD * flag(first) + TH_Q * qm + TH_BR * flag(bridges) + TH_FRESH * flag(fresh)
}

/// Prizes of the ranked notes from their step scores.
pub(super) fn prizes(scores: &[f64]) -> Vec<f64> {
    let base = match scores.first() {
        Some(&s) if s > 0.0 => s,
        _ => 1.0,
    };
    scores
        .iter()
        .enumerate()
        .map(|(j, s)| {
            let mut v = (s / base).max(0.0);
            if GAMMA != 1.0 {
                v = v.powf(GAMMA);
            }
            v * DECAY.powf(j as f64)
        })
        .collect()
}

/// The opened candidates form one connected piece of `linked`.
fn one_piece(opened: &[bool], candidates: &[Candidate]) -> bool {
    let members: Vec<usize> = (0..opened.len()).filter(|&j| opened[j]).collect();
    let Some(&first) = members.first() else {
        return true;
    };
    let mut seen = vec![false; opened.len()];
    seen[first] = true;
    let mut stack = vec![first];
    while let Some(x) = stack.pop() {
        for &y in &candidates[x].linked {
            if opened[y] && !seen[y] {
                seen[y] = true;
                stack.push(y);
            }
        }
    }
    members.iter().all(|&j| seen[j])
}

/// Greedy packing plus the best-single fix. `om` is each query term's idf
/// share; `full` is the set of all query terms.
pub(super) fn pack(
    candidates: &[Candidate],
    units: &[Unit],
    om: &[f64],
    full: &Bits,
    settings: &Settings,
) -> Packed {
    let k = candidates.len();
    let n = units.len();
    let mut taken = vec![false; n];
    if k == 0 || n == 0 || settings.budget <= 0.0 {
        return Packed {
            taken,
            used: 0.0,
            stop: "corpus_exhausted",
        };
    }
    let mut opened = vec![false; k];
    let mut covered = Bits::new(om.len());
    let (mut used, mut total, mut words) = (0.0_f64, 0.0_f64, 0usize);
    let lam = settings.lam_q;
    let stop = loop {
        let rem = settings.budget - used;
        // (unit, ratio, cost, gain, words)
        let mut best: Option<(usize, f64, f64, f64, usize)> = None;
        let (mut over_tokens, mut over_words) = (false, false);
        for (i, u) in units.iter().enumerate() {
            if taken[i] {
                continue;
            }
            if u.cost > rem {
                over_tokens = true;
                continue;
            }
            let c = &candidates[u.candidate];
            let p = u.p.min(1.0);
            let mut gain = c.prize * p;
            let (mut cost, mut w, mut title) = (u.cost, u.words, None);
            if !opened[u.candidate] {
                title = Some(&c.title_mask);
                cost += c.title_cost;
                w += c.title_words;
            }
            if lam != 0.0 {
                gain += lam * u.mask.weight(title, Some(&covered), om);
            }
            if cost > rem || gain <= 0.0 {
                over_tokens |= cost > rem;
                continue;
            }
            if words + w > settings.max_words {
                over_words = true;
                continue;
            }
            let ratio = gain / cost;
            if best.is_none_or(|b| ratio > b.1) {
                best = Some((i, ratio, cost, gain, w));
            }
        }
        let Some((i, ratio, cost, gain, w)) = best else {
            break if over_tokens {
                "token_budget"
            } else if over_words {
                "context_budget"
            } else {
                "corpus_exhausted"
            };
        };
        if ratio < settings.tau {
            break "low_marginal_value";
        }
        if settings.tau_done != 0.0
            && ratio < settings.tau_done
            && opened.iter().any(|o| *o)
            && covered == *full
            && one_piece(&opened, candidates)
        {
            break "evidence_complete";
        }
        let j = units[i].candidate;
        if !opened[j] {
            covered.union(&candidates[j].title_mask);
            opened[j] = true;
        }
        covered.union(&units[i].mask);
        taken[i] = true;
        used += cost;
        total += gain;
        words += w;
    };
    // The best single unit with its title, if it alone is worth more.
    let mut single: Option<(f64, usize, f64)> = None;
    for (i, u) in units.iter().enumerate() {
        let c = &candidates[u.candidate];
        let cost = u.cost + c.title_cost;
        if cost > settings.budget || u.words + c.title_words > settings.max_words {
            continue;
        }
        let gain = c.prize * u.p.min(1.0) + lam * u.mask.weight(Some(&c.title_mask), None, om);
        if single.is_none_or(|s| gain > s.0) {
            single = Some((gain, i, cost));
        }
    }
    if let Some((gain, i, cost)) = single {
        if gain > total {
            taken = vec![false; n];
            taken[i] = true;
            used = cost;
        }
    }
    Packed { taken, used, stop }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(terms: usize, set: &[usize]) -> Bits {
        let mut b = Bits::new(terms);
        for &a in set {
            b.set(a);
        }
        b
    }
    fn candidate(prize: f64, title: Bits, title_cost: f64, linked: Vec<usize>) -> Candidate {
        Candidate {
            prize,
            title_mask: title,
            title_cost,
            title_words: 1,
            linked,
        }
    }
    fn unit(candidate: usize, cost: f64, p: f64, mask: Bits) -> Unit {
        Unit {
            candidate,
            cost,
            p,
            mask,
            words: 5,
        }
    }
    fn settings(budget: f64) -> Settings {
        Settings {
            budget,
            max_words: 6000,
            lam_q: 0.2,
            tau: 0.0,
            tau_done: 0.0,
        }
    }

    #[test]
    fn greedy_takes_value_per_token_then_fills_the_budget() {
        // Two query terms with idf shares 0.75 / 0.25.
        let om = [0.75, 0.25];
        let full = Bits::full(2);
        let cands = vec![
            candidate(1.0, bits(2, &[0]), 4.0, vec![1]),
            candidate(0.6, bits(2, &[]), 4.0, vec![0]),
        ];
        let units = vec![
            // Note 0: lead (p 0.65) and a weaker one.
            unit(0, 10.0, 0.65, bits(2, &[0])),
            unit(0, 10.0, 0.05, bits(2, &[])),
            // Note 1: holds the second term.
            unit(1, 6.0, 0.9, bits(2, &[1])),
        ];
        // Ratios, hand-computed:
        // step 1: u0 (1·0.65 + 0.2·0.75)/14 = 0.0571; u1 (0.05 + 0.15)/14 = 0.0143;
        //         u2 (0.6·0.9 + 0.2·0.25)/10 = 0.059 → u2 (note 1 opens, covers term 1).
        // step 2: u0 (0.65 + 0.15)/14 = 0.0571; u1 0.2/14 → u0 (opens note 0, 14 tokens).
        // step 3: u1 0.05/10 with 6 tokens left: does not fit → token_budget.
        let packed = pack(&cands, &units, &om, &full, &settings(30.0));
        assert_eq!(packed.taken, [true, false, true]);
        assert_eq!(packed.used, 10.0 + 14.0);
        assert_eq!(packed.stop, "token_budget");
        // With room for everything the greedy set holds all three units.
        let packed = pack(&cands, &units, &om, &full, &settings(100.0));
        assert_eq!(packed.taken, [true, true, true]);
        assert_eq!(packed.stop, "corpus_exhausted");
        assert_eq!(packed.used, 10.0 + 14.0 + 10.0);
    }

    #[test]
    fn best_single_unit_replaces_a_weaker_greedy_set() {
        let om = [1.0];
        let full = Bits::full(1);
        let cands = vec![
            candidate(1.0, bits(1, &[]), 2.0, vec![]),
            candidate(0.1, bits(1, &[]), 1.0, vec![]),
        ];
        // The big unit is the most valuable but its ratio (1.2/50) loses to the
        // cheap one (0.3/3); after the cheap one only 7 tokens are left.
        let units = vec![
            unit(0, 48.0, 1.0, bits(1, &[0])),
            unit(1, 2.0, 1.0, bits(1, &[0])),
        ];
        let packed = pack(&cands, &units, &om, &full, &settings(50.0));
        // Greedy total 0.1 + 0.2 = 0.3 < single 1.0 + 0.2 = 1.2: deliver the big unit alone.
        assert_eq!(packed.taken, [true, false]);
        assert_eq!(packed.used, 50.0);
        // A budget smaller than any title + unit delivers nothing.
        let packed = pack(&cands, &units, &om, &full, &settings(2.5));
        assert_eq!(packed.taken, [false, false]);
        assert_eq!(packed.used, 0.0);
        assert_eq!(packed.stop, "token_budget");
        // The word cap is a second, independent limit.
        let capped = Settings {
            max_words: 5,
            ..settings(50.0)
        };
        let packed = pack(&cands, &units, &om, &full, &capped);
        assert_eq!(packed.taken, [false, false]);
        assert_eq!(packed.stop, "context_budget");
    }

    #[test]
    fn adaptive_stop_needs_coverage_and_one_linked_piece() {
        let om = [0.5, 0.5];
        let full = Bits::full(2);
        let units = |extra_p: f64| {
            vec![
                unit(0, 10.0, 1.0, bits(2, &[0])),
                unit(1, 10.0, 1.0, bits(2, &[1])),
                // A low-value unit: ratio 0.6·extra_p/10.
                unit(1, 10.0, extra_p, bits(2, &[])),
            ]
        };
        let adaptive = |budget| Settings {
            tau: 0.0005,
            tau_done: 0.008,
            ..settings(budget)
        };
        // Linked notes, both terms covered after two units: the third unit's
        // ratio 0.6·0.1/10 = 0.006 < tau_done → evidence_complete.
        let linked = vec![
            candidate(1.0, bits(2, &[]), 0.0, vec![1]),
            candidate(0.6, bits(2, &[]), 0.0, vec![0]),
        ];
        let packed = pack(&linked, &units(0.1), &om, &full, &adaptive(100.0));
        assert_eq!(packed.taken, [true, true, false]);
        assert_eq!(packed.stop, "evidence_complete");
        // Not linked: the evidence is not one piece, so packing goes on.
        let apart = vec![
            candidate(1.0, bits(2, &[]), 0.0, vec![]),
            candidate(0.6, bits(2, &[]), 0.0, vec![]),
        ];
        let packed = pack(&apart, &units(0.1), &om, &full, &adaptive(100.0));
        assert_eq!(packed.taken, [true, true, true]);
        // Linked but a query term is uncovered: the third unit is taken too.
        let two = vec![
            unit(0, 10.0, 1.0, bits(2, &[0])),
            unit(1, 10.0, 1.0, bits(2, &[])),
            unit(1, 10.0, 0.1, bits(2, &[])),
        ];
        let packed = pack(&linked, &two, &om, &full, &adaptive(100.0));
        assert_eq!(packed.taken, [true, true, true]);
        // tau: a ratio below 0.0005 ends packing whatever the coverage.
        let packed = pack(&apart, &units(0.001), &om, &full, &adaptive(100.0));
        assert_eq!(packed.taken, [true, true, false]);
        assert_eq!(packed.stop, "low_marginal_value");
    }

    #[test]
    fn prizes_and_probabilities_use_the_frozen_settings() {
        let p = prizes(&[2.0, 1.0, -0.5]);
        assert_eq!(p, [1.0, 0.5 * 0.6, 0.0]);
        assert_eq!(prizes(&[0.0, 1.0])[1], 1.0 * 0.6);
        // th0 + th_lead + th_q·qm + th_br
        assert_eq!(
            unit_probability(true, 0.4, true, true),
            0.05 + 0.6 + 0.5 * 0.4 + 0.3
        );
        assert_eq!(unit_probability(false, 0.0, false, false), 0.05);
        let mut b = Bits::new(70);
        b.set(3);
        b.set(69);
        assert!(b.get(69) && !b.get(68));
        let w: Vec<f64> = (0..70).map(|a| a as f64).collect();
        assert_eq!(b.weight(None, None, &w), 72.0);
        assert_eq!(b.weight(None, Some(&bits(70, &[3])), &w), 69.0);
        assert!(b.any_outside(&bits(70, &[3])) && !b.any_outside(&b.clone()));
    }
}
