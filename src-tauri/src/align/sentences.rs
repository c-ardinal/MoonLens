//! Sentence groups of a text and its translation that say the same
//! thing, so tokens are matched within their own sentences instead of
//! across the whole text (where look-alike words and function words far
//! apart link up: "デカルト" ↔ Descartes / Desargues / Cartes).

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// Most sentences on one side of a group.
const MAX_GROUP: usize = 6;
/// Cost per sentence merged beyond 1 ↔ 1, in average coarse links per
/// sentence: a group grows only when the links it gains outweigh a
/// typical sentence's worth (stray look-alike links do not). Measured
/// in the phrase-alignment development record.
const MERGE_WEIGHT: f32 = 1.0;

/// Non-blank sentences (byte ranges). A single line break is a wrapped
/// line (OCR, fixed-width text), not a sentence end; a blank line is.
pub fn sentences(text: &str) -> Vec<Range<usize>> {
    let unwrapped = unwrap_lines(text);
    unwrapped
        .split_sentence_bound_indices()
        .map(|(start, s)| start..start + s.len())
        .filter(|r| !text[r.clone()].trim().is_empty())
        .collect()
}

/// `text` with every lone `\n` (and its `\r`) turned into a space; byte
/// offsets are kept.
fn unwrap_lines(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        let lone = |at: usize| {
            let prev = bytes[..at].iter().rev().find(|&&b| b != b'\r');
            let next = bytes[at + 1..].iter().find(|&&b| b != b'\r');
            prev.is_some_and(|&b| b != b'\n') && next.is_some_and(|&b| b != b'\n')
        };
        match c {
            '\n' if lone(i) => out.push(' '),
            '\r' if bytes.get(i + 1) == Some(&b'\n') && lone(i + 1) => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

/// Index of the sentence containing byte `at`, if any.
pub fn sentence_of(sentences: &[Range<usize>], at: usize) -> Option<usize> {
    let i = sentences.partition_point(|r| r.end <= at);
    sentences.get(i).filter(|r| r.contains(&at)).map(|_| i)
}

/// Groups of source sentences and translation sentences (index ranges)
/// in order, covering both sides, chosen to keep the most `links`
/// (source sentence, translation sentence) inside a group.
///
/// Sentences after the last linked one on either side (beyond what the
/// coarse pass saw) join the final group. `None` when no grouping fits.
pub fn group(
    links: &[(usize, usize)],
    n: usize,
    m: usize,
) -> Option<Vec<(Range<usize>, Range<usize>)>> {
    if n == 0 || m == 0 {
        return None;
    }
    let seen_a = links
        .iter()
        .map(|l| l.0 + 1)
        .max()
        .unwrap_or(0)
        .max(1)
        .min(n);
    let seen_b = links
        .iter()
        .map(|l| l.1 + 1)
        .max()
        .unwrap_or(0)
        .max(1)
        .min(m);
    let (n0, m0) = (seen_a, seen_b);
    // Prefix sums of link counts over the linked part.
    let mut sum = vec![0f32; (n0 + 1) * (m0 + 1)];
    let at = |i: usize, j: usize| i * (m0 + 1) + j;
    for &(i, j) in links {
        if i < n0 && j < m0 {
            sum[at(i + 1, j + 1)] += 1.0;
        }
    }
    for i in 1..=n0 {
        for j in 1..=m0 {
            sum[at(i, j)] += sum[at(i - 1, j)] + sum[at(i, j - 1)] - sum[at(i - 1, j - 1)];
        }
    }
    let rect = |i0: usize, i1: usize, j0: usize, j1: usize| {
        sum[at(i1, j1)] - sum[at(i0, j1)] - sum[at(i1, j0)] + sum[at(i0, j0)]
    };
    let merge_cost = MERGE_WEIGHT * links.len().max(1) as f32 / (n0 + m0) as f32;
    let mut best = vec![f32::NEG_INFINITY; (n0 + 1) * (m0 + 1)];
    let mut back = vec![(0usize, 0usize); (n0 + 1) * (m0 + 1)];
    best[at(0, 0)] = 0.0;
    for i in 0..n0 {
        for j in 0..m0 {
            let here = best[at(i, j)];
            if here == f32::NEG_INFINITY {
                continue;
            }
            for di in 1..=MAX_GROUP.min(n0 - i) {
                for dj in 1..=MAX_GROUP.min(m0 - j) {
                    let v = here + rect(i, i + di, j, j + dj) - merge_cost * (di + dj - 2) as f32;
                    if v > best[at(i + di, j + dj)] {
                        best[at(i + di, j + dj)] = v;
                        back[at(i + di, j + dj)] = (i, j);
                    }
                }
            }
        }
    }
    if best[at(n0, m0)] == f32::NEG_INFINITY {
        return None;
    }
    let mut out = Vec::new();
    let mut cur = (n0, m0);
    while cur != (0, 0) {
        let prev = back[at(cur.0, cur.1)];
        out.push((prev.0..cur.0, prev.1..cur.1));
        cur = prev;
    }
    out.reverse();
    if let Some(last) = out.last_mut() {
        last.0.end = n;
        last.1.end = m;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts<'a>(text: &'a str, r: &[Range<usize>]) -> Vec<&'a str> {
        r.iter().map(|r| text[r.clone()].trim()).collect()
    }

    #[test]
    fn wrapped_lines_stay_in_one_sentence() {
        let t = "We may consider Descartes as the first of the modern school of\nmathematics. René Descartes was born\nnear Tours.\n\nNew paragraph";
        assert_eq!(
            texts(t, &sentences(t)),
            [
                "We may consider Descartes as the first of the modern school of\nmathematics.",
                "René Descartes was born\nnear Tours.",
                "New paragraph"
            ]
        );
        let ja = "デカルトを先駆けと見なす。ルネは\r\n生まれた。";
        assert_eq!(
            texts(ja, &sentences(ja)),
            ["デカルトを先駆けと見なす。", "ルネは\r\n生まれた。"]
        );
    }

    #[test]
    fn sentence_of_finds_the_containing_range() {
        let s = [0..5, 6..10];
        assert_eq!(sentence_of(&s, 0), Some(0));
        assert_eq!(sentence_of(&s, 5), None);
        assert_eq!(sentence_of(&s, 9), Some(1));
        assert_eq!(sentence_of(&s, 10), None);
    }

    #[test]
    fn groups_follow_the_links() {
        // Source sentence 1 was translated as two sentences (1, 2).
        let links = [(0, 0), (0, 0), (1, 1), (1, 2), (1, 2), (2, 3), (2, 3)];
        assert_eq!(
            group(&links, 3, 4).unwrap(),
            [(0..1, 0..1), (1..2, 1..3), (2..3, 3..4)]
        );
    }

    #[test]
    fn a_stray_link_does_not_merge_sentences() {
        // One look-alike link from sentence 0 to sentence 2 only.
        let links = [
            (0, 0),
            (0, 0),
            (0, 0),
            (0, 2),
            (1, 1),
            (1, 1),
            (2, 2),
            (2, 2),
        ];
        assert_eq!(
            group(&links, 3, 3).unwrap(),
            [(0..1, 0..1), (1..2, 1..2), (2..3, 2..3)]
        );
    }

    #[test]
    fn sentences_past_the_coarse_links_join_the_last_group() {
        let links = [(0, 0), (1, 1)];
        assert_eq!(group(&links, 4, 3).unwrap(), [(0..1, 0..1), (1..4, 1..3)]);
        assert_eq!(group(&[], 2, 2).unwrap(), [(0..2, 0..2)]);
    }
}
