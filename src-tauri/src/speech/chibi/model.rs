//! chibi-tts's and chibi-yomi's model files, compiled into the app
//! (`vendor/chibi-runtime/models`, about 10 MB), so that Japanese is
//! spoken from the first start without a download.

use anyhow::{Context, Result};

use super::voice::Files;

const TTS: &[u8] = include_bytes!("../../../vendor/chibi-runtime/models/chibi-tts-int4.gguf");
const YOMI: &[u8] = include_bytes!("../../../vendor/chibi-runtime/models/chibi-yomi-int4.gguf");
const WORDS: &[u8] = include_bytes!("../../../vendor/chibi-runtime/models/words.tsv");

pub fn files() -> Result<Files<'static>> {
    Ok(Files {
        tts: TTS,
        yomi: YOMI,
        words: std::str::from_utf8(WORDS).context("words.tsv is not UTF-8")?,
    })
}
