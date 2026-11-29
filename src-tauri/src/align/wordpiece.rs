//! BERT WordPiece tokenizer, as LaBSE uses it.
//!
//! Matches the `tokenizers` configuration the model ships with:
//! `BertNormalizer` (clean text, CJK ideographs split into single
//! characters, no lowercasing, accents kept), `BertPreTokenizer`
//! (whitespace and punctuation) and greedy longest-match WordPiece with
//! the `##` continuation prefix. Written here instead of pulling in the
//! `tokenizers` crate: this is all the aligner needs.

use std::collections::HashMap;

/// A word longer than this (in characters) becomes `[UNK]`.
const MAX_WORD_CHARS: usize = 100;

/// One token with its byte range in the original text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub id: u32,
    pub start: usize,
    pub end: usize,
}

pub struct WordPiece {
    vocab: HashMap<String, u32>,
    pub unk: u32,
    pub cls: u32,
    pub sep: u32,
}

impl WordPiece {
    /// `vocab.txt`: one token per line, the id is the line number.
    pub fn from_vocab(text: &str) -> anyhow::Result<Self> {
        let vocab: HashMap<String, u32> = text
            .lines()
            .enumerate()
            .map(|(i, t)| (t.to_string(), i as u32))
            .collect();
        let id = |t: &str| {
            vocab
                .get(t)
                .copied()
                .ok_or_else(|| anyhow::anyhow!("vocabulary has no {t}"))
        };
        Ok(Self {
            unk: id("[UNK]")?,
            cls: id("[CLS]")?,
            sep: id("[SEP]")?,
            vocab,
        })
    }

    /// The tokens of `text`, without `[CLS]` / `[SEP]`.
    pub fn tokenize(&self, text: &str) -> Vec<Token> {
        let mut out = Vec::new();
        for (start, end) in words(text) {
            self.word_pieces(text, start, end, &mut out);
        }
        out
    }

    fn word_pieces(&self, text: &str, start: usize, end: usize, out: &mut Vec<Token>) {
        let word = &text[start..end];
        let bounds: Vec<usize> = word
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(word.len()))
            .collect();
        let unk = Token {
            id: self.unk,
            start,
            end,
        };
        if bounds.len() - 1 > MAX_WORD_CHARS {
            out.push(unk);
            return;
        }
        let first = out.len();
        let mut s = 0;
        while s < bounds.len() - 1 {
            let mut found = None;
            for e in (s + 1..bounds.len()).rev() {
                let piece = &word[bounds[s]..bounds[e]];
                let key = if s == 0 {
                    std::borrow::Cow::Borrowed(piece)
                } else {
                    std::borrow::Cow::Owned(format!("##{piece}"))
                };
                if let Some(&id) = self.vocab.get(key.as_ref()) {
                    found = Some((id, e));
                    break;
                }
            }
            let Some((id, e)) = found else {
                // No piece fits: the whole word is unknown.
                out.truncate(first);
                out.push(unk);
                return;
            };
            out.push(Token {
                id,
                start: start + bounds[s],
                end: start + bounds[e],
            });
            s = e;
        }
    }
}

/// Byte ranges of the words BERT's normaliser and pre-tokeniser cut
/// `text` into: whitespace separates, punctuation marks and CJK
/// ideographs stand alone, control characters are dropped.
pub fn words(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut cur: Option<usize> = None;
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        if c.is_whitespace() || is_control(c) {
            if let Some(s) = cur.take() {
                out.push((s, i));
            }
        } else if is_punctuation(c) || is_cjk_ideograph(c) {
            if let Some(s) = cur.take() {
                out.push((s, i));
            }
            out.push((i, end));
        } else if cur.is_none() {
            cur = Some(i);
        }
    }
    if let Some(s) = cur {
        out.push((s, text.len()));
    }
    out
}

fn is_control(c: char) -> bool {
    c == '\0'
        || c == '\u{fffd}'
        || (c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2064}' | '\u{feff}')
}

/// BERT counts ASCII symbols and Unicode punctuation (category P).
fn is_punctuation(c: char) -> bool {
    static P: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^\p{P}$").expect("valid pattern"));
    c.is_ascii_punctuation() || (!c.is_ascii() && P.is_match(c.encode_utf8(&mut [0; 4])))
}

fn is_cjk_ideograph(c: char) -> bool {
    matches!(c,
        '\u{4e00}'..='\u{9fff}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{20000}'..='\u{2a6df}'
        | '\u{2a700}'..='\u{2b73f}'
        | '\u{2b740}'..='\u{2b81f}'
        | '\u{2b820}'..='\u{2ceaf}'
        | '\u{f900}'..='\u{faff}'
        | '\u{2f800}'..='\u{2fa1f}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wp() -> WordPiece {
        let vocab = [
            "[PAD]", "[UNK]", "[CLS]", "[SEP]", "I", "study", "Eng", "##lish", "every", "day", ".",
            "勉", "強", "して", "##い", "##ます", "。", "un", "##aff", "##able",
        ];
        WordPiece::from_vocab(&vocab.join("\n")).unwrap()
    }

    fn pieces(w: &WordPiece, text: &str) -> Vec<String> {
        w.tokenize(text)
            .iter()
            .map(|t| format!("{}:{}", t.id, &text[t.start..t.end]))
            .collect()
    }

    #[test]
    fn splits_words_punctuation_and_subwords() {
        let w = wp();
        assert_eq!(
            pieces(&w, "I study English every day."),
            ["4:I", "5:study", "6:Eng", "7:lish", "8:every", "9:day", "10:."]
        );
        assert_eq!(pieces(&w, "unaffable"), ["17:un", "18:aff", "19:able"]);
    }

    #[test]
    fn ideographs_stand_alone_and_kana_runs_use_pieces() {
        let w = wp();
        assert_eq!(
            pieces(&w, "勉強しています。"),
            ["11:勉", "12:強", "13:して", "14:い", "15:ます", "16:。"]
        );
    }

    #[test]
    fn unknown_words_become_one_unk_with_the_word_range() {
        let w = wp();
        assert_eq!(pieces(&w, "I zzz"), ["4:I", "1:zzz"]);
        let long = "a".repeat(MAX_WORD_CHARS + 1);
        assert_eq!(w.tokenize(&long).len(), 1);
    }

    #[test]
    fn unicode_punctuation_splits_words() {
        // Arabic comma / question mark, Devanagari danda, CJK and fullwidth marks.
        assert_eq!(words("كيف،حالك؟"), [(0, 6), (6, 8), (8, 16), (16, 18)]);
        assert_eq!(words("नमस्ते।"), [(0, 18), (18, 21)]);
        assert_eq!(words("はい、！"), [(0, 6), (6, 9), (9, 12)]);
        assert!(is_punctuation('+') && !is_punctuation('a') && !is_punctuation('あ'));
    }

    #[test]
    fn whitespace_and_controls_only_separate() {
        assert_eq!(words(" a\u{200b}b\tc "), [(1, 2), (5, 6), (7, 8)]);
        assert_eq!(words("x、y"), [(0, 1), (1, 4), (4, 5)]);
    }
}
