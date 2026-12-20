//! chibi-yomi and chibi-tts together: Japanese text in, samples out.

use anyhow::{anyhow, Result};
use chibi_tts::model::{Model as Tts, Options};
use chibi_yomi::model::Model as Reader;
use chibi_yomi::words::Words;
use unicode_normalization::UnicodeNormalization;

use super::text::{self, Symbols, Utterance};

/// Room left below the model's longest input, as chibi-runtime's
/// `Speaker.utterances` leaves it.
const TOKEN_MARGIN: usize = 12;

/// A piece of a sentence and how it is pronounced.
pub struct Piece {
    pub text: String,
    pub utterance: Utterance,
}

/// The models' files.
pub struct Files<'a> {
    /// chibi-tts GGUF.
    pub tts: &'a [u8],
    /// chibi-yomi GGUF.
    pub yomi: &'a [u8],
    /// chibi-yomi's dictionary of English words (`words.tsv`).
    pub words: &'a str,
}

pub struct Synth {
    reader: Reader<'static>,
    words: Words,
    tts: Tts<'static>,
    symbols: Symbols,
}

/// The bytes of a GGUF file, aligned as the models read them. Kept for
/// as long as the process runs: a model reads its weights in place.
fn gguf(bytes: &[u8]) -> Result<chibi_core::gguf::Gguf<'static>> {
    chibi_core::gguf::read(chibi_core::memory::leak_aligned(bytes)).map_err(|e| anyhow!(e))
}

impl Synth {
    pub fn load(files: &Files) -> Result<Self> {
        let reader = Reader::new(&gguf(files.yomi)?).map_err(|e| anyhow!("chibi-yomi: {e}"))?;
        let mut words = Words::default();
        words
            .load(files.words)
            .map_err(|e| anyhow!("chibi-yomi words: {e}"))?;
        let tts = Tts::new(&gguf(files.tts)?).map_err(|e| anyhow!("chibi-tts: {e}"))?;
        let symbols = Symbols::new(&tts.config.symbols);
        Ok(Self {
            reader,
            words,
            tts,
            symbols,
        })
    }

    /// Names of the voices, by index.
    pub fn voices(&self) -> &[String] {
        &self.tts.config.voices
    }

    pub fn sample_rate(&self) -> u32 {
        self.tts.config.sample_rate as u32
    }

    /// `text` as sentences, each read as one or more utterances.
    pub fn sentences(text: &str) -> Vec<String> {
        text::sentences(&text::finished(text))
    }

    /// A sentence's pieces: one, or more where it has more phonemes
    /// than the model takes. Empty when it holds nothing to pronounce.
    pub fn pieces(&self, sentence: &str) -> Vec<Piece> {
        let normal: String = sentence.nfkc().collect();
        let normal = self.words.substitute(normal.trim());
        let split = || {
            text::shorter(sentence)
                .iter()
                .flat_map(|part| self.pieces(part))
                .collect()
        };
        // chibi-yomi refuses a sentence longer than its positions.
        let Ok(out) = self.reader.read(&normal) else {
            return split();
        };
        let utterance = chibi_yomi::layer1::layer1(&normal, &out.tokens, &out.long)
            .ok()
            .and_then(|layer| {
                self.symbols
                    .from_layer1(&layer.symbols, &layer.pitch, self.tts.config.pitch_values)
            });
        match utterance {
            None => Vec::new(),
            Some(u) if u.ids.len() + TOKEN_MARGIN <= self.tts.config.max_tokens => vec![Piece {
                text: sentence.to_string(),
                utterance: u,
            }],
            Some(_) => split(),
        }
    }

    /// Speaks `piece`, handing its samples to `out`. A piece the model
    /// refuses in one go (more frames than it makes, at a slow speed) is
    /// split and spoken in parts. Returns false once `out` does.
    pub fn speak(
        &self,
        piece: &Piece,
        voice: usize,
        speed: f32,
        out: &mut dyn FnMut(Vec<f32>) -> bool,
    ) -> bool {
        match self.synthesize(&piece.utterance, voice, speed) {
            Ok(audio) => out(audio),
            Err(e) => {
                let parts: Vec<Piece> = text::shorter(&piece.text)
                    .iter()
                    .flat_map(|part| self.pieces(part))
                    .collect();
                if parts.is_empty() {
                    tracing::warn!("speech: {e:#}");
                    return true;
                }
                parts.iter().all(|part| self.speak(part, voice, speed, out))
            }
        }
    }

    /// Samples of one utterance at [`Synth::sample_rate`]. `speed`: 1.0
    /// is the voice's own; the model takes 0.25 to 4.
    pub fn synthesize(&self, u: &Utterance, voice: usize, speed: f32) -> Result<Vec<f32>> {
        let options = Options {
            voice,
            speed: speed.clamp(0.25, 4.0),
            pitch_shift: 0.0,
            pitch_range: 1.0,
            seed: 0,
        };
        let mut out = self
            .tts
            .synthesize(&u.ids, &u.stress, &options, None, None)
            .map_err(|e| anyhow!("chibi-tts: {e}"))?;
        text::limit_peak(&mut out.audio);
        Ok(out.audio)
    }
}
