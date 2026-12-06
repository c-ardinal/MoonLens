//! MoonLens library entry point.
//!
//! The binary crate delegates to `run()`; keeping the top-level logic in a
//! library makes it easier to embed in tests or alternate frontends.

pub mod align;
pub mod app;
pub mod app_icon;
pub mod app_identity;
pub mod attach;
pub mod audio;
pub mod audio_apps;
pub mod auto_hide;
pub mod autostart;
pub mod block_analysis;
pub mod capture;
pub mod clipboard;
pub mod conversation;
pub mod cpu;
pub mod crash_guard;
pub mod diagnostics;
pub mod document_page;
pub mod document_record;
pub mod erase;
pub mod file_subtitle;
pub mod follow;
pub mod foreign_window;
pub mod gpu;
pub mod history_file;
pub mod hotkey;
pub mod i18n;
pub mod intent;
pub mod ipc;
pub mod lang;
pub mod layout;
pub mod layout_sets;
pub mod lens;
pub mod lens_control;
pub mod lens_drag;
pub mod lens_fit;
pub mod lens_shield;
pub mod lens_text;
pub mod loaded_models;
pub mod macos_capture;
pub mod macos_permissions;
pub mod magnifier;
pub mod media_audio;
pub mod model_idle;
pub mod models_dir;
pub mod notices;
pub mod ocr_cleanup;
pub mod perf;
pub mod pipeline;
#[cfg(test)]
mod pipeline_tests;
pub mod plugins;
pub mod providers;
pub mod region_watcher;
pub mod scan_margin;
pub mod screen_text;
pub mod scroll;
pub mod settings;
pub mod setup;
pub mod speech;
#[cfg(windows)]
mod splash;
pub mod startup;
pub mod step_timing;
pub mod storage;
pub mod stream;
pub mod subtitle;
pub mod subtitle_burn;
pub mod subtitle_filter;
pub mod subtitle_mouse;
pub mod subtitle_record;
pub mod subtitle_revise;
pub mod table_rules;
pub mod text_style;
pub mod translate_plan;
pub mod translation_cache;
pub mod trigger;
pub mod trigger_watch;
#[cfg(windows)]
pub mod trigger_win;
pub mod user_error;
pub mod vc_runtime;
#[cfg(windows)]
mod webview2;
pub mod window_ready;
pub mod x11_capture;

use std::sync::OnceLock;

use tracing_subscriber::{fmt, prelude::*, reload, EnvFilter, Registry};

/// Swaps the log filter when Settings → developer.log_level changes.
static LOG_FILTER: OnceLock<reload::Handle<EnvFilter, Registry>> = OnceLock::new();

pub fn run() {
    // Helper processes of this executable: no app, no splash.
    #[cfg(feature = "local-llm")]
    if gpu::probe::child_main() {
        return;
    }
    if crash_guard::report_main() {
        return;
    }
    startup::begin();
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let (filter, handle) = reload::Layer::new(filter);
    // Release builds on Windows have no console, so stdout alone loses
    // every log line. Also write to `<local data>/io.moonlens.app/logs`.
    let file_layer = open_log_file().map(|f| {
        fmt::layer()
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(f))
    });
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer())
        .with(file_layer)
        .init();
    let _ = LOG_FILTER.set(handle);
    // First line of every run, so a log shows which build wrote it.
    tracing::info!(
        "MoonLens {} start (pid {}, exe {:?})",
        build_version(),
        std::process::id(),
        std::env::current_exe().unwrap_or_default()
    );
    // Release builds abort on panic; record it in the log file first.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("panic: {info}");
        default_hook(info);
        // The process ends here: say so instead of vanishing.
        if cfg!(panic = "abort") {
            crash_guard::on_crash(crash_guard::Cause::Unknown, "panic");
        }
    }));
    crash_guard::install(log_dir().as_deref());
    crash_guard::notice_previous();
    #[cfg(windows)]
    if let Err(e) = tauri::webview_version() {
        tracing::error!("WebView2 runtime not found: {e}");
        startup::shown();
        webview2::explain_missing();
        return;
    }
    let built = app::build();
    startup::shown();
    built.expect("failed to build Tauri app");
}

/// Package version plus the commit it was built from, e.g.
/// `0.1.0 (1a2b3c4d5)`.
pub fn build_version() -> String {
    match env!("MOONLENS_COMMIT") {
        "" => env!("CARGO_PKG_VERSION").to_string(),
        c => format!("{} ({c})", env!("CARGO_PKG_VERSION")),
    }
}

/// Log file size that triggers rotation at start-up (one old file kept).
const LOG_ROTATE_BYTES: u64 = 5 * 1024 * 1024;

/// `<local data>/io.moonlens.app/logs` (`%LOCALAPPDATA%` on Windows).
pub fn log_dir() -> Option<std::path::PathBuf> {
    providers::ocr_ocrs::local_data_base()
        .map(|b| b.join(providers::ocr_ocrs::APP_IDENTIFIER).join("logs"))
}

/// Open `moonlens.log` for appending, moving a file over
/// [`LOG_ROTATE_BYTES`] to `moonlens.log.1` first. `None` when the
/// folder cannot be created: logging then stays on stdout only.
fn open_log_file() -> Option<std::fs::File> {
    let dir = log_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("moonlens.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_ROTATE_BYTES) {
        let _ = std::fs::rename(&path, dir.join("moonlens.log.1"));
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()
}

/// Apply the configured log level. `RUST_LOG`, when set, still wins so
/// developers keep their own filter.
pub fn apply_log_level(level: settings::schema::LogLevel) {
    if std::env::var_os("RUST_LOG").is_some() {
        return;
    }
    let directive = match level {
        settings::schema::LogLevel::Trace => "trace",
        settings::schema::LogLevel::Debug => "debug",
        settings::schema::LogLevel::Info => "info",
        settings::schema::LogLevel::Warn => "warn",
        settings::schema::LogLevel::Error => "error",
    };
    if let Some(handle) = LOG_FILTER.get() {
        let _ = handle.modify(|f| *f = EnvFilter::new(directive));
    }
}
