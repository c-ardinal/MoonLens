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
}
