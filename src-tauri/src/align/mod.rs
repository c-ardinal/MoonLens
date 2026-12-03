//! Phrase alignment: which parts of a source text and its translation
//! say the same thing, for highlighting the counterpart of the phrase
//! under the pointer.
//!
//! Runs on request only, after the translation is shown, so neither the
//! translation nor its speed is affected. The model is an optional
//! download ([`model`]); without it [`align`] answers `None`.

pub mod matching;
pub mod model;
pub mod sentences;
pub mod wordpiece;

#[cfg(feature = "ocr-onnx")]
mod labse;

use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// Names the model and the method behind stored links; links kept with
/// another version are computed again.
pub const VERSION: &str = "labse-align-v1/sentences-1";

/// A source token and a translation token that match (byte ranges).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub a: Range<usize>,
    pub b: Range<usize>,
}

/// What computes the links; the LaBSE implementation is the only one,
/// tests and other engines plug in here.
pub trait PhraseAligner: Send + Sync {
    fn align(&self, a: &str, b: &str) -> anyhow::Result<Vec<Link>>;
}

struct Loaded {
    aligner: Arc<dyn PhraseAligner>,
    used: Instant,
    /// Memory the load added, for the performance overlay.
    footprint: crate::perf::Footprint,
}

fn slot() -> &'static Mutex<Option<Loaded>> {
    static SLOT: OnceLock<Mutex<Option<Loaded>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

/// Whether this build can run the aligner at all.
pub fn supported() -> bool {
    cfg!(feature = "ocr-onnx") && crate::providers::ocr_onnx::supported()
}

/// The aligner, loaded on first use. `None` when the model (or ONNX
/// Runtime) is not installed.
fn aligner(models_dir: &Path) -> anyhow::Result<Option<Arc<dyn PhraseAligner>>> {
    let mut slot = slot().lock();
    if let Some(l) = slot.as_mut() {
        l.used = Instant::now();
        l.footprint.touch();
        return Ok(Some(l.aligner.clone()));
    }
    if !supported()
        || !model::installed(models_dir)
        || !crate::providers::ocr_onnx::installed(models_dir)
    {
        return Ok(None);
    }
    let measure = crate::perf::Measure::start();
    let aligner = load(models_dir)?;
    *slot = Some(Loaded {
        aligner: aligner.clone(),
        used: Instant::now(),
        footprint: measure.finish(crate::perf::ModelUse::named("align", "LaBSE", "CPU")),
    });
    Ok(Some(aligner))
}

#[cfg(feature = "ocr-onnx")]
fn load(models_dir: &Path) -> anyhow::Result<Arc<dyn PhraseAligner>> {
    let started = Instant::now();
    let a = labse::Labse::load(models_dir)?;
    tracing::info!("phrase aligner loaded in {:?}", started.elapsed());
    Ok(Arc::new(a))
}

#[cfg(not(feature = "ocr-onnx"))]
fn load(_models_dir: &Path) -> anyhow::Result<Arc<dyn PhraseAligner>> {
    anyhow::bail!("this build has no ONNX Runtime")
}

/// Links between `a` and `b`, or `None` without the model.
pub fn align(models_dir: &Path, a: &str, b: &str) -> anyhow::Result<Option<Vec<Link>>> {
    match aligner(models_dir)? {
        Some(x) => by_sentences(&*x, a, b).map(Some),
        None => Ok(None),
    }
}

/// Two passes: a coarse one over the whole texts picks which sentences
/// translate which ([`sentences::group`]), then each group is matched
/// on its own. Matching whole paragraphs links look-alike words and
/// function words across sentences (hover hit 0.52 vs 0.79,
/// the phrase-alignment development record).
pub fn by_sentences(x: &dyn PhraseAligner, a: &str, b: &str) -> anyhow::Result<Vec<Link>> {
    let sa = sentences::sentences(a);
    let sb = sentences::sentences(b);
    let coarse = x.align(a, b)?;
    if sa.len() < 2 && sb.len() < 2 {
        return Ok(coarse);
    }
    let pairs: Vec<(usize, usize)> = coarse
        .iter()
        .filter_map(|l| {
            Some((
                sentences::sentence_of(&sa, l.a.start)?,
                sentences::sentence_of(&sb, l.b.start)?,
            ))
        })
        .collect();
    let Some(groups) = sentences::group(&pairs, sa.len(), sb.len()) else {
        return Ok(coarse);
    };
    if groups.len() < 2 {
        return Ok(coarse);
    }
    let mut out = Vec::new();
    for (ga, gb) in groups {
        let ra = sa[ga.start].start..sa[ga.end - 1].end;
        let rb = sb[gb.start].start..sb[gb.end - 1].end;
        for l in x.align(&a[ra.clone()], &b[rb.clone()])? {
            out.push(Link {
                a: l.a.start + ra.start..l.a.end + ra.start,
                b: l.b.start + rb.start..l.b.end + rb.start,
            });
        }
    }
    Ok(out)
}

