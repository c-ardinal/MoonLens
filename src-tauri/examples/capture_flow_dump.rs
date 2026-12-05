//! Run the real capture pipeline (OCR → layout → translation) on image
//! files and print each `CaptureFlowResult` as JSON, the same payload
//! the overlays render. Used to check the in-place layout end to end.
//!
//! ```sh
//! cd src-tauri
//! cargo run --release --example capture_flow_dump -- a.png b.png > out.json
//! ```
//!
//! `MOONLENS_ANALYZE_ONLY=N`: no translation; the layout stage (OCR lines →
//! blocks) is run N more times and its mean time printed to stderr, for
//! comparing the analysis before and after a change.

use std::sync::Arc;

use moonlens_lib::{
    pipeline::Pipeline, plugins::registry::PluginRegistry, settings::SettingsStore,
    storage::Storage,
};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // `RUST_LOG=moonlens_lib=debug` prints the pipeline's timings to stderr.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .try_init();
    let tmp = tempfile::tempdir()?;
    // `MOONLENS_TARGET=fr` translates into another language than the default.
    let mut config = String::new();
    if let Ok(lang) = std::env::var("MOONLENS_TARGET") {
        config += &format!("[subtitle]\ntarget_language = \"{lang}\"\n");
    }
    // `MOONLENS_OCR_BOXES=1` adds each block's OCR readings and confidences.
    if std::env::var_os("MOONLENS_OCR_BOXES").is_some() {
        config += "[developer]\nenabled = true\nocr_boxes = true\n";
    }
    if !config.is_empty() {
        std::fs::write(tmp.path().join("config.toml"), config)?;
    }
    let store = Arc::new(SettingsStore::load_from(tmp.path().join("config.toml"))?);
    let plugins = Arc::new(PluginRegistry::load_from(
        tmp.path().join("plugins"),
        store.clone(),
    )?);
    let pipeline = Pipeline::new(store, Arc::new(Storage::open_in_memory()?), plugins);
    let mut out = serde_json::Map::new();
    let analyze_only = std::env::var("MOONLENS_ANALYZE_ONLY")
        .ok()
        .and_then(|n| n.parse::<u32>().ok());
    for path in std::env::args().skip(1) {
        let png = std::fs::read(&path)?;
        let bundle = match analyze_only {
            Some(runs) => {
                let img = image::load_from_memory(&png)?;
                let (bundle, lines) = pipeline.analyze_capture_lines(png, None).await?;
                let started = std::time::Instant::now();
                for _ in 0..runs {
                    std::hint::black_box(pipeline.analyze_known_lines(&img, &lines));
                }
                eprintln!(
                    "{path}: {} lines, layout {:.2} ms",
                    lines.len(),
                    started.elapsed().as_secs_f64() * 1e3 / f64::from(runs.max(1))
                );
                bundle
            }
            None => pipeline.run_capture_flow(png).await?,
        };
        out.insert(path, serde_json::to_value(&bundle)?);
    }
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}
