//! Japanese speech of MoonLens' own: chibi-yomi reads the text (its
//! readings and pitch accent) and chibi-tts speaks it, on the CPU, one
//! thread, from models of about 10 MB. Vendored in
//! `vendor/chibi-runtime` (Apache-2.0).
//!
//! The text is spoken sentence by sentence: the first is heard while
//! the next ones are synthesized.

pub mod model;
pub mod output;
pub mod text;
pub mod voice;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use anyhow::{anyhow, Context, Result};

use super::{Engine, Tuning, Voice};
use output::{resample, Feed, Playback};
use voice::Synth;

/// Ids of chibi-tts's voices start with it, before the model's name of
/// the voice ("chibi:mio").
pub const PREFIX: &str = "chibi:";

/// Language of every voice of chibi-tts.
pub const LANG: &str = "ja-JP";

/// The models, loaded on first use and kept: the worker thread of
/// [`super::SpeechService`] ends when idle, and the weights are read in
/// place from memory that is never freed.
fn shared() -> Result<&'static Synth> {
    static SYNTH: OnceLock<Result<Synth, String>> = OnceLock::new();
    SYNTH
        .get_or_init(|| {
            model::files()
                .and_then(|f| Synth::load(&f))
                .map_err(|e| format!("{e:#}"))
        })
        .as_ref()
        .map_err(|e| anyhow!("chibi-tts: {e}"))
}

