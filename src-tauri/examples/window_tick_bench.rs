//! Time the readings of one window-translation window on image files,
//! without capture and translation: what a debug and a release build
//! spend between the picture and the text.
//!
//! ```sh
//! cd src-tauri
//! RUST_LOG=moonlens_lib=info cargo run --release --example window_tick_bench -- a.png
//! ```
//!
//! Per image: tick 1 reads the picture (new text, confirming); tick 2
//! gets the same picture (the reading stands and is handed on to
//! translation, which has no engine here and fails at once); tick 3
//! gets the picture inverted (every line new, models warm).

use std::sync::Arc;
use std::time::Instant;

use moonlens_lib::{
    pipeline::Pipeline,
    plugins::registry::PluginRegistry,
    region_watcher::{Frame, ReadMode, TickEnv, Tracker},
    settings::SettingsStore,
    storage::Storage,
};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .try_init();
    let tmp = tempfile::tempdir()?;
    // No translation engine: the timings are the reading alone, also
    // where a translation model is installed.
    std::fs::write(
        tmp.path().join("config.toml"),
        "[providers.translate]\nchain = [\"bench.none\"]\n",
    )?;
    let store = Arc::new(SettingsStore::load_from(tmp.path().join("config.toml"))?);
    let plugins = Arc::new(PluginRegistry::load_from(
        tmp.path().join("plugins"),
        store.clone(),
    )?);
    let pipeline = Pipeline::new(store, Arc::new(Storage::open_in_memory()?), plugins);
    let emit = |_| {};
    let geometry_now = || None;
    for path in std::env::args().skip(1) {
        let image = image::open(&path)?;
        let geometry = [0, 0, image.width() as i32, image.height() as i32];
        let env = TickEnv {
            pipeline: &pipeline,
            target_language: "ja",
            mode: ReadMode::Ui,
            history_kind: moonlens_lib::pipeline::history_kind::LENS,
            app: None,
            follows: false,
            emit: &emit,
            geometry_now: &geometry_now,
        };
        // Load the models before timing, on a picture without text so
        // that no line of the image is known yet.
        let blank = image::DynamicImage::new_rgb8(image.width(), image.height());
        let mut warm = Tracker::new();
        let _ = warm
            .tick(
                Frame {
                    image: blank,
                    geometry,
                    visible: None,
                    known: Vec::new(),
                    capture_ms: None,
                },
                false,
                &env,
            )
            .await;
        let mut inverted = image.clone();
        inverted.invert();
        let mut tracker = Tracker::new();
        for (n, frame) in [image.clone(), image.clone(), inverted]
            .into_iter()
            .enumerate()
        {
            let t = Instant::now();
            let tick = tracker
                .tick(
                    Frame {
                        image: frame,
                        geometry,
                        visible: None,
                        known: Vec::new(),
                        capture_ms: None,
                    },
                    false,
                    &env,
                )
                .await;
            println!(
                "{path} {}x{} tick {}: {:?} in {} ms",
                image.width(),
                image.height(),
                n + 1,
                tick.map(|t| format!("{t:?}").chars().take(40).collect::<String>()),
                t.elapsed().as_millis()
            );
        }
    }
    Ok(())
}
