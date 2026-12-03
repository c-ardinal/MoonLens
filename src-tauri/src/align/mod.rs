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
use std::path::{Path, PathBuf};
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
    /// The models directory it was loaded from.
    dir: PathBuf,
    /// This model in the list of loaded models.
    _footprint: crate::loaded_models::Footprint,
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
        dir: models_dir.to_path_buf(),
        _footprint: crate::loaded_models::Footprint::since(measure, listed(models_dir)),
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

/// The aligner as the list of loaded models shows it.
fn listed(models_dir: &Path) -> crate::loaded_models::Model {
    use crate::loaded_models::{Device, Kind, Model};
    Model {
        kind: Kind::Align,
        key: models_dir.to_path_buf(),
        name: "LaBSE".into(),
        device: Device::cpu(Some("ONNX Runtime")),
        vram: None,
    }
}

/// The aligner in the list of loaded models ([`crate::loaded_models`]).
pub static HOLDER: Holder = Holder;

pub struct Holder;

impl crate::loaded_models::Holder for Holder {
    fn kind(&self) -> crate::loaded_models::Kind {
        crate::loaded_models::Kind::Align
    }

    /// Busy while an alignment holds the aligner.
    fn usage(&self, key: &Path) -> Option<crate::loaded_models::Usage> {
        let slot = slot().lock();
        let l = slot.as_ref().filter(|l| l.dir == key)?;
        Some(crate::loaded_models::Usage {
            busy: Arc::strong_count(&l.aligner) > 1,
            idle: l.used.elapsed(),
        })
    }

    /// Freed once no alignment runs on it.
    fn release(&self, key: &Path) {
        crate::loaded_models::when_unused(|| {
            let mut slot = slot().lock();
            match slot.as_ref() {
                Some(l) if l.dir == key => {
                    if Arc::strong_count(&l.aligner) > 1 {
                        return false;
                    }
                    slot.take();
                    true
                }
                _ => true,
            }
        });
    }

    /// Free the model once it went unused for `limit` (see
    /// [`crate::model_idle`]).
    fn unload_idle(&self, limit: Duration) -> Vec<PathBuf> {
        let mut slot = slot().lock();
        if slot.as_ref().is_some_and(|l| l.used.elapsed() >= limit) {
            return slot.take().map(|l| l.dir).into_iter().collect();
        }
        Vec::new()
    }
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

    /// The aligner's slot is process-wide: tests on it take turns.
    static SLOT_TESTS: Mutex<()> = Mutex::new(());

    #[test]
    fn idle_unload_frees_only_after_the_limit() {
        let _turn = SLOT_TESTS.lock();
        use crate::loaded_models::Holder as _;
        let dir = PathBuf::from("/models");
        *slot().lock() = Some(Loaded {
            aligner: Arc::new(Fixed),
            used: Instant::now(),
            dir: dir.clone(),
            _footprint: crate::loaded_models::Footprint::of(0, listed(&dir)),
        });
        assert!(HOLDER.unload_idle(Duration::from_secs(60)).is_empty());
        assert_eq!(HOLDER.unload_idle(Duration::ZERO), [dir]);
        assert!(slot().lock().is_none());
    }

    #[test]
    fn release_by_hand_waits_for_a_running_alignment() {
        let _turn = SLOT_TESTS.lock();
        use crate::loaded_models::Holder as _;
        let dir = PathBuf::from("/models-release");
        let aligner: Arc<dyn PhraseAligner> = Arc::new(Fixed);
        let running = aligner.clone();
        *slot().lock() = Some(Loaded {
            aligner,
            used: Instant::now(),
            dir: dir.clone(),
            _footprint: crate::loaded_models::Footprint::of(0, listed(&dir)),
        });
        let release = std::thread::spawn({
            let dir = dir.clone();
            move || HOLDER.release(&dir)
        });
        std::thread::sleep(Duration::from_millis(120));
        assert!(slot().lock().is_some(), "freed under a running alignment");
        drop(running);
        release.join().unwrap();
        assert!(slot().lock().is_none());
    }
}
