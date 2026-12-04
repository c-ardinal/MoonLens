//! Run the PDF page path of ファイル翻訳 on page images rendered ahead
//! (text layer → layout → translation, or OCR when a page has no text
//! layer) and print each `CaptureFlowResult` as JSON.
//!
//! Each `page.png` may come with `page.json` (the request meta of
//! `translate_document_page`: `{ "lines": [...], "earlier": [...] }`).
//! With `--chain`, each page gets the end of the page before as context,
//! as the page view does.
//!
//! ```sh
//! cd src-tauri
//! cargo run --release --example document_page_dump -- --chain p1.png p2.png > out.json
//! ```
//!
//! `MOONLENS_TARGET=en` translates into another language than Japanese.

use std::sync::Arc;

use moonlens_lib::{
    document_page::{apply_fonts, ocr_lines, split_cells, PageMeta},
    pipeline::Pipeline,
    plugins::registry::PluginRegistry,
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
    let target = std::env::var("MOONLENS_TARGET").unwrap_or_else(|_| "ja".into());
    // `MOONLENS_TIMEOUT_MS=300000`: a CPU-only machine needs longer per
    // OCR / translation request.
    if let Ok(ms) = std::env::var("MOONLENS_TIMEOUT_MS") {
        let ms: u64 = ms.parse()?;
        std::fs::write(
            tmp.path().join("config.toml"),
            format!(
                "[providers.translate]\ntimeout_ms = {ms}\n[providers.ocr]\ntimeout_ms = {ms}\n"
            ),
        )?;
    }
    let store = Arc::new(SettingsStore::load_from(tmp.path().join("config.toml"))?);
    let plugins = Arc::new(PluginRegistry::load_from(
        tmp.path().join("plugins"),
        store.clone(),
    )?);
    let pipeline = Pipeline::new(store, Arc::new(Storage::open_in_memory()?), plugins);
    let mut chain = false;
    let mut before: Vec<(String, String)> = Vec::new();
    let mut out = serde_json::Map::new();
    for path in std::env::args().skip(1) {
        if path == "--chain" {
            chain = true;
            continue;
        }
        let png = std::fs::read(&path)?;
        let meta_path = std::path::Path::new(&path).with_extension("json");
        let mut meta: PageMeta = match std::fs::read(&meta_path) {
            Ok(b) => serde_json::from_slice(&b)?,
            Err(_) => PageMeta::default(),
        };
        if chain {
            meta.earlier = before.clone();
        }
        let img = image::load_from_memory(&png)?;
        let rgba = img.to_rgba8();
        let rules = moonlens_lib::table_rules::Rules::of_pixels(
            rgba.width(),
            rgba.height(),
            rgba.as_raw(),
            4,
        );
        let cells = split_cells(&meta.lines, &rules);
        let lines = ocr_lines(&cells, img.width(), img.height());
        let started = std::time::Instant::now();
        let mut bundle = if lines.is_empty() {
            pipeline.analyze_capture(png).await?
        } else {
            let mut bundle = pipeline.analyze_known_lines(&img, &lines);
            apply_fonts(&mut bundle.blocks, &cells);
            bundle
        };
        bundle.earlier = meta.earlier;
        if bundle.needs_translation() {
            pipeline
                .translate_capture_as(&mut bundle, &target, None, "image")
                .await?;
        }
        eprintln!(
            "{path}: {} lines, {} blocks, {} ms",
            lines.len(),
            bundle.blocks.len(),
            started.elapsed().as_millis()
        );
        before = bundle
            .blocks
            .iter()
            .rev()
            .filter_map(|b| Some((b.source.clone(), b.translation.clone()?)))
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        out.insert(path, serde_json::to_value(&bundle)?);
    }
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}
