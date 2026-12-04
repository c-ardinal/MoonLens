//! macOS / Linux: screen in, translation out, on a real desktop.
//!
//! The counterpart of `lens_screen_windows_live` for the other two
//! platforms. Each fixture image is shown in a borderless topmost window
//! (`scripts/e2e/show-image.py`, Tk) and read back the way the app does:
//!
//! - range / Lens path: [`capture::capture_global_rect`] over the window,
//!   the call `lens::capture_lens` makes;
//! - range selector path: `xcap::Monitor::capture_image` of the whole
//!   monitor, cropped to the window.
//!
//! Each capture is compared with the source pixels, run through every
//! OCR engine on its own (PP-OCR, ocrs) and then through
//! [`Pipeline::run_capture_flow`] with the default settings. Captures and
//! `report.md` go to `MOONLENS_E2E_OUT` (CI uploads them).
//!
//! `#[ignore]`: needs a desktop (Linux: an X server such as Xvfb; macOS:
//! the screen recording permission), Python 3 with Tk, and the downloaded
//! models (`cargo run --example fetch_models`). Run with
//!
//! ```sh
//! cargo test --release --test lens_screen_unix_live -- --ignored --nocapture
//! ```
#![cfg(any(target_os = "macos", target_os = "linux"))]

use std::{
    fmt::Write as _,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use image::{DynamicImage, RgbaImage};
use moonlens_lib::{
    capture,
    pipeline::Pipeline,
    plugins::registry::PluginRegistry,
    providers::{Capability, TaskInput, TaskOutput},
    settings::SettingsStore,
    storage::Storage,
};

/// Window origin on the primary monitor, below the macOS menu bar.
const X0: i32 = 40;
const Y0: i32 = 80;

struct Case {
    name: &'static str,
    expect: &'static [&'static [&'static str]],
}

const CASES: &[Case] = &[
    Case {
        name: "english0001",
        expect: &[&["ステラ"], &["チーズ"], &["水曜"]],
    },
    Case {
        name: "english0002",
        expect: &[&["北風"], &["太陽"], &["旅人", "旅行者"]],
    },
    Case {
        name: "english0003",
        expect: &[&["虹"], &["雨"]],
    },
    Case {
        name: "english0004",
        expect: &[&["新聞"]],
    },
    Case {
        name: "synth_title_body",
        expect: &[&["狐", "キツネ", "きつね"], &["犬"]],
    },
    Case {
        name: "synth_ui_buttons",
        expect: &[&["ファイル"], &["ヘルプ"]],
    },
];

/// Show the fixture `png` at (X0, Y0); returns once it is drawn.
fn show(png: &std::path::Path) -> Child {
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../scripts/e2e/show-image.py");
    let python = std::env::var("MOONLENS_E2E_PYTHON").unwrap_or_else(|_| "python3".into());
    let mut child = Command::new(python)
        .arg(&script)
        .arg(png)
        .arg(X0.to_string())
        .arg(Y0.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start show-image.py");
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .expect("read show-image.py");
    assert_eq!(line.trim(), "ready", "show-image.py did not draw the image");
    // The window server composites the new window after Tk has drawn it.
    std::thread::sleep(Duration::from_millis(700));
    child
}

/// Capture of `w`x`h` logical pixels, scaled back to that size on a
/// HiDPI display (the screen holds `scale` times as many pixels).
fn logical(img: RgbaImage, w: u32, h: u32) -> RgbaImage {
    if img.dimensions() == (w, h) {
        img
    } else {
        image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle)
    }
}

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lens")
}

fn out_dir() -> PathBuf {
    let d = std::env::var_os("MOONLENS_E2E_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("moonlens-e2e"));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Mean absolute RGB difference (0..255) between two same-size images.
fn mean_abs_diff(a: &RgbaImage, b: &RgbaImage) -> f64 {
    if a.dimensions() != b.dimensions() {
        return f64::MAX;
    }
    let mut sum = 0u64;
    for (p, q) in a.pixels().zip(b.pixels()) {
        sum += p.0[..3]
            .iter()
            .zip(&q.0[..3])
            .map(|(x, y)| u64::from(x.abs_diff(*y)))
            .sum::<u64>();
    }
    sum as f64 / (a.width() as f64 * a.height() as f64 * 3.0)
}

fn has_kana(s: &str) -> bool {
    s.chars()
        .any(|c| ('\u{3041}'..='\u{30FF}').contains(&c) || c == 'ー')
}

fn recall(truth: &[String], ocr: &str) -> f64 {
    let norm = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| w.to_lowercase())
            .collect()
    };
    let have: std::collections::HashSet<String> = norm(ocr).into_iter().collect();
    let want = norm(&truth.join(" "));
    if want.is_empty() {
        return 1.0;
    }
    want.iter().filter(|w| have.contains(*w)).count() as f64 / want.len() as f64
}

/// A pipeline on default settings, plus `extra_toml` merged on top.
fn pipeline(extra_toml: &str) -> Pipeline {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = tmp.path().join("config.toml");
    if !extra_toml.is_empty() {
        std::fs::write(&cfg, extra_toml).unwrap();
    }
    let store = Arc::new(SettingsStore::load_from(cfg).unwrap());
    let plugins =
        Arc::new(PluginRegistry::load_from(tmp.path().join("plugins"), store.clone()).unwrap());
    std::mem::forget(tmp);
    Pipeline::new(store, Arc::new(Storage::open_in_memory().unwrap()), plugins)
}

const OCR_ENGINES: [&str; 2] = ["ppocr", "ocrs"];

#[tokio::test(flavor = "multi_thread")]
#[ignore = "live: needs a desktop session, Python Tk and the PP-OCR / plamo-3-translate-2b models"]
async fn screen_captures_are_recognised_and_translated() {
    let out = out_dir();
    let only = std::env::var("LENS_FIXTURE").ok();
    // MOONLENS_E2E_CONFIG: run the capture flow on a copy of a real
    // config.toml instead of the defaults.
    let default = pipeline(
        &std::env::var_os("MOONLENS_E2E_CONFIG")
            .map(|p| std::fs::read_to_string(p).unwrap())
            .unwrap_or_default(),
    );
    let single: Vec<(&str, Pipeline)> = OCR_ENGINES
        .iter()
        .map(|id| {
            (
                *id,
                // The first read also loads the model: a slow runner
                // needs longer than the app's 5 s for it.
                pipeline(&format!(
                    "[providers.ocr]\nchain = [\"{id}\"]\ntimeout_ms = 30000\n"
                )),
            )
        })
        .collect();

    let mut report = format!("# MoonLens {} screen E2E\n\n", std::env::consts::OS);
    if let Ok(ms) = xcap::Monitor::all() {
        for m in ms {
            let _ = writeln!(
                report,
                "- monitor {:?}: {:?}x{:?} at ({:?},{:?}), scale {:?}",
                m.name().ok(),
                m.width().ok(),
                m.height().ok(),
                m.x().ok(),
                m.y().ok(),
                m.scale_factor().ok()
            );
        }
    }
    let mut failures = Vec::new();

    for case in CASES {
        if only.as_deref().is_some_and(|o| o != case.name) {
            continue;
        }
        let src = image::open(fixtures_dir().join(format!("{}.png", case.name)))
            .unwrap()
            .to_rgba8();
        let gt: serde_json::Value = serde_json::from_slice(
            &std::fs::read(fixtures_dir().join(format!("{}.json", case.name))).unwrap(),
        )
        .unwrap();
        let truth: Vec<String> = gt["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l.as_str().unwrap().to_string())
            .collect();
        let (w, h) = src.dimensions();

        let mut window = show(&fixtures_dir().join(format!("{}.png", case.name)));

        // Range / Lens path.
        let range = capture::capture_global_rect(X0, Y0, w, h)
            .map(|i| logical(i.to_rgba8(), w, h))
            .map_err(|e| e.to_string());
        // Range selector path: full monitor, then crop.
        let selector = xcap::Monitor::from_point(X0, Y0)
            .and_then(|m| {
                let (mx, my) = (m.x()?, m.y()?);
                let full = m.capture_image()?;
                // Monitor pixels per logical pixel (2 on a Retina display).
                let s = full.width() as f64 / f64::from(m.width()?);
                let px = |v: f64| (v * s).round() as u32;
                Ok(logical(
                    image::imageops::crop_imm(
                        &full,
                        px(f64::from(X0 - mx)),
                        px(f64::from(Y0 - my)),
                        px(f64::from(w)),
                        px(f64::from(h)),
                    )
                    .to_image(),
                    w,
                    h,
                ))
            })
            .map_err(|e| e.to_string());
        let _ = window.kill();
        let _ = window.wait();
        std::thread::sleep(Duration::from_millis(200));

        let _ = writeln!(report, "\n## {} ({w}x{h})\n", case.name);
        for (path, cap) in [("range", range), ("selector", selector)] {
            let label = format!("{}/{path}", case.name);
            let img = match cap {
                Ok(i) => i,
                Err(e) => {
                    failures.push(format!("{label}: capture failed: {e}"));
                    let _ = writeln!(report, "- {path}: capture FAILED: {e}");
                    continue;
                }
            };
            let dimg = DynamicImage::ImageRgba8(img.clone());
            let png = capture::png_bytes(&dimg).unwrap();
            std::fs::write(out.join(format!("{}-{path}.png", case.name)), &png).unwrap();
            let diff = mean_abs_diff(&img, &src);
            let stats = moonlens_lib::intent::image_stats(&dimg);
            let _ = writeln!(
                report,
                "- {path}: {}x{}, pixel diff vs source {diff:.1}, luma {:?}, intent {:?}",
                img.width(),
                img.height(),
                stats.map(|s| (s.mean.round(), s.std.round())),
                moonlens_lib::intent::classify(&dimg)
            );
            if diff > 8.0 {
                failures.push(format!(
                    "{label}: capture differs from the screen (diff {diff:.1})"
                ));
            }

            // Each OCR engine on its own.
            for (id, p) in &single {
                let t = Instant::now();
                let r = p
                    .run(
                        Capability::Ocr,
                        TaskInput::Ocr {
                            image_png: png.clone(),
                            languages: vec![],
                        },
                    )
                    .await;
                let ms = t.elapsed().as_millis();
                match r {
                    Ok(r) => {
                        let text = match &r.output {
                            TaskOutput::Ocr { lines } => lines
                                .iter()
                                .map(|l| l.text.as_str())
                                .collect::<Vec<_>>()
                                .join(" / "),
                            _ => String::new(),
                        };
                        let rc = recall(&truth, &text);
                        let _ = writeln!(
                            report,
                            "  - OCR {id}: {ms} ms, recall {:.0}%: {}",
                            rc * 100.0,
                            text.chars().take(160).collect::<String>()
                        );
                        if *id != "ocrs" && rc < 0.9 {
                            failures.push(format!("{label}: OCR {id} recall {:.0}%", rc * 100.0));
                        }
                    }
                    Err(e) => {
                        let _ = writeln!(report, "  - OCR {id}: FAILED after {ms} ms: {e}");
                        if *id != "ocrs" {
                            failures.push(format!("{label}: OCR {id} failed: {e}"));
                        }
                    }
                }
            }

            // The app's capture flow on default settings.
            let t = Instant::now();
            match default.run_capture_flow(png).await {
                Err(e) => {
                    let _ = writeln!(report, "  - flow: FAILED: {e}");
                    failures.push(format!("{label}: capture flow failed: {e}"));
                }
                Ok(b) => {
                    let translation = match &b.result.output {
                        TaskOutput::Text(t) => t.clone(),
                        other => format!("{other:?}"),
                    };
                    let _ = writeln!(
                        report,
                        "  - flow: {} ms, intent {:?}, provider {}, {} blocks\n    - src: {}\n    - ja: {}",
                        t.elapsed().as_millis(),
                        b.intent,
                        b.result.used_provider,
                        b.blocks.len(),
                        b.source_text.clone().unwrap_or_default().replace('\n', " "),
                        translation.replace('\n', " ")
                    );
                    if b.blocks.is_empty() {
                        failures.push(format!("{label}: no text blocks ({:?})", b.result.output));
                    }
                    if !has_kana(&translation) {
                        failures.push(format!("{label}: no Japanese in {translation:?}"));
                    }
                    for group in case.expect {
                        if !group.iter().any(|w| translation.contains(w)) {
                            failures.push(format!("{label}: none of {group:?} in translation"));
                        }
                    }
                }
            }
        }
    }

    let _ = writeln!(report, "\n## Failures\n");
    for f in &failures {
        let _ = writeln!(report, "- {f}");
    }
    std::fs::write(out.join("report.md"), &report).unwrap();
    println!("{report}");
    assert!(failures.is_empty(), "failures:\n{}", failures.join("\n"));
}
