//! A window-translation window that moves without changing its size.
//!
//! Moving along with an application window (attached or pinned to it),
//! the content moves too: the same picture after the move shows the same
//! translations again with no OCR and no translation request. Pinned,
//! they stay on screen during the move. A move to another picture, a
//! resize or text still waiting for its reading is read as before.
//!
//! Drives the shared [`Tracker`] with stub OCR / translate providers
//! that count their calls.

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

/// OCR stub: the lines set by the test, counting its runs.
struct StubOcr(Arc<Mutex<Vec<String>>>, Arc<Mutex<u32>>);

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
    async fn run(&self, _input: TaskInput) -> Result<TaskOutput, ProviderError> {
        *self.1.lock() += 1;
        Ok(TaskOutput::Ocr {
            lines: self
                .0
                .lock()
                .iter()
                .enumerate()
                .map(|(i, text)| OcrLine {
                    text: text.clone(),
                    bbox: [10.0, 20.0 + 150.0 * i as f32, 300.0, 20.0],
                    confidence: 1.0,
                })
                .collect(),
        })
    }
}

/// Translator stub counting its requests. With `moves` set, the region
/// is somewhere else once the translation is done (the app moved while
/// the model ran).
struct Counter(
    Arc<Mutex<u32>>,
    Arc<Mutex<Geometry>>,
    Arc<Mutex<Option<Geometry>>>,
);

#[async_trait]
impl Provider for Counter {
    fn id(&self) -> &str {
        "count"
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
        *self.0.lock() += 1;
        if let Some(to) = self.2.lock().take() {
            *self.1.lock() = to;
        }
        Ok(TaskOutput::Text(format!("[{text}]")))
    }
}

const AT: Geometry = [100, 100, 800, 400];

struct Run {
    pipeline: Pipeline,
    tracker: Tracker,
    lines: Arc<Mutex<Vec<String>>>,
    ocr: Arc<Mutex<u32>>,
    requests: Arc<Mutex<u32>>,
    events: Arc<Mutex<Vec<LiveEvent>>>,
    geometry: Geometry,
    /// Where the region is now, as the capture loop sees it.
    now: Arc<Mutex<Geometry>>,
    /// Where the region goes while the next translation runs.
    moves: Arc<Mutex<Option<Geometry>>>,
    follows: bool,
}

impl Run {
    fn new(follows: bool) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let store = SettingsStore::load_from(tmp.path().join("config.toml")).unwrap();
        let mut s = Settings::default();
        s.providers.ocr = TaskChain {
            chain: vec!["stub_ocr".into()],
            timeout_ms: 1000,
            ..TaskChain::default()
        };
        s.providers.translate = TaskChain {
            chain: vec!["count".into()],
            timeout_ms: 120_000,
            ..TaskChain::default()
        };
        s.providers.qr_handler.chain = vec![];
        store.save(s).unwrap();
        std::mem::forget(tmp);

