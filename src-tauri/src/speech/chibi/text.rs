//! Japanese text -> what chibi-tts reads: sentences, and layer 1 of
//! chibi-yomi turned into the model's ids and pitch marks.
//!
//! A port of the parts of chibi-runtime's `js/frontend.js` (itself a
//! port of the Python `chibi_tts.text` and `chibi_tts.speak`) that a
//! reader of chibi-yomi needs: `sentences`, `finished`, `shorter` and
//! `fromLayer1` with its rule devoice-v2. Keep the behaviour alike.

use std::collections::{HashMap, HashSet};

const PAD: &str = "<pad>";
const BOS: &str = "<bos>";
const EOS: &str = "<eos>";
const SP: &str = "<sp>";
const UNK: &str = "<unk>";
const PUNCTUATION: [&str; 3] = ["_", "?", "!"];

/// Pitch of a mora in layer 1: 0 none, 1 low, 2 high, 3 high with a
/// fall after it.
const HIGH: u8 = 2;
const FALL: u8 = 3;

const MORA_END: [&str; 12] = ["a", "i", "u", "e", "o", "A", "I", "U", "E", "O", "N", "cl"];
const VOICELESS_ONSETS: [&str; 15] = [
    "k", "s", "t", "h", "p", "f", "sh", "ch", "ts", "ky", "hy", "py", "fy", "ty", "kw",
];
const FRICATIVES: [&str; 6] = ["s", "sh", "h", "f", "hy", "fy"];

fn is_boundary(s: &str) -> bool {
    s == SP || s == EOS || PUNCTUATION.contains(&s)
}

fn is_final(s: &str) -> bool {
    s == EOS || PUNCTUATION.contains(&s)
}

/// One piece of speech as the model takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Utterance {
    pub ids: Vec<usize>,
    pub stress: Vec<usize>,
}

/// The model's symbol inventory, in id order.
pub struct Symbols {
    id: HashMap<String, usize>,
    phones: HashSet<String>,
}

impl Symbols {
    pub fn new(symbols: &[String]) -> Self {
        let specials = [PAD, BOS, EOS, SP, UNK, "_", "?", "!"];
        Self {
            id: symbols
                .iter()
                .enumerate()
                .map(|(i, s)| (s.clone(), i))
                .collect(),
            phones: symbols
                .iter()
                .filter(|s| !specials.contains(&s.as_str()))
                .cloned()
                .collect(),
        }
    }

    /// Layer 1 (symbols from `<bos>` to `<eos>`, the pitch of each)
    /// -> what a model with `pitch_levels` pitch values reads. `None`
    /// when there is nothing to pronounce.
    pub fn from_layer1(
        &self,
        layer: &[String],
        pitch: &[u8],
        pitch_levels: usize,
    ) -> Option<Utterance> {
        if layer.len() != pitch.len() {
            return None;
        }
        let named: Vec<&str> = layer
            .iter()
            .map(|s| {
                if self.id.contains_key(s) {
                    s.as_str()
                } else {
                    UNK
                }
            })
            .collect();
        if !named.iter().any(|s| self.phones.contains(*s) || *s == UNK) {
            return None;
        }
        let stress = pitch
            .iter()
            .map(|&p| {
                if pitch_levels == 4 || p != FALL {
                    p as usize
                } else {
                    HIGH as usize
                }
            })
            .collect();
        let ids = self
            .devoice(&named, pitch)
            .iter()
            .map(|s| self.id.get(s.as_str()).copied())
            .collect::<Option<Vec<_>>>()?;
        Some(Utterance { ids, stress })
    }

