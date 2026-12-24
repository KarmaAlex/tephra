//! Fuzzy matching for the quick switcher and the command palette: every word of the query must
//! appear in the text (ignoring case), at a word start ideally; failing that, its characters in
//! order. How accents are written doesn't matter. Returns a cost (lower is better) and the byte
//! ranges to highlight.

use std::ops::Range;

use tephra_core::links::{composed, composed_parts};
use tephra_core::search::fold;

fn word_start(t: &str, i: usize) -> bool {
    i == 0 || t[..i].chars().next_back().is_some_and(|c| !c.is_alphanumeric())
}

/// The place in `text` of the range `r` of its composed form.
fn in_original(text: &str, r: &Range<usize>) -> Range<usize> {
    let (mut at, mut out) = (0, text.len()..text.len());
    for (i, part) in composed_parts(text) {
        if at <= r.start {
            out.start = i;
        }
        if at >= r.end {
            out.end = i;
            break;
        }
        at += part.len();
    }
    out
}

/// Cost of `query` against `text` (None = no match) and the matched ranges, sorted.
pub fn score(query: &str, text: &str) -> Option<(u32, Vec<Range<usize>>)> {
    let (query, name) = (&composed(query), composed(text));
    let t = fold(&name);
    let mut cost = 0u32;
    let mut ranges = Vec::new();
    for w in fold(query).split_whitespace() {
        // best occurrence: at the very start, then at a word start, then anywhere
        let mut best: Option<(u32, usize)> = None;
        for (i, _) in t.match_indices(w) {
            let c = if i == 0 { 0 } else if word_start(&t, i) { 1 } else { 3 };
            if best.is_none_or(|(b, _)| c < b) {
                best = Some((c, i));
            }
            if c == 0 {
                break;
            }
        }
        match best {
            Some((c, i)) => {
                cost += c;
                ranges.push(i..i + w.len());
            }
            None => {
                // characters in order; the more spread out, the worse
                let mut from = 0;
                let mut first = None;
                for ch in w.chars() {
                    let i = from + t[from..].find(ch)?;
                    first.get_or_insert(i);
                    ranges.push(i..i + ch.len_utf8());
                    from = i + ch.len_utf8();
                }
                let span = from - first.unwrap_or(0);
                cost += 8 + (span - w.len()).min(40) as u32;
            }
        }
    }
    // several words that appear together, as typed, beat the same words scattered
    let words: Vec<String> = fold(query).split_whitespace().map(String::from).collect();
    if words.len() > 1 && !t.contains(&words.join(" ")) {
        cost += 2;
    }
    if name != text {
        ranges = ranges.iter().map(|r| in_original(text, r)).collect();
    }
    ranges.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in ranges {
        match merged.last_mut() {
            Some(l) if r.start <= l.end => l.end = l.end.max(r.end),
            _ => merged.push(r),
        }
    }
    Some((cost, merged))
}

#[cfg(test)]
mod tests {
    use super::score;

    #[test]
    fn ranks_prefix_word_start_substring_then_subsequence() {
        let c = |q: &str, t: &str| score(q, t).map(|s| s.0);
        assert_eq!(c("sam", "sample note"), Some(0));
        assert_eq!(c("note", "The sample note"), Some(1));
        assert_eq!(c("mple", "The sample note"), Some(3));
        assert_eq!(c("sne", "The sample note"), Some(8 + 8), "s..n..e: 8 letters skipped");
        assert!(c("sn", "a short note") < c("sn", "the sample note"), "compact first");
        assert_eq!(c("xyz", "The sample note"), None);
        assert_eq!(c("", "anything"), Some(0));
        assert_eq!(c("caff", "Caffè"), Some(0));
        assert!(c("insert template", "Templates: Insert template") < c("insert template", "Templates: Insert current date"), "the phrase first");
        let (_, r) = score("sam note", "The sample note").unwrap();
        assert_eq!(r, vec![4..7, 11..15]);
        assert_eq!(c("sam note", "The sample note"), Some(4), "phrase: no penalty");
    }

    #[test]
    fn accents_match_however_they_are_written() {
        let (nfc, nfd) = ("Un caff\u{e8} nero", "Un caffe\u{300} nero");
        for (q, text) in [("caff\u{e8}", nfd), ("caffe\u{300}", nfc), ("caffe\u{300}", nfd), ("caff\u{e8}", nfc)] {
            let (cost, r) = score(q, text).unwrap();
            assert_eq!((cost, r.len()), (1, 1));
            assert_eq!(&text[r[0].clone()], text.split(' ').nth(1).unwrap(), "the letters of the text as it is");
        }
        assert_eq!(score("nero", nfd).map(|(_, r)| nfd[r[0].clone()].to_string()).as_deref(), Some("nero"));
    }
}
