//! The LaBSE files the aligner runs on: the encoder cut after its 8th
//! layer (the layer that aligns best, and a third less work than the
//! whole network) with the embedding table stored as 8-bit integers,
//! and the WordPiece vocabulary. Pinned by size + SHA-256; downloading
//! and verification live in [`crate::providers::model_store`].

use std::path::{Path, PathBuf};

use crate::providers::model_store::{self, PinnedFile};

/// Id of the whole download (progress, cancel).
pub const ID: &str = "labse-align";
pub const LABEL: &str = "LaBSE";
pub const LICENSE: &str = "Apache-2.0";
pub const LICENSE_URL: &str = "https://huggingface.co/sentence-transformers/LaBSE";

pub const ENCODER: PinnedFile = PinnedFile {
    id: ID,
    label: LABEL,
    file: "labse-align-l8.onnx",
    url: concat!(
        "https://github.com/c-ardinal/MoonLens/releases/download/models-labse-align-v1",
        "/labse-align-l8.onnx"
    ),
    size: ENCODER_SIZE,
    sha256: ENCODER_SHA256,
};

pub const VOCAB: PinnedFile = PinnedFile {
    id: ID,
    label: LABEL,
    file: "labse-vocab.txt",
    url: concat!(
        "https://github.com/c-ardinal/MoonLens/releases/download/models-labse-align-v1",
        "/labse-vocab.txt"
    ),
    size: VOCAB_SIZE,
    sha256: VOCAB_SHA256,
};

pub const FILES: [PinnedFile; 2] = [VOCAB, ENCODER];

const ENCODER_SIZE: u64 = 612_319_722;
const ENCODER_SHA256: &str = "37b168d0e98d0011385e78800f87a4428fd41e5488bb946c0d9795ab29907474";
const VOCAB_SIZE: u64 = 5_220_781;
const VOCAB_SHA256: &str = "7453247caa2cf23116c1da332bec0cc1c9ef896b7803591a62ad2007b7a33c33";

/// Where the files live: `<models dir>/align`.
pub fn dir(models_dir: &Path) -> PathBuf {
    models_dir.join("align")
}

pub fn total_size() -> u64 {
    FILES.iter().map(|f| f.size).sum()
}

pub fn installed(models_dir: &Path) -> bool {
    let d = dir(models_dir);
    FILES.iter().all(|f| model_store::is_installed(&d, f))
}

/// Bytes of interrupted downloads a retry resumes from.
pub fn partial_bytes(models_dir: &Path) -> u64 {
    let d = dir(models_dir);
    FILES
        .iter()
        .map(|f| {
            if model_store::is_installed(&d, f) {
                f.size
            } else {
                model_store::partial_bytes(&d, f)
            }
        })
        .sum()
}

pub fn remove(models_dir: &Path) -> anyhow::Result<()> {
    let d = dir(models_dir);
    for f in &FILES {
        model_store::remove_files(&d, f)?;
    }
    Ok(())
}