    /// Rule devoice-v2 (`chibi_tts.text.devoice`): the close vowels
    /// between voiceless consonants are written in capitals.
    fn devoice(&self, symbols: &[&str], pitch: &[u8]) -> Vec<String> {
        struct Mora<'a> {
            onset: Vec<&'a str>,
            end: usize,
            pitch: u8,
            after: &'a str,
        }
        let mut morae: Vec<Mora> = Vec::new();
        let mut onset: Vec<&str> = Vec::new();
        for (i, &s) in symbols.iter().enumerate() {
            if is_boundary(s) {
                if let Some(last) = morae.last_mut() {
                    if last.after.is_empty() || last.after == SP {
                        last.after = s;
                    }
                }
                continue;
            }
            if MORA_END.contains(&s) {
                morae.push(Mora {
                    onset: std::mem::take(&mut onset),
                    end: i,
                    pitch: pitch[i],
                    after: "",
                });
            } else if self.phones.contains(s) {
                onset.push(s);
            }
        }
        // Only the morae marked here change, so the rule reads the
        // symbols as they came.
        let candidate = |m: &Mora| {
            (symbols[m.end] == "i" || symbols[m.end] == "u")
                && m.onset.last().is_some_and(|o| VOICELESS_ONSETS.contains(o))
        };
        let can_go = |k: usize| {
            let m = &morae[k];
            if is_final(m.after) || k + 1 == morae.len() {
                return m.onset.last() == Some(&"s") && symbols[m.end] == "u";
            }
            let next = &morae[k + 1];
            m.pitch != FALL
                && symbols[next.end] != "cl"
                && next
                    .onset
                    .first()
                    .is_some_and(|o| VOICELESS_ONSETS.contains(o))
        };
        let mut done = vec![false; morae.len()];
        let mut k = 0;
        while k < morae.len() {
            if !candidate(&morae[k]) || (k > 0 && done[k - 1]) || !can_go(k) {
                k += 1;
                continue;
            }
            if k + 1 < morae.len() {
                let next = &morae[k + 1];
                if !is_final(morae[k].after)
                    && next.onset.first().is_some_and(|o| FRICATIVES.contains(o))
                    && candidate(next)
                    && can_go(k + 1)
                {
                    done[k + 1] = true;
                    k += 2;
                    continue;
                }
            }
            done[k] = true;
            k += 1;
        }
        let mut out: Vec<String> = symbols.iter().map(|s| s.to_string()).collect();
        for (m, d) in morae.iter().zip(&done) {
            if *d {
                out[m.end] = out[m.end].to_uppercase();
            }
        }
        out
    }
}

const ENDS: &str = "。．！？!?…";
const OPENING: &str = "「『（(【〈《“‘";
const CLOSING: &str = "」』）)】〉》\"'”’";

fn is_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

fn has_word(s: &str) -> bool {
    s.chars().any(char::is_alphanumeric)
}

/// A full-width ． between two digits (１．５) is a decimal point.
fn decimal_point(chars: &[char], i: usize) -> bool {
    chars[i] == '．'
        && i > 0
        && i + 1 < chars.len()
        && chars[i - 1].is_numeric()
        && chars[i + 1].is_numeric()
}