        let lines: Arc<Mutex<Vec<String>>> = Arc::default();
        let ocr: Arc<Mutex<u32>> = Arc::default();
        let requests: Arc<Mutex<u32>> = Arc::default();
        let now = Arc::new(Mutex::new(AT));
        let moves: Arc<Mutex<Option<Geometry>>> = Arc::default();
        let mut providers: HashMap<String, ProviderHandle> = HashMap::new();
        providers.insert(
            "stub_ocr".into(),
            Arc::new(StubOcr(lines.clone(), ocr.clone())),
        );
        providers.insert(
            "count".into(),
            Arc::new(Counter(requests.clone(), now.clone(), moves.clone())),
        );
        Self {
            pipeline: Pipeline::with_providers(
                Arc::new(store),
                Arc::new(Storage::open_in_memory().unwrap()),
                providers,
            ),
            tracker: Tracker::new(),
            lines,
            ocr,
            requests,
            events: Arc::default(),
            geometry: AT,
            now,
            moves,
            follows,
        }
    }

    /// A picture per number: `picture(1) != picture(2)`.
    fn picture(n: u32, size: (u32, u32)) -> DynamicImage {
        let mut img = RgbaImage::from_pixel(size.0, size.1, Rgba([255, 255, 255, 255]));
        for yy in 20..40 {
            for xx in 0..(n * 60).min(size.0 - 10) {
                img.put_pixel(xx, yy, Rgba([0, 0, 0, 255]));
            }
        }
        DynamicImage::ImageRgba8(img)
    }

    fn with_env<R>(&mut self, f: impl FnOnce(&mut Tracker, &TickEnv<'_>) -> R) -> R {
        let events = self.events.clone();
        let emit = move |ev: LiveEvent| events.lock().push(ev);
        let at = self.now.clone();
        let geometry_now = move || Some(*at.lock());
        let env = TickEnv {
            pipeline: &self.pipeline,
            target_language: "ja",
            mode: ReadMode::Ui,
            history_kind: "lens",
            app: None,
            follows: self.follows,
            emit: &emit,
            geometry_now: &geometry_now,
        };
        f(&mut self.tracker, &env)
    }

    /// One tick showing picture `n` with `lines`.
    async fn tick(&mut self, n: u32, lines: &[&str], force: bool) -> Tick {
        *self.lines.lock() = lines.iter().map(|l| l.to_string()).collect();
        let frame = Frame {
            image: Self::picture(n, (self.geometry[2] as u32, self.geometry[3] as u32)),
            geometry: self.geometry,
            visible: None,
            known: Vec::new(),
            capture_ms: None,
        };
        let events = self.events.clone();
        let emit = move |ev: LiveEvent| events.lock().push(ev);
        let at = self.now.clone();
        let geometry_now = move || Some(*at.lock());
        let env = TickEnv {
            pipeline: &self.pipeline,
            target_language: "ja",
            mode: ReadMode::Ui,
            history_kind: "lens",
            app: None,
            follows: self.follows,
            emit: &emit,
            geometry_now: &geometry_now,
        };
        self.tracker.tick(frame, force, &env).await.unwrap()
    }

    /// The window moves to `to`, in a few steps like a drag.
    fn move_to(&mut self, to: Geometry) {
        let from = self.geometry;
        for k in 1..=3 {
            let step = [
                from[0] + (to[0] - from[0]) * k / 3,
                from[1] + (to[1] - from[1]) * k / 3,
                from[2] + (to[2] - from[2]) * k / 3,
                from[3] + (to[3] - from[3]) * k / 3,
            ];
            self.geometry = step;
            *self.now.lock() = step;
            self.with_env(|t, env| t.region_moved(step, env));
        }
    }

    /// Picture 1 with one line, translated and shown.
    async fn shown(&mut self) {
        assert_eq!(self.tick(1, &["Hello"], false).await, Tick::Settling);
        assert!(matches!(
            self.tick(1, &["Hello"], false).await,
            Tick::Translated { .. }
        ));
        self.take();
    }

    /// OCR runs, translation requests and events since the last call.
    fn take(&mut self) -> (u32, u32, Vec<LiveEvent>) {
        (
            std::mem::take(&mut *self.ocr.lock()),
            std::mem::take(&mut *self.requests.lock()),
            std::mem::take(&mut *self.events.lock()),
        )
    }
}

fn stale(events: &[LiveEvent]) -> bool {
    events.iter().any(|e| matches!(e, LiveEvent::Stale { .. }))
}

fn shown_again(events: &[LiveEvent]) -> bool {
    events.iter().any(
        |e| matches!(e, LiveEvent::Blocks { blocks, translating: false, .. } if !blocks.is_empty()),
    )
}

