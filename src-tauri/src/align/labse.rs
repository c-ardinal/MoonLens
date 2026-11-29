//! LaBSE on ONNX Runtime: contextual embeddings of both texts, then
//! [`super::matching`] links their tokens.

use std::borrow::Cow;
use std::path::Path;

use anyhow::{anyhow, Result};
use ort::session::{Session, SessionInputValue};
use ort::value::Tensor;
use parking_lot::Mutex;

use super::matching;
use super::model;
use super::wordpiece::{Token, WordPiece};
use super::{Link, PhraseAligner};
use crate::providers::ocr_onnx::runtime;

/// The model takes 512 positions; two of them are `[CLS]` and `[SEP]`.
const MAX_TOKENS: usize = 510;
/// One request is short: two threads keep the rest of the PC free.
const THREADS: usize = 2;

pub struct Labse {
    session: Mutex<Session>,
    vocab: WordPiece,
    /// Inputs the network declares (`token_type_ids` may be absent).
    inputs: Vec<String>,
}

impl Labse {
    pub fn load(models_dir: &Path) -> Result<Self> {
        let dir = model::dir(models_dir);
        let vocab = std::fs::read_to_string(dir.join(model::VOCAB.file))?;
        let vocab = WordPiece::from_vocab(&vocab)?;
        let rel = format!("align/{}", model::ENCODER.file);
        let session = runtime::cpu_session(models_dir, &rel, THREADS)?;
        let inputs = session
            .inputs()
            .iter()
            .map(|i| i.name().to_string())
            .collect();
        Ok(Self {
            session: Mutex::new(session),
            vocab,
            inputs,
        })
    }

    /// Hidden states (`n × dim`, row-major) of the tokens of `text`.
    fn embed(&self, text: &str) -> Result<(Vec<Token>, Vec<f32>, usize)> {
        let mut tokens = self.vocab.tokenize(text);
        tokens.truncate(MAX_TOKENS);
        if tokens.is_empty() {
            return Ok((tokens, Vec::new(), 0));
        }
        let ids: Vec<i64> = std::iter::once(self.vocab.cls)
            .chain(tokens.iter().map(|t| t.id))
            .chain(std::iter::once(self.vocab.sep))
            .map(i64::from)
            .collect();
        let len = ids.len();
        let mut feed: Vec<(Cow<'_, str>, SessionInputValue<'_>)> = Vec::new();
        for name in &self.inputs {
            let data: Vec<i64> = match name.as_str() {
                "input_ids" => ids.clone(),
                "attention_mask" => vec![1; len],
                "token_type_ids" => vec![0; len],
                other => return Err(anyhow!("unexpected model input {other}")),
            };
            let t = Tensor::from_array(([1usize, len], data)).map_err(|e| anyhow!("{e}"))?;
            feed.push((Cow::Owned(name.clone()), t.into()));
        }
        let mut session = self.session.lock();
        let out = session.run(feed).map_err(|e| anyhow!("{e}"))?;
        let (shape, data) = out[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| anyhow!("{e}"))?;
        let dim = *shape.last().ok_or_else(|| anyhow!("no hidden size"))? as usize;
        // Drop [CLS] and [SEP].
        let rows = data[dim..dim * (len - 1)].to_vec();
        Ok((tokens, rows, dim))
    }
}