/// Runs of white space as one space, none at the ends.
fn squeeze(line: &str) -> String {
    line.split(is_space)
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Sentences end after 。！？ (or ． ! ? …) outside brackets, together
/// with the closing brackets and marks right after them; line breaks
/// end one too.
pub fn sentences(text: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for line in text.split(['\r', '\n']) {
        let chars: Vec<char> = squeeze(line).chars().collect();
        let (mut current, mut depth, mut ended) = (String::new(), 0usize, false);
        for (i, &c) in chars.iter().enumerate() {
            if ended && (CLOSING.contains(c) || ENDS.contains(c)) {
                if let Some(last) = parts.last_mut() {
                    last.push(c);
                }
                continue;
            }
            ended = false;
            current.push(c);
            if OPENING.contains(c) {
                depth += 1;
            } else if CLOSING.contains(c) && depth > 0 {
                depth -= 1;
            } else if ENDS.contains(c) && depth == 0 && !decimal_point(&chars, i) {
                parts.push(std::mem::take(&mut current));
                ended = true;
            }
        }
        if !current.trim().is_empty() {
            parts.push(current);
        }
    }
    let mut merged: Vec<String> = Vec::new();
    for part in parts {
        match merged.last_mut() {
            Some(last) if !has_word(&part) => last.push_str(&part),
            _ => merged.push(part),
        }
    }
    merged
        .into_iter()
        .filter(|p| has_word(p))
        .map(|p| p.trim().to_string())
        .collect()
}

/// 。 is added when the text ends without a final mark.
pub fn finished(text: &str) -> String {
    let body = text.trim_end_matches(is_space);
    match body.chars().rev().find(|c| !CLOSING.contains(*c)) {
        None => text.to_string(),
        Some(c) if ENDS.contains(c) || "、，,".contains(c) => text.to_string(),
        Some(_) => format!("{body}。"),
    }
}

/// Smaller pieces: after 、 and the like, else two halves by characters.
pub fn shorter(text: &str) -> Vec<String> {
    let pieces: Vec<String> = text
        .split_inclusive(['、', '，', ',', '；', ';', '：', ':'])
        .map(str::to_string)
        .collect();
    if pieces.len() > 1 {
        return pieces;
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.len() < 2 {
        return Vec::new();
    }
    let half = chars.len().div_ceil(2);
    vec![
        chars[..half].iter().collect(),
        chars[half..].iter().collect(),
    ]
}

/// Scales `audio` down where it peaks above 0.99, so that it does not
/// clip.
pub fn limit_peak(audio: &mut [f32]) {
    const PEAK: f32 = 0.99;
    let loudest = audio.iter().fold(0f32, |m, v| m.max(v.abs()));
    if loudest > PEAK {
        let scale = PEAK / loudest;
        audio.iter_mut().for_each(|v| *v *= scale);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn symbols() -> Symbols {
        let names = [
            PAD, BOS, EOS, SP, UNK, "_", "?", "!", "a", "i", "u", "e", "o", "N", "cl", "k", "s",
            "t", "sh", "d", "m", "n", "w", "I", "U",
        ];
        Symbols::new(&names.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    fn layer(s: &str) -> Vec<String> {
        s.split(' ').map(str::to_string).collect()
    }

    #[test]
    fn sentences_split_after_ends_outside_brackets() {
        assert_eq!(
            sentences("今日は晴れ。「行こう！」と言った。\n次の行"),
            ["今日は晴れ。", "「行こう！」と言った。", "次の行"]
        );
        assert_eq!(sentences("本当？！そう。"), ["本当？！", "そう。"]);
        assert_eq!(sentences("１．５倍"), ["１．５倍"]);
        assert_eq!(sentences("a  b"), ["a b"]);
        assert!(sentences("。。").is_empty());
    }

    #[test]
    fn finished_adds_a_final_mark() {
        assert_eq!(finished("こんにちは"), "こんにちは。");
        assert_eq!(finished("こんにちは！"), "こんにちは！");
        assert_eq!(finished("「はい」"), "「はい」。");
        assert_eq!(finished("「はい。」"), "「はい。」");
        assert_eq!(finished("  "), "  ");
    }

    #[test]
    fn shorter_splits_after_commas_else_in_halves() {
        assert_eq!(shorter("あい、うえ"), ["あい、", "うえ"]);
        assert_eq!(shorter("あいう"), ["あい", "う"]);
        assert!(shorter("あ").is_empty());
    }

    #[test]
    fn devoices_close_vowels_between_voiceless_consonants() {
        let s = symbols();
        // デス？: the final す after s is devoiced.
        let l = layer("<bos> d e s u ? <eos>");
        let u = s.from_layer1(&l, &[0, 0, 2, 0, 1, 0, 0], 4).unwrap();
        assert_eq!(u.ids[4], 24, "u -> U");
        // キタ: the i between k and t is devoiced.
        let l = layer("<bos> k i t a <eos>");
        let u = s.from_layer1(&l, &[0, 0, 1, 0, 2, 0], 4).unwrap();
        assert_eq!(u.ids[2], 23, "i -> I");
        // A fall on the mora keeps it voiced.
        let u = s.from_layer1(&l, &[0, 0, 3, 0, 1, 0], 4).unwrap();
        assert_eq!(u.ids[2], 9);
    }

    #[test]
    fn three_pitch_levels_read_a_fall_as_high() {
        let s = symbols();
        let l = layer("<bos> m a <eos>");
        assert_eq!(
            s.from_layer1(&l, &[0, 0, 3, 0], 3).unwrap().stress,
            [0, 0, 2, 0]
        );
        assert_eq!(
            s.from_layer1(&l, &[0, 0, 3, 0], 4).unwrap().stress,
            [0, 0, 3, 0]
        );
    }

    #[test]
    fn unknown_symbols_are_read_as_unk() {
        let s = symbols();
        let u = s
            .from_layer1(&layer("<bos> zz a <eos>"), &[0, 0, 1, 0], 4)
            .unwrap();
        assert_eq!(u.ids[1], 4);
    }

    #[test]
    fn nothing_to_pronounce_is_none() {
        let s = symbols();
        assert!(s
            .from_layer1(&layer("<bos> _ <eos>"), &[0, 0, 0], 4)
            .is_none());
    }

    #[test]
    fn peaks_are_limited() {
        let mut a = [0.5, -2.0];
        limit_peak(&mut a);
        assert!((a[1] + 0.99).abs() < 1e-6);
    }
}