#[tokio::test]
async fn following_an_app_that_moves_reads_nothing_again() {
    let mut run = Run::new(true);
    run.shown().await;

    run.move_to([300, 250, 800, 400]);
    let (_, _, events) = run.take();
    assert!(
        !stale(&events),
        "translations hidden during the move: {events:?}"
    );

    // The drop reads at once, like a manual refresh: the translations
    // are sent again (the window may have hidden them, as on resuming
    // after a pause), nothing is read.
    assert_eq!(run.tick(1, &["Hello"], true).await, Tick::Unchanged);
    let (ocr, requests, events) = run.take();
    assert_eq!((ocr, requests), (0, 0));
    assert!(shown_again(&events), "{events:?}");

    // Later ticks compare with the picture after the move.
    assert_eq!(run.tick(1, &["Hello"], false).await, Tick::Unchanged);
    assert_eq!(run.take().0, 0);
}

#[tokio::test]
async fn a_moved_window_over_the_same_picture_shows_its_translations_again_unread() {
    let mut run = Run::new(false);
    run.shown().await;

    run.move_to([300, 250, 800, 400]);
    let (_, _, events) = run.take();
    assert!(
        stale(&events),
        "a window that can be dragged hides its translations"
    );

    assert_eq!(run.tick(1, &["Hello"], true).await, Tick::Unchanged);
    let (ocr, requests, events) = run.take();
    assert_eq!((ocr, requests), (0, 0));
    assert!(shown_again(&events), "{events:?}");
}

#[tokio::test]
async fn a_move_onto_another_picture_is_read() {
    let mut run = Run::new(true);
    run.shown().await;

    run.move_to([300, 250, 800, 400]);
    run.take();
    let tick = run.tick(2, &["Goodbye"], true).await;
    assert!(matches!(tick, Tick::Translated { .. }), "{tick:?}");
    let (ocr, requests, _) = run.take();
    assert_eq!((ocr, requests), (1, 1));
}

#[tokio::test]
async fn a_resize_is_read_again() {
    let mut run = Run::new(true);
    run.shown().await;

    run.move_to([100, 100, 700, 400]);
    let (_, _, events) = run.take();
    assert!(stale(&events), "boxes no longer line up after a resize");
    let tick = run.tick(1, &["Hello"], true).await;
    assert_eq!(tick, Tick::SameText);
    let (ocr, requests, _) = run.take();
    assert_eq!((ocr, requests), (1, 0), "same text: read, not translated");
}

#[tokio::test]
async fn text_waiting_for_its_reading_is_still_translated_after_a_move() {
    let mut run = Run::new(true);
    run.shown().await;

    // New text read once, then the app moves before it settles.
    assert_eq!(run.tick(2, &["Goodbye"], false).await, Tick::Settling);
    run.move_to([300, 250, 800, 400]);
    run.take();
    let tick = run.tick(2, &["Goodbye"], true).await;
    assert!(
        matches!(&tick, Tick::Translated { source, .. } if source == "Goodbye"),
        "{tick:?}"
    );
}

#[tokio::test]
async fn a_translation_finished_after_the_app_moved_is_shown_at_the_new_place() {
    let mut run = Run::new(true);
    let to = [300, 250, 800, 400];
    *run.moves.lock() = Some(to);
    assert_eq!(run.tick(1, &["Hello"], false).await, Tick::Settling);
    assert!(matches!(
        run.tick(1, &["Hello"], false).await,
        Tick::Translated { .. }
    ));
    let (_, requests, events) = run.take();
    assert_eq!(requests, 1);
    assert!(
        !events.iter().any(|e| matches!(
            e,
            LiveEvent::Blocks {
                translating: false,
                ..
            }
        )),
        "shown at the old place: {events:?}"
    );

    run.move_to(to);
    run.take();
    run.tick(1, &["Hello"], true).await;
    let (_, requests, events) = run.take();
    assert_eq!(requests, 0, "translated again");
    assert!(
        events.iter().any(
            |e| matches!(e, LiveEvent::Blocks { blocks, translating: false, .. }
            if blocks.iter().all(|b| b.translation.is_some()))
        ),
        "the finished translation never reached the window: {events:?}"
    );
}
