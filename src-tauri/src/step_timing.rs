//! Time each step of one translation took, kept with its history row
//! and shown under the history details while the developer features are
//! on (`developer.enabled`).
//!
//! Recorded whatever the setting: rows made while the features were off
//! show their times once they are turned on.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Milliseconds per step. A step the translation did not go through
/// (no capture for pasted text, no OCR for a QR code) is `None`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StepTiming {
    /// Taking the picture of the screen (translation windows).
    pub capture_ms: Option<u64>,
    /// Text recognition with the layout of its lines into blocks.
    pub ocr_ms: Option<u64>,
    /// Decoding a QR code.
    pub decode_ms: Option<u64>,
    /// Translation of the blocks not cached, until the last part is in.
    pub translate_ms: Option<u64>,
}

impl StepTiming {
    /// Whether any step was timed.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// `d` in whole milliseconds.
pub fn ms(d: Duration) -> Option<u64> {
    Some(d.as_millis().try_into().unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_reads_rows_without_every_step() {
        let t = StepTiming {
            ocr_ms: Some(12),
            translate_ms: Some(340),
            ..Default::default()
        };
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(
            serde_json::from_str::<StepTiming>(&json).unwrap(),
            t,
            "round trip"
        );
        assert_eq!(
            serde_json::from_str::<StepTiming>(r#"{"ocr_ms":5}"#).unwrap(),
            StepTiming {
                ocr_ms: Some(5),
                ..Default::default()
            }
        );
        assert!(StepTiming::default().is_empty());
        assert!(!t.is_empty());
    }
}
