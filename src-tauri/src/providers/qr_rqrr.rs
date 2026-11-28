//! QR decoder using `rqrr`.

use super::{Capability, Provider, ProviderError, TaskInput, TaskOutput};
use async_trait::async_trait;

pub struct RqrrProvider {
    id: String,
}

impl RqrrProvider {
    pub fn new(id: impl Into<String>, _config: &serde_json::Value) -> Self {
        Self { id: id.into() }
    }
}

#[async_trait]
impl Provider for RqrrProvider {
    fn id(&self) -> &str {
        &self.id
    }
    fn capabilities(&self) -> &[Capability] {
        &[Capability::QrHandler]
    }
    fn is_local(&self) -> bool {
        true
    }

    async fn run(&self, input: TaskInput) -> Result<TaskOutput, ProviderError> {
        let TaskInput::IntentClassifier { image_png } = input else {
            return Err(ProviderError::Other("expected image".into()));
        };
        // Decoding and searching a 4K picture takes 100 ms and more of
        // CPU time: off the async runtime, like the OCR engines.
        tokio::task::spawn_blocking(move || decode(&image_png))
            .await
            .map_err(|e| ProviderError::Other(e.to_string()))?
    }
}

/// The text of the first QR code in a PNG picture.
fn decode(image_png: &[u8]) -> Result<TaskOutput, ProviderError> {
    let img =
        image::load_from_memory(image_png).map_err(|e| ProviderError::Other(e.to_string()))?;
    let mut prepared = rqrr::PreparedImage::prepare(img.to_luma8());
    let grids = prepared.detect_grids();
    if let Some(grid) = grids.first() {
        let (_meta, content) = grid
            .decode()
            .map_err(|e| ProviderError::Other(e.to_string()))?;
        return Ok(TaskOutput::Text(content));
    }
    Err(ProviderError::LowConfidence)
}

#[cfg(test)]
mod tests {
    use super::*;

    const QR: &[u8] = include_bytes!("../../tests/fixtures/qr_example.png");

    #[tokio::test]
    async fn reads_the_code() {
        let p = RqrrProvider::new("qr.rqrr", &serde_json::Value::Null);
        let out = p
            .run(TaskInput::IntentClassifier {
                image_png: QR.to_vec(),
            })
            .await
            .unwrap();
        let TaskOutput::Text(text) = out else {
            panic!("expected text, got {out:?}");
        };
        assert_eq!(text, "https://example.com/moonlens");
    }

    #[tokio::test]
    async fn a_picture_without_a_code_is_low_confidence() {
        let mut png = Vec::new();
        image::DynamicImage::new_rgba8(64, 64)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let p = RqrrProvider::new("qr.rqrr", &serde_json::Value::Null);
        let err = p
            .run(TaskInput::IntentClassifier { image_png: png })
            .await
            .unwrap_err();
        assert!(matches!(err, ProviderError::LowConfidence), "{err:?}");
    }
}
