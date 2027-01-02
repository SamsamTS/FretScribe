use super::*;

/// The written score of `bars` (one letter per bar) as `|: a b[1] c[2]:|2`.
fn written(bars: &str) -> String {
    limited(bars, 1, 8)
}

fn limited(bars: &str, min_bars: usize, max_endings: usize) -> String {
    let keys: Vec<usize> = bars.chars().filter(|c| !c.is_whitespace()).map(|c| c as usize).collect();
    let out = compact(&keys, min_bars, max_endings);
    // Every pass plays the bars back as they were.
    let mut played = Vec::new();
    let (mut k, mut open, mut pass) = (0, 0, 1);
    while k < out.len() {
        let w = out[k];
        if w.open && pass == 1 {
            open = k;
        }
        if w.ending == 0 || w.ending & 1 << (pass - 1) != 0 {
            played.push(keys[w.bar]);
        }
        if w.close > pass {
            (k, pass) = (open, pass + 1);
            continue;
        }
        if w.close > 0 {
            pass = 1;
        }
        k += 1;
    }
    assert_eq!(played, keys, "{out:?}");
    let text: Vec<String> = out
        .iter()
        .map(|w| {
            let ending: String = (0..8).filter(|b| w.ending >> b & 1 != 0).map(|b| (b + 1).to_string()).collect();
            let bar = char::from_u32(keys[w.bar] as u32).unwrap_or('?');
            let open = if w.open { "|: " } else { "" };
            let close = if w.close > 0 { format!(":|{}", w.close) } else { String::new() };
            let ending = if ending.is_empty() { ending } else { format!("[{ending}]") };
            format!("{open}{bar}{ending}{close}")
        })
        .collect();
    text.join(" ")
}

#[test]
fn copies_played_again_at_once_become_repeats() {
    assert_eq!(written("abab"), "|: a b:|2");
    assert_eq!(written("xababab y"), "x |: a b:|3 y");
    assert_eq!(written("aaa"), "|: a:|3");
    // A repeat that saves only one bar is still taken, unless it is too short for the limit.
    assert_eq!(written("aa"), "|: a:|2");
    assert_eq!(limited("aa", 2, 8), "a a");
    // A first ending.
    assert_eq!(written("abxab"), "|: a b x[1]:|2");
    assert_eq!(written("abxyzwab"), "a b x y z w a b");
}

#[test]
fn differing_bars_become_endings() {
    assert_eq!(written("abcd abce"), "|: a b c d[1]:|2 e");
    assert_eq!(written("abc abd"), "|: a b c[1]:|2 d");
    assert_eq!(written("abcd abce abcf"), "|: a b c d[1] e[2] f[3]:|3");
    // Endings in the middle, and a last pass that is shorter.
    assert_eq!(written("abcd abce abcd afcg"), "|: a b[123] f[4] c[1234] d[13] e[2] g[4]:|4");
    assert_eq!(written("abcde abcde abcf"), "|: a b c d[12] e[12] f[3]:|3");
}

#[test]
fn fewer_passes_win_between_layouts_of_one_length() {
    // Seven passes of two bars would be as long.
    assert_eq!(written("ab ac ab ad ab ac ae af"), "|: a b[123] e[4] a[1234] c[13] d[2] f[4]:|4");
}

#[test]
fn a_close_never_falls_on_an_ending_the_last_pass_skips() {
    // The bar after takes it, as the last ending.
    assert_eq!(written("abcd abcd abc x"), "|: a b c d[12] x[3]:|3");
}

#[test]
fn the_limit_on_endings_is_the_highest_pass_one_names() {
    assert_eq!(limited("abcd abce abcf", 1, 3), "|: a b c d[1] e[2] f[3]:|3");
    assert!(!limited("abcd abce abcf", 1, 2).contains("[3]"));
    assert!(!limited("abcd abce", 1, 1).contains('['));
    // Without endings the plays are not limited.
    assert_eq!(limited("aaaa", 1, 1), "|: a:|4");
}
