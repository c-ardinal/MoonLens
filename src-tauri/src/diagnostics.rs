//! Diagnostics export (settings › developer): one zip with what a
//! problem report needs — a summary of the PC and the app's state, the
//! settings file and the logs.
//!
//! Nothing leaves the PC: the user picks where the zip is written. The
//! user's home folder is written as `~` in every file, so the zip can
//! be handed on without the account name the paths carry.

use std::io::{Seek, Write};
use std::path::Path;

use chrono::{DateTime, Local};

use crate::loaded_models::{Device, Loaded, State};
use crate::settings::schema::Settings;

/// One file of the zip: its name inside the zip and its content.
pub type Entry = (String, Vec<u8>);

/// Name the save dialog suggests, e.g.
/// `MoonLens-diagnostics-20261203-214500.zip`.
pub fn file_name(now: DateTime<Local>) -> String {
    format!("MoonLens-diagnostics-{}.zip", now.format("%Y%m%d-%H%M%S"))
}

/// The user's home folder, as the paths in the logs spell it.
pub fn home_dir() -> Option<String> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var(var).ok().filter(|h| !h.is_empty())
}

/// `text` with `home` written as `~`, also where it appears with
/// doubled backslashes (`{:?}` of a path) or forward slashes. Windows
/// paths ignore case, so the match does too (ASCII). A home of a few
/// characters (`/`, `C:\`) would hit unrelated text and is left alone.
pub fn mask_home(text: &str, home: &str) -> String {
    let home = home.trim_end_matches(['\\', '/']);
    if home.len() < 4 {
        return text.to_string();
    }
    let mut spellings = vec![
        home.replace('\\', "\\\\"),
        home.to_string(),
        home.replace('\\', "/"),
    ];
    spellings.dedup();
    let mut out = text.to_string();
    for s in spellings {
        out = replace_ignore_ascii_case(&out, &s, "~");
    }
    out
}

fn replace_ignore_ascii_case(text: &str, from: &str, to: &str) -> String {
    let (hay, needle) = (text.to_ascii_lowercase(), from.to_ascii_lowercase());
    // ASCII lowering keeps every byte offset, so offsets in `hay` are
    // offsets in `text`.
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (at, _) in hay.match_indices(&needle) {
        // A longer name that starts the same (`Admin` in
        // `Administrator`) is another folder.
        let next = hay[at + needle.len()..].chars().next();
        if at < last || next.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.')) {
            continue;
        }
        out.push_str(&text[last..at]);
        out.push_str(to);
        last = at + needle.len();
    }
    out.push_str(&text[last..]);
    out
}

/// Write `entries` as a zip to `out`, masking `home` in every file. All
/// entries are text; a log cut off mid-character by a crash is read
/// with the broken bytes replaced, so its paths are masked too.
pub fn write_zip<W: Write + Seek>(
    out: W,
    entries: &[Entry],
    home: Option<&str>,
) -> zip::result::ZipResult<()> {
    let mut zip = zip::ZipWriter::new(out);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in entries {
        zip.start_file(name.as_str(), options)?;
        match home {
            Some(home) => {
                zip.write_all(mask_home(&String::from_utf8_lossy(bytes), home).as_bytes())?
            }
            None => zip.write_all(bytes)?,
        }
    }
    zip.finish()?;
    Ok(())
}

/// What the summary reports, gathered by [`collect`]. Kept apart from
/// the gathering so the text can be checked without a PC to read.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub exported: String,
    pub version: String,
    pub os: String,
    pub arch: String,
    pub ui_language: String,
    pub config_path: String,
    pub log_dir: String,
    pub models_dir: String,
    pub cpu_name: String,
    pub cpu_cores: usize,
    pub cpu_supported: bool,
    pub ram_total: u64,
    pub ram_available: u64,
    pub disk_free: Option<u64>,
    pub webview: String,
    pub vc_runtime: Option<String>,
    pub use_gpu: bool,
    pub gpu_probe: String,
    /// One line per GPU.
    pub gpus: Vec<String>,
    pub offload_devices: Vec<String>,
    pub log_level: String,
    pub idle_unload_minutes: u32,
    pub usage: crate::perf::Sample,
    /// The list of settings › developer › 読込済モデル.
    pub models: Vec<Loaded>,
}

fn size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= 1024.0 * MB {
        format!("{:.2} GB", b / (1024.0 * MB))
    } else {
        format!("{:.1} MB", b / MB)
    }
}