/// "mio" -> "Mio".
fn display(name: &str) -> String {
    let mut chars = name.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The voices of chibi-tts, or none when its models cannot be loaded.
pub fn voices() -> Vec<Voice> {
    match shared() {
        Ok(synth) => synth
            .voices()
            .iter()
            .map(|name| Voice {
                id: format!("{PREFIX}{name}"),
                name: display(name),
                lang: LANG.to_string(),
            })
            .collect(),
        Err(e) => {
            tracing::warn!("speech: {e:#}");
            Vec::new()
        }
    }
}

struct Playing {
    playback: Playback,
    /// Asks the synthesis thread to stop.
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct ChibiEngine {
    playing: Option<Playing>,
}

/// Closes the feed however the synthesis ends (a panic included), so
/// that the playback ends with what it got.
struct CloseOnDrop(Feed);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// Synthesize `text` into `feed`, sentence by sentence, until done or
/// asked to stop.
fn produce(
    synth: &Synth,
    text: &str,
    voice: usize,
    tuning: &Tuning,
    feed: &Feed,
    stop: &AtomicBool,
) {
    let mut out = |audio: Vec<f32>| {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        let mut audio = resample(&audio, synth.sample_rate(), feed.rate());
        audio.iter_mut().for_each(|v| *v *= tuning.volume);
        feed.push(&audio);
        true
    };
    for sentence in Synth::sentences(text) {
        for piece in synth.pieces(&sentence) {
            if stop.load(Ordering::SeqCst) || !synth.speak(&piece, voice, tuning.rate, &mut out) {
                return;
            }
        }
    }
}

impl Engine for ChibiEngine {
    fn voices(&mut self) -> Vec<Voice> {
        voices()
    }

    fn start(&mut self, text: &str, voice: &Voice, tuning: &Tuning) -> Result<()> {
        self.stop();
        let synth = shared()?;
        let index = synth
            .voices()
            .iter()
            .position(|name| voice.id.strip_prefix(PREFIX) == Some(name.as_str()))
            .with_context(|| format!("no voice {}", voice.id))?;
        let playback = Playback::open()?;
        let feed = CloseOnDrop(playback.feed());
        let stop = Arc::new(AtomicBool::new(false));
        let asked = stop.clone();
        let (text, tuning) = (text.to_string(), tuning.clone());
        std::thread::Builder::new()
            .name("speech-synthesis".into())
            .spawn(move || produce(synth, &text, index, &tuning, &feed.0, &asked))?;
        self.playing = Some(Playing { playback, stop });
        Ok(())
    }

    fn playing(&mut self) -> bool {
        self.playing
            .as_ref()
            .is_some_and(|p| !p.playback.finished())
    }

    fn stop(&mut self) {
        if let Some(p) = self.playing.take() {
            p.stop.store(true, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_names_are_capitalized() {
        assert_eq!(display("mio"), "Mio");
        assert_eq!(display(""), "");
    }

    /// The bundled models read and speak Japanese: every voice gives
    /// some seconds of sound for a sentence (no output device needed).
    #[test]
    fn speaks_japanese_with_every_voice() {
        let synth = shared().expect("models load");
        assert!(!synth.voices().is_empty());
        let sentences = Synth::sentences("今日はいい天気ですね。散歩に出かけましょう");
        assert_eq!(sentences.len(), 2);
        for voice in 0..synth.voices().len() {
            let audio: Vec<f32> = sentences
                .iter()
                .flat_map(|s| synth.pieces(s))
                .flat_map(|p| synth.synthesize(&p.utterance, voice, 1.0).unwrap())
                .collect();
            let seconds = audio.len() as f32 / synth.sample_rate() as f32;
            assert!((1.5..10.0).contains(&seconds), "{seconds} s");
            assert!(audio.iter().all(|v| v.abs() <= 0.99));
            assert!(audio.iter().any(|v| v.abs() > 0.05), "silent");
        }
    }

    #[test]
    fn faster_speech_is_shorter() {
        let synth = shared().expect("models load");
        let u = &synth.pieces("ありがとうございます。")[0].utterance;
        let normal = synth.synthesize(u, 0, 1.0).unwrap().len();
        let fast = synth.synthesize(u, 0, 1.5).unwrap().len();
        assert!(fast < normal * 4 / 5, "{fast} against {normal}");
    }

    fn tuning(volume: f32) -> Tuning {
        Tuning {
            voice: String::new(),
            rate: 1.0,
            volume,
        }
    }

    #[test]
    fn produces_every_sentence_at_the_device_rate_and_volume() {
        let synth = shared().expect("models load");
        let text = "おはようございます。今日もよろしく";
        let feed = Feed::detached(48_000);
        produce(synth, text, 0, &tuning(1.0), &feed, &AtomicBool::new(false));
        let (loud, _) = feed.written();
        let seconds = loud.len() as f32 / 48_000.0;
        assert!((1.5..10.0).contains(&seconds), "{seconds} s");

        let feed = Feed::detached(48_000);
        produce(synth, text, 0, &tuning(0.5), &feed, &AtomicBool::new(false));
        let (soft, _) = feed.written();
        assert_eq!(soft.len(), loud.len());
        assert!(soft
            .iter()
            .zip(&loud)
            .all(|(s, l)| (s - l * 0.5).abs() < 1e-6));
    }

    #[test]
    fn a_sentence_too_long_to_speak_slowly_is_spoken_in_parts() {
        // Fits the model's tokens, but not its frames at half speed.
        let synth = shared().expect("models load");
        let text = format!("{}。", "今日はいい天気ですね".repeat(15));
        let feed = Feed::detached(24_000);
        produce(
            synth,
            &text,
            0,
            &tuning(1.0),
            &feed,
            &AtomicBool::new(false),
        );
        let normal = feed.written().0.len();
        let feed = Feed::detached(24_000);
        let half = Tuning {
            rate: 0.5,
            ..tuning(1.0)
        };
        produce(synth, &text, 0, &half, &feed, &AtomicBool::new(false));
        let slow = feed.written().0.len();
        assert!(normal > 0);
        assert!(slow > normal * 3 / 2, "{slow} vs {normal}");
    }

    #[test]
    fn a_stop_ends_the_synthesis() {
        let synth = shared().expect("models load");
        let feed = Feed::detached(24_000);
        produce(
            synth,
            "一つ目。二つ目。",
            0,
            &tuning(1.0),
            &feed,
            &AtomicBool::new(true),
        );
        assert!(feed.written().0.is_empty());
    }

    #[test]
    fn english_words_and_numbers_are_read() {
        let synth = shared().expect("models load");
        assert!(!synth.pieces("GitHubで2026年に公開。").is_empty());
        assert!(synth.pieces("。").is_empty());
    }
}