/// Free the model (deleted, or unused for `limit`).
pub fn unload() {
    slot().lock().take();
}

/// Free the model once it went unused for `limit` (see
/// [`crate::model_idle`]). Whether it was freed.
pub fn unload_idle(limit: Duration) -> bool {
    let mut slot = slot().lock();
    if slot.as_ref().is_some_and(|l| l.used.elapsed() >= limit) {
        slot.take();
        return true;
    }
    false
}

/// Byte offset → UTF-16 offset, for ranges the web view indexes.
pub fn utf16_ranges(text: &str, links: &[Link], second: &str) -> Vec<[u32; 4]> {
    let a = utf16_index(text);
    let b = utf16_index(second);
    links
        .iter()
        .map(|l| [a(l.a.start), a(l.a.end), b(l.b.start), b(l.b.end)])
        .collect()
}

fn utf16_index(text: &str) -> impl Fn(usize) -> u32 + '_ {
    move |byte: usize| text[..byte].encode_utf16().count() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_segmentation::UnicodeSegmentation;

    #[test]
    fn ranges_count_utf16_units() {
        let a = "a😀b";
        let b = "日本";
        let links = [Link { a: 5..6, b: 3..6 }];
        assert_eq!(utf16_ranges(a, &links, b), [[3, 4, 1, 2]]);
    }

    struct Fixed;
    impl PhraseAligner for Fixed {
        fn align(&self, _: &str, _: &str) -> anyhow::Result<Vec<Link>> {
            Ok(vec![Link { a: 0..1, b: 0..1 }])
        }
    }

    /// Links every pair of equal words, wherever they are.
    struct SameWord;
    impl PhraseAligner for SameWord {
        fn align(&self, a: &str, b: &str) -> anyhow::Result<Vec<Link>> {
            let words = |t: &str| {
                t.split_word_bound_indices()
                    .filter(|(_, w)| w.chars().any(char::is_alphanumeric))
                    .map(|(i, w)| (i..i + w.len(), w.to_lowercase()))
                    .collect::<Vec<_>>()
            };
            let wb = words(b);
            Ok(words(a)
                .into_iter()
                .flat_map(|(ra, w)| {
                    wb.iter()
                        .filter(move |(_, v)| *v == w)
                        .map(move |(rb, _)| Link {
                            a: ra.clone(),
                            b: rb.clone(),
                        })
                        .collect::<Vec<_>>()
                })
                .collect())
        }
    }

    #[test]
    fn links_stay_inside_their_sentence_group() {
        let a = "Alpha beta gamma eta theta school.\nDelta iota kappa school epsilon.";
        let b = "ALPHA BETA GAMMA ETA THETA SCHOOL. DELTA IOTA KAPPA SCHOOL EPSILON.";
        let links = by_sentences(&SameWord, a, b).unwrap();
        let text = |l: &Link| {
            (
                &a[l.a.clone()],
                &b[l.b.clone()],
                l.a.start < 35,
                l.b.start < 35,
            )
        };
        let schools: Vec<_> = links.iter().map(text).filter(|t| t.0 == "school").collect();
        // Each "school" links only to the one in its own sentence.
        assert_eq!(
            schools,
            [
                ("school", "SCHOOL", true, true),
                ("school", "SCHOOL", false, false)
            ]
        );
    }

    #[test]
    fn idle_unload_frees_only_after_the_limit() {
        *slot().lock() = Some(Loaded {
            aligner: Arc::new(Fixed),
            used: Instant::now(),
            footprint: crate::perf::Footprint::of(
                0,
                crate::perf::ModelUse::named("align", "test", "CPU"),
            ),
        });
        assert!(!unload_idle(Duration::from_secs(60)));
        assert!(unload_idle(Duration::ZERO));
        assert!(slot().lock().is_none());
    }
}