/// `summary.txt`. English, like the logs it sits beside.
pub fn summary(f: &Facts) -> String {
    let mut s = String::new();
    let mut line = |k: &str, v: &str| s.push_str(&format!("{k:<22}{v}\n"));
    line("MoonLens diagnostics", "");
    line("Exported", &f.exported);
    line("", "");
    line("[App]", "");
    line("Version", &f.version);
    line("UI language", &f.ui_language);
    line("Config file", &f.config_path);
    line("Log folder", &f.log_dir);
    line("Models folder", &f.models_dir);
    line("", "");
    line("[System]", "");
    line("OS", &f.os);
    line("Architecture", &f.arch);
    line("CPU", &f.cpu_name);
    line("Logical cores", &f.cpu_cores.to_string());
    line(
        "CPU instructions",
        if f.cpu_supported {
            "supported"
        } else {
            "missing (AVX2/FMA/BMI2)"
        },
    );
    line(
        "RAM",
        &format!(
            "{} total, {} available",
            size(f.ram_total),
            size(f.ram_available)
        ),
    );
    line(
        "Models disk free",
        &f.disk_free.map_or("unknown".into(), size),
    );
    line("WebView", &f.webview);
    if let Some(vc) = &f.vc_runtime {
        line("MSVCP140.dll", vc);
    }
    line("", "");
    line("[GPU]", "");
    line("Use GPU (setting)", if f.use_gpu { "on" } else { "off" });
    line("Probe", &f.gpu_probe);
    if f.gpus.is_empty() {
        line("Devices", "none");
    }
    for g in &f.gpus {
        line("Device", g);
    }
    line(
        "Offload devices",
        &if f.offload_devices.is_empty() {
            "none".to_string()
        } else {
            f.offload_devices.join(", ")
        },
    );
    line("", "");
    line("[Settings]", "");
    line("Log level", &f.log_level);
    line("Idle unload", &format!("{} min", f.idle_unload_minutes));
    line("", "");
    line("[Usage]", "");
    let u = &f.usage;
    line("CPU", &format!("{:.1} %", u.cpu_percent));
    line("Memory app", &size(u.app_bytes));
    line("Memory models", &size(u.model_bytes));
    line("Memory WebView", &size(u.webview_bytes));
    if let Some(p) = u.gpu_percent {
        line("GPU", &format!("{p:.1} %"));
    }
    if let Some(v) = u.vram_bytes {
        line("VRAM", &size(v));
    }
    line("", "");
    line("[Loaded models]", "");
    if f.models.is_empty() {
        line("(none)", "");
    }
    for m in &f.models {
        let vram = m.vram.map_or("unknown".to_string(), |v| {
            format!(
                "{}{}",
                size(v.bytes),
                if v.estimated { " (estimated)" } else { "" }
            )
        });
        s.push_str(&format!(
            "- {} {}\n    device    {}\n    memory    {}\n    vram      {}\n    state     {}\n",
            format!("{:?}", m.role).to_lowercase(),
            m.name,
            device(&m.device),
            size(m.ram_bytes),
            vram,
            state(&m.state)
        ));
    }
    s
}

fn device(d: &Device) -> String {
    let mut out = d
        .gpu
        .as_ref()
        .map_or("CPU".to_string(), |g| format!("GPU {g}"));
    if let Some((on_gpu, all)) = d.layers {
        out.push_str(&format!(" ({on_gpu}/{all} layers)"));
    }
    if let Some(r) = d.runtime {
        out.push_str(&format!(" [{r}]"));
    }
    out
}

fn state(s: &State) -> String {
    match s {
        State::Busy => "busy".into(),
        State::Waiting => "waiting (open window or subtitles)".into(),
        State::Idle {
            idle_secs,
            release_in_secs,
        } => match release_in_secs {
            Some(r) => format!("idle {idle_secs} s, freed in {r} s"),
            None => format!("idle {idle_secs} s"),
        },
        State::Releasing => "releasing".into(),
    }
}