impl PhraseAligner for Labse {
    fn align(&self, a: &str, b: &str) -> Result<Vec<Link>> {
        let (ta, ea, dim) = self.embed(a)?;
        let (tb, eb, _) = self.embed(b)?;
        if ta.is_empty() || tb.is_empty() {
            return Ok(Vec::new());
        }
        Ok(
            matching::mutual_softmax(&ea, ta.len(), &eb, tb.len(), dim, matching::THRESHOLD)
                .into_iter()
                .map(|(i, j)| Link {
                    a: ta[i].start..ta[i].end,
                    b: tb[j].start..tb[j].end,
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs the model in `<models dir>/align` and ONNX Runtime:
    /// `cargo test --lib align::labse -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_model_tokenizes_like_tokenizers_and_links_phrases() {
        let dir = crate::providers::ocr_ocrs::default_models_dir().expect("models dir");
        let m = Labse::load(&dir).expect("load");
        // Reference ids from the `tokenizers` library with LaBSE's tokenizer.json.
        let ids = |s: &str| m.vocab.tokenize(s).iter().map(|t| t.id).collect::<Vec<_>>();
        assert_eq!(
            ids("Would you like to save your progress?"),
            [61720, 15100, 15713, 14986, 23099, 15205, 44085, 136]
        );
        assert_eq!(
            ids("進捗状況を保存しますか？"),
            [10691, 6366, 7902, 7321, 3749, 4154, 5456, 17926, 19956, 14235]
        );
        assert_eq!(
            ids("She didn't know—where «to» put it… 1,234 €"),
            [
                20677, 24050, 112, 189, 16989, 2971, 17425, 211, 14986, 226, 18316, 15096, 2989,
                122, 117, 49205, 3030
            ]
        );
        let (a, b) = (
            "I study English every day.",
            "私は毎日英語を勉強しています。",
        );
        let started = std::time::Instant::now();
        let links = m.align(a, b).expect("align");
        eprintln!("aligned in {:?}", started.elapsed());
        for l in &links {
            eprintln!("{} ↔ {}", &a[l.a.clone()], &b[l.b.clone()]);
        }
        assert!(links
            .iter()
            .any(|l| &a[l.a.clone()] == "study" && b[l.b.clone()].contains('勉')));
    }

    /// A wrapped OCR paragraph against a translation with more
    /// sentences: links stay in the matching sentences (reported:
    /// "デカルトを" lit Descartes / Desargues / Cartes / every "to",
    /// "school" lit 学校 of a later sentence).
    #[test]
    #[ignore]
    fn real_model_keeps_links_in_their_sentences() {
        let dir = crate::providers::ocr_ocrs::default_models_dir().expect("models dir");
        let m = Labse::load(&dir).expect("load");
        let a = "We may consider Descartes as the first of the modern school of\n\
mathematics. René Descartes was born near Tours on March 31, 1596, and\n\
died at Stockholm on February 11, 1650; thus he was a contemporary of\n\
Galileo and Desargues. His father, who, as the name implies, was of good\n\
family, was accustomed to spend half the year at Rennes when the local\n\
parliament, in which he held a commission as councillor, was in session,\n\
and the rest of the time on his family estate of Les Cartes at La Haye.\n\
René, the second of a family of two sons and one daughter, was sent at\n\
the age of eight years to the Jesuit School at La Flêche, and of the\n\
admirable discipline and education there given he speaks most highly. On\n\
account of his delicate health he was permitted to lie in bed till late\n\
in the mornings; this was a custom which he always followed, and when he\n\
visited Pascal in 1647 he told him that the only way to do good work in\n\
mathematics and to preserve his health was never to allow anyone to make\n\
him get up in the morning before he felt inclined to do so; an opinion\n\
which I chronicle for the benefit of any schoolboy into whose hands this\n\
work may fall.";
        let b = "デカルトを近代数学派の先駆けと見なすことができるだろう。ルネ・デカルトは1596年3月31日にトゥール近郊で生まれ、1650年2月11日にストックホルムで没した。したがって、彼はガリレオやデザルグと同時代の人物であった。父は、その名の通り名家の出身であり、地元の議会（彼は議員として委員を務めていた）が開会している時は一年の半分をレンヌで過ごし、それ以外の時間はラ・アイの家族所有地レ・カルトで過ごすことに慣れていた。二男一女の家庭の次男であったルネは、8歳でラ・フレッシュのイエズス会学校に送られたが、そこでの見事な規律と教育ぶりについては、極めて高く評価されている。健康状態が優れていたため、彼は夜遅くまでベッドで過ごすことが許されていた。これは彼が常に守っていた習慣であり、1647年にパスカルを訪ねた際、数学において優れた成果を上げ健康を維持する唯一の方法は、本人がそうしたいと感じる前に朝に起き上がることを誰にも許さないことだと彼に語った。この見解は、本書が手にするかもしれないあらゆる学生のために記しておく。";
        let started = std::time::Instant::now();
        let links = crate::align::by_sentences(&m, a, b).expect("align");
        eprintln!("aligned in {:?}", started.elapsed());
        let to_a = |prefix_end: usize| -> Vec<&str> {
            links
                .iter()
                .filter(|l| l.b.start < prefix_end)
                .map(|l| &a[l.a.clone()])
                .collect()
        };
        // "デカルトを" is the first 15 bytes of the translation.
        let from_descartes = to_a("デカルトを".len());
        eprintln!("デカルトを → {from_descartes:?}");
        assert!(from_descartes.iter().any(|w| w.starts_with("Desc")));
        assert!(links
            .iter()
            .filter(|l| l.b.start < 15)
            .all(|l| l.a.start < 64));
        let school: Vec<&str> = links
            .iter()
            .filter(|l| &a[l.a.clone()] == "school" && l.a.start < 64)
            .map(|l| &b[l.b.clone()])
            .collect();
        eprintln!("school → {school:?}");
        assert!(!school.is_empty() && school.iter().all(|t| !t.contains('校')));
    }
}
