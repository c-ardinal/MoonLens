//! Window translation with text the applications under the window
//! report (`screen_text`): that text is taken as it is, OCR reads only
//! the rest of the picture (the known lines painted over), and what OCR
//! still finds on known text is dropped.
//!
//! Drives the shared [`Tracker`] with stub OCR / translate providers.

use std::{collections::HashMap, sync::Arc};

use async_trait::async_trait;
use image::{DynamicImage, Rgba, RgbaImage};
use moonlens_lib::{
    pipeline::Pipeline,
    providers::{
        Capability, OcrLine, Provider, ProviderError, ProviderHandle, TaskInput, TaskOutput,
    },
    region_watcher::{Frame, Geometry, LiveEvent, ReadMode, Tick, TickEnv, Tracker},
    settings::{
        schema::{Settings, TaskChain},
        SettingsStore,
    },
    storage::Storage,
};
use parking_lot::Mutex;

/// OCR stub: keeps the picture it was given and returns a misreading of
/// the known line plus a line of its own.
struct StubOcr {
    seen: Arc<Mutex<Vec<RgbaImage>>>,
    fail: bool,
}

#[async_trait]
impl Provider for StubOcr {
    fn id(&self) -> &str {
        "stub_ocr"
    }
    fn capabilities(&self) -> &[Capability] {
        &[Capability::Ocr]
    }
    fn is_local(&self) -> bool {
        true
    }
    async fn run(&self, input: TaskInput) -> Result<TaskOutput, ProviderError> {
        let TaskInput::Ocr { image_png, .. } = input else {
            unreachable!()
        };
        self.seen
            .lock()
            .push(image::load_from_memory(&image_png).unwrap().to_rgba8());
        if self.fail {
            return Err(ProviderError::Other("engine failure".into()));
        }
        let line = |text: &str, bbox| OcrLine {
            text: text.into(),
            bbox,
            confidence: 0.95,
        };
        Ok(TaskOutput::Ocr {
            lines: vec![
                line("The n0rth wlnd", [98.0, 19.0, 64.0, 22.0]),
                line("Sign on the wall", [420.0, 20.0, 60.0, 20.0]),
            ],
        })
    }
}

struct StubTranslator;

#[async_trait]
impl Provider for StubTranslator {
    fn id(&self) -> &str {
        "stub_tr"
    }
    fn capabilities(&self) -> &[Capability] {
        &[Capability::Translate]
    }
    fn is_local(&self) -> bool {
        true
    }
    async fn run(&self, input: TaskInput) -> Result<TaskOutput, ProviderError> {
        let TaskInput::Translate { text, .. } = input else {
            unreachable!()
        };
        Ok(TaskOutput::Text(format!("[{text}]")))
    }
}

const GEOMETRY: Geometry = [0, 0, 800, 60];

/// White 800x60 picture with dark bars standing in for two words.
fn picture() -> DynamicImage {
    let mut img = RgbaImage::from_pixel(800, 60, Rgba([255, 255, 255, 255]));
    for (x0, x1) in [(100, 160), (420, 480)] {
        for y in 20..40 {
            for x in x0..x1 {
                img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            }
        }
    }
    DynamicImage::ImageRgba8(img)
}

fn known() -> Vec<OcrLine> {
    vec![OcrLine {
        text: "The north wind".into(),
        bbox: [100.0, 20.0, 60.0, 20.0],
        confidence: 1.0,
    }]
}

async fn read(fail: bool) -> (Result<Tick, String>, Vec<RgbaImage>) {
    let tmp = tempfile::tempdir().unwrap();
    let store = SettingsStore::load_from(tmp.path().join("config.toml")).unwrap();
    let mut s = Settings::default();
    s.providers.ocr = TaskChain {
        chain: vec!["stub_ocr".into()],
        timeout_ms: 1000,
        ..TaskChain::default()
    };
    s.providers.translate = TaskChain {
        chain: vec!["stub_tr".into()],
        timeout_ms: 1000,
        ..TaskChain::default()
    };
    s.providers.qr_handler.chain = vec![];
    store.save(s).unwrap();

    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut providers: HashMap<String, ProviderHandle> = HashMap::new();
    providers.insert(
        "stub_ocr".into(),
        Arc::new(StubOcr {
            seen: seen.clone(),
            fail,
        }),
    );
    providers.insert("stub_tr".into(), Arc::new(StubTranslator));
    let pipeline = Pipeline::with_providers(
        Arc::new(store),
        Arc::new(Storage::open_in_memory().unwrap()),
        providers,
    );
    let emit = |_: LiveEvent| {};
    let geometry_now = || Some(GEOMETRY);
    let env = TickEnv {
        pipeline: &pipeline,
        target_language: "ja",
        mode: ReadMode::default(),
        history_kind: "lens",
        app: None,
        follows: false,
        emit: &emit,
        geometry_now: &geometry_now,
    };
    let frame = Frame {
        image: picture(),
        geometry: GEOMETRY,
        visible: None,
        known: known(),
        capture_ms: None,
    };
    let tick = Tracker::new().tick(frame, true, &env).await;
    let seen = seen.lock().clone();
    (tick, seen)
}

#[tokio::test]
async fn known_text_is_taken_as_is_and_ocr_reads_only_the_rest() {
    let (tick, seen) = read(false).await;
    let tick = tick.unwrap();
    let Tick::Translated { source, .. } = &tick else {
        panic!("{tick:?}");
    };
    assert!(source.contains("The north wind"), "{source}");
    assert!(source.contains("Sign on the wall"), "{source}");
    assert!(!source.contains("n0rth"), "known text read again: {source}");

    // OCR got the picture with the known line painted over, the rest kept.
    assert_eq!(seen.len(), 1);
    let ocr_input = &seen[0];
    assert_eq!(ocr_input.get_pixel(130, 30).0, [255, 255, 255, 255]);
    assert_eq!(ocr_input.get_pixel(450, 30).0, [0, 0, 0, 255]);
}

#[tokio::test]
async fn an_ocr_failure_beside_known_text_is_reported_for_a_retry() {
    // A partial reading kept as the reading would never be completed
    // while the picture holds still.
    let (tick, seen) = read(true).await;
    assert!(tick.is_err(), "{tick:?}");
    assert_eq!(seen.len(), 1);
}