/// Gather the facts of this PC and run. Takes a moment (process and
/// GPU listing): call off the async runtime.
pub fn collect(settings: &Settings, config_path: &Path, models: Vec<Loaded>) -> Facts {
    use sysinfo::{MemoryRefreshKind, RefreshKind, System};
    let profile = crate::setup::SystemProfile::detect(settings.performance.use_gpu_if_available);
    let sys = System::new_with_specifics(
        RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram()),
    );
    let os = format!(
        "{} (kernel {})",
        System::long_os_version().unwrap_or_else(|| std::env::consts::OS.into()),
        System::kernel_version().unwrap_or_default()
    );
    let gpus = profile
        .gpus
        .iter()
        .map(|g| {
            format!(
                "{} ({}, {}{})",
                g.name,
                g.backend,
                size(g.memory_total),
                if g.integrated { ", integrated" } else { "" }
            )
        })
        .collect();
    Facts {
        exported: Local::now().format("%Y-%m-%d %H:%M:%S %:z").to_string(),
        version: crate::build_version(),
        os,
        arch: std::env::consts::ARCH.into(),
        ui_language: settings.appearance.ui_language.clone(),
        config_path: config_path.display().to_string(),
        log_dir: crate::log_dir()
            .map(|d| d.display().to_string())
            .unwrap_or_default(),
        models_dir: crate::providers::ocr_ocrs::default_models_dir()
            .map(|d| d.display().to_string())
            .unwrap_or_default(),
        cpu_name: profile.cpu_name,
        cpu_cores: profile.cpu_cores,
        cpu_supported: profile.cpu_supported,
        ram_total: profile.ram_total,
        ram_available: sys.available_memory(),
        disk_free: profile.disk_free,
        webview: tauri::webview_version().unwrap_or_else(|e| format!("unknown ({e})")),
        vc_runtime: crate::vc_runtime::describe(),
        use_gpu: profile.use_gpu,
        gpu_probe: gpu_probe(),
        gpus,
        offload_devices: crate::gpu::offload_devices(),
        log_level: format!("{:?}", settings.developer.log_level).to_lowercase(),
        idle_unload_minutes: settings.performance.model_idle_unload_minutes,
        usage: usage_now(),
        models,
    }
}

/// Interval the CPU and GPU load of the summary is measured over.
const USAGE_WINDOW: std::time::Duration = std::time::Duration::from_secs(1);

/// Usage over the last [`USAGE_WINDOW`]. Load is time used since the
/// previous reading: the first reading of a run has none, and one left
/// by the overlay long ago would average over minutes.
fn usage_now() -> crate::perf::Sample {
    crate::perf::sample();
    std::thread::sleep(USAGE_WINDOW);
    crate::perf::sample()
}

#[cfg(feature = "local-llm")]
fn gpu_probe() -> String {
    use crate::gpu::probe::Outcome;
    match crate::gpu::probe::result() {
        Outcome::Listed(g) => format!("ok ({} listed)", g.len()),
        Outcome::Crashed(detail) => format!("crashed: {detail}"),
        Outcome::Unavailable => "child not started (listed in process)".into(),
        Outcome::InProcess => "no child on this platform (listed in process)".into(),
    }
}

#[cfg(not(feature = "local-llm"))]
fn gpu_probe() -> String {
    "not built".into()
}

/// The files of the zip: summary, settings file, logs and the record
/// of the last crash (each only when present).
pub fn entries(facts: &Facts, config_path: &Path, log_dir: Option<&Path>) -> Vec<Entry> {
    let mut out = vec![("summary.txt".to_string(), summary(facts).into_bytes())];
    out.push((
        "config.toml".into(),
        std::fs::read(config_path)
            .unwrap_or_else(|_| b"# No config.toml: all settings are defaults.\n".to_vec()),
    ));
    if let Some(dir) = log_dir {
        for name in [
            "moonlens.log",
            "moonlens.log.1",
            crate::crash_guard::CRASH_FILE,
        ] {
            if let Ok(bytes) = std::fs::read(dir.join(name)) {
                out.push((format!("logs/{name}"), bytes));
            }
        }
    }
    out
}

