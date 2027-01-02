//! Repeat bars and endings over bars that are copies of one another. Among the ways of writing a piece,
//! the shortest is taken, counting each written bar and repeat (at a tie, the fewer bars); between
//! equally short ones, the one with the fewest ending brackets and passes to follow.

use std::ops::Range;

/// Costs of length, in units that outweigh any number of brackets and passes.
const UNIT: usize = 1 << 16;
const BAR_COST: usize = 2 * UNIT;
/// Just under a bar: a repeat that saves one is taken.
const REPEAT_COST: usize = BAR_COST - UNIT / 2;
/// Passes an ending can name.
const MAX_ENDING_PLAYS: usize = 8;
/// The longest pass looked for, in bars.
const MAX_LEN: usize = 64;
const MAX_PLAYS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Written {
    pub bar: usize,
    pub open: bool,
    /// Plays of the repeat closed here, 0 when none.
    pub close: u8,
    /// Bit `k` = plays on pass `k + 1`; 0 = every pass.
    pub ending: u8,
}

/// The bars of a repeat, each with the passes playing it.
type Section = Vec<(usize, u32)>;

#[derive(Clone)]
struct Repeat {
    bars: Vec<Written>,
    /// The close falls on an ending the last pass skips: the next bar takes it, as that pass's ending.
    skipped: bool,
    plays: usize,
    next: usize,
}

/// Adds the pass `bars[pass]`, as a shortest sequence holding both.
fn merge(keys: &[usize], section: &Section, pass: Range<usize>, bit: u32) -> Section {
    let same = |&(bar, _): &(usize, u32), other: usize| keys[bar] == keys[other];
    let new: Vec<usize> = pass.collect();
    let head = section.iter().zip(&new).take_while(|(s, &n)| same(s, n)).count();
    let tail = section[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(s, &n)| same(s, n)).count();
    let (a, b) = (&section[head..section.len() - tail], &new[head..new.len() - tail]);
    // Longest common subsequence of the differing middles.
    let width = b.len() + 1;
    let mut lcs = vec![0_u16; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i * width + j] = if same(&a[i], b[j]) { lcs[(i + 1) * width + j + 1] + 1 } else { lcs[(i + 1) * width + j].max(lcs[i * width + j + 1]) };
        }
    }
    let both = |&(bar, passes): &(usize, u32)| (bar, passes | bit);
    let mut out: Section = section[..head].iter().map(both).collect();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && same(&a[i], b[j]) {
            out.push(both(&a[i]));
            (i, j) = (i + 1, j + 1);
        } else if j == b.len() || (i < a.len() && lcs[(i + 1) * width + j] >= lcs[i * width + j + 1]) {
            out.push(a[i]);
            i += 1;
        } else {
            out.push((b[j], bit));
            j += 1;
        }
    }
    out.extend(section[section.len() - tail..].iter().map(both));
    out
}

/// What the reader allows a repeat to be.
#[derive(Clone, Copy)]
struct Limits {
    bars: usize,
    endings: usize,
}

/// `section` as a repeat played `plays` times, with its cost.
fn write(section: &Section, plays: usize, next: usize, limits: Limits) -> Option<(usize, Repeat)> {
    let all = (1_u32 << plays) - 1;
    let ending = |passes: u32| passes != all;
    if section.len() < limits.bars || ending(section.first()?.1) || (plays > MAX_ENDING_PLAYS && section.iter().any(|s| ending(s.1))) {
        return None;
    }
    // Endings longer than what the passes share are harder to read than the bars written out.
    let common = section.iter().filter(|s| !ending(s.1)).count();
    if (0..plays).any(|p| section.iter().filter(|s| s.1 & 1 << p != 0).count() > 2 * common) {
        return None;
    }
    // Two plays close after the first ending; more close once, on the last bar.
    let close = if plays == 2 { section.iter().rposition(|s| s.1 & 1 != 0)? } else { section.len() - 1 };
    let skipped = plays > 2 && section[close].1 & 1 << (plays - 1) == 0;
    // Guitar Pro reads an unmarked bar after an ending as part of it: there, a shared bar names every pass.
    let first = section.iter().position(|s| ending(s.1)).unwrap_or(section.len());
    let mark = |k: usize| if k < first { 0 } else { section[k].1 as u8 };
    let brackets = (first..section.len()).filter(|&k| k == first || mark(k - 1) != mark(k)).count() + usize::from(skipped);
    // A bar marked with every pass is no alternative.
    let alternates = (first..section.len()).filter(|&k| ending(section[k].1) && mark(k.wrapping_sub(1)) != mark(k)).count() + usize::from(skipped);
    if alternates > limits.endings {
        return None;
    }
    // What the reader has to follow: each bracket, and with endings each pass past the second.
    let follow = brackets + if brackets > 0 { plays - 2 } else { 0 };
    let bars = section.iter().enumerate().map(|(k, &(bar, _))| Written { bar, open: k == 0, close: if k == close && !skipped { plays as u8 } else { 0 }, ending: mark(k) }).collect();
    Some((BAR_COST * section.len() + REPEAT_COST + follow, Repeat { bars, skipped, plays, next }))
}

/// The repeats that can start at bar `i`: passes of one length, the last one possibly shorter.
fn repeats(keys: &[usize], i: usize, limits: Limits, mut found: impl FnMut(usize, Repeat)) {
    let n = keys.len();
    for len in (1..=MAX_LEN).filter(|len| i + len < n && keys[i + len] == keys[i]) {
        let mut section: Section = (i..i + len).map(|bar| (bar, 1)).collect();
        for plays in 2..=MAX_PLAYS {
            let (from, bit) = (i + (plays - 1) * len, 1 << (plays - 1));
            if from >= n || keys[from] != keys[i] {
                break;
            }
            for last in 1..=len.min(n - from) {
                if let Some((cost, r)) = write(&merge(keys, &section, from..from + last, bit), plays, from + last, limits) {
                    found(cost, r);
                }
            }
            if from + len > n {
                break;
            }
            section = merge(keys, &section, from..from + len, bit);
            if section.len() > 2 * len {
                break;
            }
        }
    }
}

/// The written score of bars with these `keys`: equal keys are copies of one bar.
pub(crate) fn compact(keys: &[usize], min_bars: usize, max_endings: usize) -> Vec<Written> {
    let limits = Limits { bars: min_bars, endings: max_endings };
    let n = keys.len();
    let plain = |bar| Written { bar, open: false, close: 0, ending: 0 };
    // The cost from each bar on, and the repeat starting there if that is cheaper than the bar alone.
    let mut best: Vec<(usize, Option<Repeat>)> = vec![(0, None); n + 1];
    for i in (0..n).rev() {
        let mut choice = (BAR_COST + best[i + 1].0, None);
        repeats(keys, i, limits, |cost, r| {
            let rest = match r.skipped {
                false => best[r.next].0,
                true if r.next < n => BAR_COST + best[r.next + 1].0,
                true => return,
            };
            if cost + rest < choice.0 {
                choice = (cost + rest, Some(r));
            }
        });
        best[i] = choice;
    }
    let (mut out, mut i) = (Vec::new(), 0);
    while i < n {
        match best[i].1.take() {
            None => {
                out.push(plain(i));
                i += 1;
            }
            Some(r) => {
                out.extend(r.bars);
                i = r.next;
                if r.skipped {
                    out.push(Written { close: r.plays as u8, ending: 1 << (r.plays - 1), ..plain(i) });
                    i += 1;
                }
            }
        }
    }
    out
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/export/compact.rs"]
mod tests;