/// Gather everything and write the zip to `path`.
pub fn export(
    path: &Path,
    settings: &Settings,
    config_path: &Path,
    models: Vec<Loaded>,
) -> anyhow::Result<()> {
    let facts = collect(settings, config_path, models);
    let entries = entries(&facts, config_path, crate::log_dir().as_deref());
    // Written beside the target first: a failure leaves no broken zip.
    let tmp = path.with_extension("zip.part");
    let result = std::fs::File::create(&tmp)
        .map_err(anyhow::Error::from)
        .and_then(|f| Ok(write_zip(f, &entries, home_dir().as_deref())?))
        .and_then(|()| Ok(std::fs::rename(&tmp, path)?));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn home_is_masked_in_every_spelling() {
        let home = r"C:\Users\Admin";
        let text = r#"loaded C:\Users\Admin\AppData\x.gguf; dbg "C:\\Users\\Admin\\a"; c:/users/admin/b; C:\Users\Administrator; C:\Users\Admin"#;
        assert_eq!(
            mask_home(text, home),
            r#"loaded ~\AppData\x.gguf; dbg "~\\a"; ~/b; C:\Users\Administrator; ~"#
        );
        assert_eq!(mask_home("/home/dana/.config", "/home/dana/"), "~/.config");
    }

    #[test]
    fn short_home_is_left_alone() {
        assert_eq!(mask_home(r"C:\a", r"C:\"), r"C:\a");
        assert_eq!(mask_home("/etc", "/"), "/etc");
    }

    #[test]
    fn masking_keeps_non_ascii_text() {
        assert_eq!(
            mask_home("翻訳 /home/ÄÖ/x /home/äö/y", "/home/äö"),
            "翻訳 /home/ÄÖ/x ~/y"
        );
    }

    #[test]
    fn file_name_carries_the_local_time() {
        use chrono::TimeZone;
        let t = Local.with_ymd_and_hms(2026, 12, 3, 21, 45, 0).unwrap();
        assert_eq!(file_name(t), "MoonLens-diagnostics-20261203-214500.zip");
    }

    #[test]
    fn zip_holds_every_entry_with_home_masked() {
        let entries = vec![
            ("summary.txt".to_string(), b"cfg /home/dana/x".to_vec()),
            (
                "logs/moonlens.log".to_string(),
                b"open /home/dana/y".to_vec(),
            ),
            // Cut off mid-character (a crash): still masked.
            (
                "logs/moonlens.log.1".to_string(),
                b"at /home/dana/z \xe7\xbf".to_vec(),
            ),
        ];
        let mut buf = std::io::Cursor::new(Vec::new());
        write_zip(&mut buf, &entries, Some("/home/dana")).unwrap();
        let mut zip = zip::ZipArchive::new(buf).unwrap();
        let mut read = |name: &str| {
            let mut v = Vec::new();
            zip.by_name(name).unwrap().read_to_end(&mut v).unwrap();
            v
        };
        assert_eq!(read("summary.txt"), b"cfg ~/x");
        assert_eq!(read("logs/moonlens.log"), b"open ~/y");
        assert_eq!(
            String::from_utf8(read("logs/moonlens.log.1")).unwrap(),
            "at ~/z \u{fffd}"
        );
    }

    #[test]
    fn entries_take_config_logs_and_crash_record_when_present() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        std::fs::create_dir(&logs).unwrap();
        std::fs::write(logs.join("moonlens.log"), "now").unwrap();
        std::fs::write(logs.join(crate::crash_guard::CRASH_FILE), "crash").unwrap();
        let config = dir.path().join("config.toml");
        let names = |e: Vec<Entry>| e.into_iter().map(|(n, _)| n).collect::<Vec<_>>();

        let without_config = entries(&Facts::default(), &config, Some(&logs));
        assert!(String::from_utf8_lossy(&without_config[1].1).contains("defaults"));
        assert_eq!(
            names(without_config),
            [
                "summary.txt",
                "config.toml",
                "logs/moonlens.log",
                "logs/last-crash.txt"
            ]
        );

        std::fs::write(&config, "[developer]\n").unwrap();
        let with_config = entries(&Facts::default(), &config, None);
        assert_eq!(with_config[1].1, b"[developer]\n");
        assert_eq!(names(with_config), ["summary.txt", "config.toml"]);
    }

    #[test]
    fn summary_lists_loaded_models_and_gpus() {
        let facts = Facts {
            version: "0.1.0 (abc)".into(),
            gpus: vec!["RTX 4080 (Vulkan, 16.00 GB)".into()],
            models: vec![Loaded {
                id: 1,
                role: crate::loaded_models::Role::Translation,
                name: "plamo.gguf".into(),
                device: Device {
                    gpu: Some("Vulkan0: RTX 4080".into()),
                    layers: Some((29, 29)),
                    runtime: None,
                },
                ram_bytes: 512 * 1024 * 1024,
                vram: Some(crate::loaded_models::Vram {
                    bytes: 3 * 1024 * 1024 * 1024,
                    estimated: true,
                }),
                state: State::Idle {
                    idle_secs: 42,
                    release_in_secs: Some(558),
                },
            }],
            ..Facts::default()
        };
        let s = summary(&facts);
        assert!(s.contains("0.1.0 (abc)"));
        assert!(s.contains("RTX 4080 (Vulkan, 16.00 GB)"));
        assert!(s.contains("- translation plamo.gguf"));
        assert!(s.contains("GPU Vulkan0: RTX 4080 (29/29 layers)"));
        assert!(s.contains("512.0 MB"));
        assert!(s.contains("3.00 GB (estimated)"));
        assert!(s.contains("idle 42 s, freed in 558 s"));
    }

    #[test]
    fn summary_says_when_nothing_is_loaded() {
        assert!(summary(&Facts::default()).contains("(none)"));
    }
}
