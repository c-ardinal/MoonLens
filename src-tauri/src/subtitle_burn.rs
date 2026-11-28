//! Subtitles burnt into a copy of the video.
//!
//! MoonLens hands the work to an `ffmpeg` executable: it decodes the
//! video, draws the subtitles with libass and encodes the result frame
//! by frame, so memory stays flat whatever the length or resolution.
//! The audio is copied as it is. This module writes the subtitles as an
//! ASS script (style, size and line breaks fitted to the frame), picks
//! the encoder the PC can run (GPU first), and runs and stops ffmpeg.

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use serde::Serialize;

use crate::storage::SubtitleLine;
use crate::subtitle_record::ExportContent;

/// What ffmpeg says of the input before it starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Probe {
    pub duration_ms: Option<u64>,
    /// Time the file's clock starts at (`start:`); ffmpeg shifts it to 0.
    pub start_ms: u64,
    pub width: u32,
    pub height: u32,
    /// Bitrate of the video stream, else of the whole file.
    pub video_kbps: Option<u32>,
    pub has_audio: bool,
}

/// Read [`Probe`] from the banner `ffmpeg -i <file>` prints on stderr.
pub fn parse_probe(banner: &str) -> Option<Probe> {
    let mut probe = Probe::default();
    let mut file_kbps = None;
    // Side data lines (rotation) belong to the stream line above them.
    let mut in_video = false;
    for line in banner.lines().map(str::trim) {
        if line.starts_with("Stream #") {
            in_video = false;
        }
        if let Some(rest) = line.strip_prefix("Duration: ") {
            probe.duration_ms = rest.split(',').next().and_then(parse_clock);
            probe.start_ms = rest
                .split("start: ")
                .nth(1)
                .and_then(|v| v.split(',').next()?.trim().parse::<f64>().ok())
                .filter(|v| *v > 0.0)
                .map_or(0, |v| (v * 1000.0).round() as u64);
            file_kbps = rest
                .split("bitrate: ")
                .nth(1)
                .and_then(|b| b.split_whitespace().next()?.parse().ok());
        } else if line.starts_with("Stream #") && line.contains(": Video: ") && probe.width == 0 {
            // Attached cover pictures come as video streams too.
            if line.contains("(attached pic)") {
                continue;
            }
            let fields: Vec<&str> = line.split(", ").collect();
            for field in &fields {
                let head = field.split_whitespace().next().unwrap_or("");
                if let Some((w, h)) = head.split_once('x') {
                    if let (Ok(w), Ok(h)) = (w.parse(), h.parse()) {
                        probe.width = w;
                        probe.height = h;
                    }
                }
                if let Some(kbps) = field.strip_suffix(" kb/s") {
                    probe.video_kbps = kbps.trim().parse().ok();
                }
            }
            in_video = probe.width > 0;
        } else if let Some(rest) = line.strip_prefix("displaymatrix: rotation of ") {
            // ffmpeg rotates such video before filtering: a quarter turn
            // swaps the frame the subtitles are laid out on.
            let quarter = rest
                .split_whitespace()
                .next()
                .and_then(|d| d.parse::<f64>().ok())
                .is_some_and(|d| (d.abs().round() as i64) % 180 == 90);
            if in_video && quarter {
                std::mem::swap(&mut probe.width, &mut probe.height);
                in_video = false;
            }
        } else if line.starts_with("Stream #") && line.contains(": Audio: ") {
            probe.has_audio = true;
        }
    }
    if probe.width == 0 {
        return None;
    }
    probe.video_kbps = probe.video_kbps.or(file_kbps);
    Some(probe)
}

/// `01:02:03.45` → milliseconds.
fn parse_clock(s: &str) -> Option<u64> {
    let mut parts = s.trim().split(':');
    let h: u64 = parts.next()?.parse().ok()?;
    let m: u64 = parts.next()?.parse().ok()?;
    let sec: f64 = parts.next()?.parse().ok()?;
    Some(h * 3_600_000 + m * 60_000 + (sec * 1000.0).round() as u64)
}

/// H.264 encoders, in the order they are tried: the GPU ones first,
/// then Windows' own, then software.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Encoder {
    Nvenc,
    Qsv,
    Amf,
    MediaFoundation,
    X264,
    OpenH264,
}

impl Encoder {
    pub const ORDER: [Encoder; 6] = [
        Encoder::Nvenc,
        Encoder::Qsv,
        Encoder::Amf,
        Encoder::MediaFoundation,
        Encoder::X264,
        Encoder::OpenH264,
    ];

    pub fn codec(self) -> &'static str {
        match self {
            Encoder::Nvenc => "h264_nvenc",
            Encoder::Qsv => "h264_qsv",
            Encoder::Amf => "h264_amf",
            Encoder::MediaFoundation => "h264_mf",
            Encoder::X264 => "libx264",
            Encoder::OpenH264 => "libopenh264",
        }
    }

    /// Quality settings. Encoders that take a target quality get one
    /// close to the source; the others get the source's bitrate.
    fn args(self, kbps: u32) -> Vec<String> {
        let bitrate = format!("{kbps}k");
        let list: &[&str] = match self {
            Encoder::Nvenc => &["-preset", "p4", "-rc", "vbr", "-cq", "21", "-b:v", "0"],
            Encoder::Qsv => &["-global_quality", "21"],
            Encoder::Amf => &["-rc", "cqp", "-qp_i", "20", "-qp_p", "22"],
            Encoder::MediaFoundation => &["-b:v", &bitrate],
            Encoder::X264 => &["-preset", "veryfast", "-crf", "20"],
            Encoder::OpenH264 => &["-b:v", &bitrate],
        };
        let mut args = vec!["-c:v".to_string(), self.codec().to_string()];
        args.extend(list.iter().map(|s| s.to_string()));
        args
    }
}

/// Bitrate for encoders without a quality mode: the source's, or about
/// 0.08 bit per pixel at 30 fps when the file does not say.
fn target_kbps(probe: &Probe) -> u32 {
    let guess = (probe.width as u64 * probe.height as u64 * 30 * 8 / 100 / 1000) as u32;
    probe.video_kbps.unwrap_or(guess).clamp(1_000, 80_000)
}

/// Where the ffmpeg executable is: `configured` (the setting) when it
/// names a file, else `MOONLENS_FFMPEG`, else the `PATH`.
pub fn locate_ffmpeg(configured: &str) -> Option<PathBuf> {
    let configured = configured.trim();
    if !configured.is_empty() && Path::new(configured).is_file() {
        return Some(PathBuf::from(configured));
    }
    if let Some(p) = std::env::var_os("MOONLENS_FFMPEG") {
        return Some(PathBuf::from(p));
    }
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Whether `path` is an ffmpeg that can burn subtitles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FfmpegCheck {
    Ok,
    /// Does not run, or is not ffmpeg.
    NotFfmpeg,
    /// ffmpeg built without libass (no `subtitles` filter).
    NoLibass,
}

pub fn check_ffmpeg(path: &Path) -> FfmpegCheck {
    let Ok(out) = command(path)
        .args(["-hide_banner", "-filters"])
        .stderr(Stdio::null())
        .output()
    else {
        return FfmpegCheck::NotFfmpeg;
    };
    let list = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() || !list.contains("Filters:") {
        FfmpegCheck::NotFfmpeg
    } else if list
        .lines()
        .any(|l| l.split_whitespace().nth(1) == Some("subtitles"))
    {
        FfmpegCheck::Ok
    } else {
        FfmpegCheck::NoLibass
    }
}

fn command(ffmpeg: &Path) -> Command {
    let mut cmd = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.stdin(Stdio::null());
    cmd
}

/// Waits for `child`; kills it once `cancel` is set (`None`). Polls, so a
/// silent or stalled ffmpeg never delays cancelling.
fn wait_or_cancel(
    child: &mut std::process::Child,
    cancel: &AtomicBool,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

pub fn probe(ffmpeg: &Path, input: &Path, cancel: &AtomicBool) -> Result<Probe, BurnError> {
    let mut child = command(ffmpeg)
        .args(["-hide_banner", "-i"])
        .arg(input)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(BurnError::Spawn)?;
    let mut stderr = child.stderr.take().expect("piped");
    let banner = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        buf
    });
    if wait_or_cancel(&mut child, cancel)?.is_none() {
        return Err(BurnError::Cancelled);
    }
    let banner = banner.join().unwrap_or_default();
    parse_probe(&String::from_utf8_lossy(&banner)).ok_or(BurnError::NoVideo)
}

/// The first encoder of [`Encoder::ORDER`] that encodes a test frame of
/// `width`×`height` on this PC (a GPU encoder is listed even when the
/// PC has no such GPU, so listing is not enough). `None` also when
/// cancelled.
pub fn pick_encoder(
    ffmpeg: &Path,
    width: u32,
    height: u32,
    cancel: &AtomicBool,
) -> Option<Encoder> {
    Encoder::ORDER.into_iter().find(|e| {
        let Ok(mut child) = command(ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
            .arg(format!("color=c=black:s={width}x{height}:d=0.2"))
            .args(["-frames:v", "3", "-pix_fmt", "yuv420p"])
            .args(e.args(4_000))
            .args(["-f", "null", "-"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        // Once cancelled, every later test ends at once too.
        matches!(wait_or_cancel(&mut child, cancel), Ok(Some(s)) if s.success())
    })
}

/// Font for the target language: a file shipped with the OS, handed to
/// libass directly (Windows has no fontconfig setup to find it).
struct Font {
    family: &'static str,
    file: Option<PathBuf>,
}

fn font_for(language: &str) -> Font {
    let base = language.split(['-', '_']).next().unwrap_or("");
    let candidates: &[(&str, &str)] = match base {
        "ja" => &[
            ("Yu Gothic", "YuGothM.ttc"),
            ("Meiryo", "meiryo.ttc"),
            ("MS Gothic", "msgothic.ttc"),
        ],
        "zh" => &[("Microsoft YaHei", "msyh.ttc"), ("SimSun", "simsun.ttc")],
        "ko" => &[("Malgun Gothic", "malgun.ttf")],
        _ => &[("Segoe UI", "segoeui.ttf"), ("Arial", "arial.ttf")],
    };
    if cfg!(windows) {
        let dir = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join("Fonts");
        for (family, file) in candidates {
            let p = dir.join(file);
            if p.is_file() {
                return Font {
                    family,
                    file: Some(p),
                };
            }
        }
    }
    let family = match base {
        "ja" => "Noto Sans CJK JP",
        "zh" => "Noto Sans CJK SC",
        "ko" => "Noto Sans CJK KR",
        _ => "sans-serif",
    };
    Font { family, file: None }
}

/// Width of a character in ems, roughly: full width for CJK and kana,
/// a little over half for the rest.
fn char_em(c: char) -> f32 {
    match c as u32 {
        0x1100..=0x115F
        | 0x2E80..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x20000..=0x3FFFD => 1.0,
        _ if c.is_whitespace() => 0.3,
        _ => 0.58,
    }
}

/// Break `text` into lines no wider than `max_em`, as even as possible.
/// libass only breaks at spaces, so text without them (Japanese,
/// Chinese) would run off the frame.
pub fn wrap(text: &str, max_em: f32) -> Vec<String> {
    let total: f32 = text.chars().map(char_em).sum();
    if total <= max_em {
        return vec![text.to_string()];
    }
    let target = total / (total / max_em).ceil();
    let chars: Vec<char> = text.chars().collect();
    let piece = |a: usize, b: usize| chars[a..b].iter().collect::<String>().trim().to_string();
    let mut out = Vec::new();
    let (mut start, mut width, mut last_break) = (0, 0.0, None);
    for (i, &c) in chars.iter().enumerate() {
        let em = char_em(c);
        if width + em > max_em && i > start {
            let end = last_break.filter(|&b| b > start).unwrap_or(i);
            out.push(piece(start, end));
            width = chars[end..i].iter().copied().map(char_em).sum();
            (start, last_break) = (end, None);
        }
        width += em;
        // A break may follow a space or a CJK character, unless closing
        // punctuation comes next; never inside a Latin word.
        let breakable = c == ' '
            || em == 1.0
                && chars
                    .get(i + 1)
                    .is_none_or(|n| !"、。，．）」』】！？ー…".contains(*n));
        if breakable {
            last_break = Some(i + 1);
            if width >= target && i + 1 < chars.len() {
                out.push(piece(start, i + 1));
                (start, width, last_break) = (i + 1, 0.0, None);
            }
        }
    }
    if start < chars.len() {
        out.push(piece(start, chars.len()));
    }
    out.retain(|l| !l.is_empty());
    out
}

/// Text as ASS dialogue: braces and backslashes would start override
/// codes, so they become their full-width forms.
fn ass_escape(s: &str) -> String {
    s.replace('\\', "＼").replace('{', "｛").replace('}', "｝")
}

fn ass_time(ms: i64) -> String {
    let cs = ms.max(0) / 10;
    format!(
        "{}:{:02}:{:02}.{:02}",
        cs / 360_000,
        cs / 6_000 % 60,
        cs / 100 % 60,
        cs % 100
    )
}

/// The ASS script for `lines` on a `width`×`height` frame. Sizes are in
/// pixels of the frame, so 1080p and 4K look the same.
pub fn render_ass(
    lines: &[SubtitleLine],
    content: ExportContent,
    width: u32,
    height: u32,
    font: &str,
) -> String {
    let size = (height as f32 * 0.055).round().max(12.0);
    let small = (size * 0.75).round();
    let outline = (size * 0.07).max(1.0);
    let margin = (height as f32 * 0.05).round();
    let max_em = width as f32 * 0.9 / size;
    let mut s = String::new();
    let _ = write!(
        s,
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {width}\nPlayResY: {height}\n\
         WrapStyle: 2\nScaledBorderAndShadow: yes\n\n\
         [V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, \
         OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, \
         Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Main,{font},{size},&H00FFFFFF,&H00FFFFFF,&H00000000,&H80000000,0,0,0,0,100,100,\
         0,0,1,{outline:.1},0,2,{margin},{margin},{margin},1\n\n\
         [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
    );
    for line in lines {
        let translated = line.translated.trim();
        let original = line.original.trim();
        // Line breaks in the text stay line breaks: one ASS event must
        // stay on one line of the script.
        let body = |text: &str, em: f32| {
            text.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .flat_map(|l| wrap(l, em))
                .map(|l| ass_escape(&l))
                .collect::<Vec<_>>()
                .join("\\N")
        };
        let text = match content {
            ExportContent::Original => body(original, max_em),
            ExportContent::Translated if !translated.is_empty() => body(translated, max_em),
            ExportContent::Translated => body(original, max_em),
            ExportContent::Both if translated.is_empty() || translated == original => {
                body(original, max_em)
            }
            ExportContent::Both => format!(
                "{{\\fs{small}}}{}\\N{{\\r}}{}",
                body(original, max_em * size / small),
                body(translated, max_em)
            ),
        };
        if text.is_empty() {
            continue;
        }
        let _ = writeln!(
            s,
            "Dialogue: 0,{},{},Main,,0,0,0,,{text}",
            ass_time(line.start_ms),
            ass_time(line.end_ms)
        );
    }
    s
}

#[derive(Debug, thiserror::Error)]
pub enum BurnError {
    #[error("ffmpeg not found")]
    NoFfmpeg,
    #[error("cannot run ffmpeg: {0}")]
    Spawn(std::io::Error),
    #[error("no video stream")]
    NoVideo,
    #[error("no H.264 encoder works on this PC")]
    NoEncoder,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("ffmpeg failed: {0}")]
    Failed(String),
    #[error("cancelled")]
    Cancelled,
    #[error("the output is the source file")]
    SameAsSource,
}

pub struct Job<'a> {
    pub ffmpeg: &'a Path,
    pub input: &'a Path,
    pub output: &'a Path,
    pub lines: &'a [SubtitleLine],
    pub content: ExportContent,
    pub language: &'a str,
    /// `None` picks one with [`pick_encoder`].
    pub encoder: Option<Encoder>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub encoder: Encoder,
    pub width: u32,
    pub height: u32,
    pub duration_ms: Option<u64>,
    pub elapsed_ms: u64,
}

/// Output container for `input`: the same for MP4 and MOV (the copied
/// audio fits it; MOV audio such as PCM need not fit MP4), Matroska for
/// everything else (it takes any audio).
pub fn output_extension(input: &Path) -> &'static str {
    let ext = input
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "mp4" | "m4v" => "mp4",
        "mov" => "mov",
        _ => "mkv",
    }
}

/// Burn `job.lines` into `job.output`. `progress` hears the time done so
/// far (ms). Setting `cancel` stops ffmpeg and removes the partial file.
pub fn burn(
    job: &Job,
    mut progress: impl FnMut(u64),
    cancel: &AtomicBool,
) -> Result<Report, BurnError> {
    let started = Instant::now();
    // ffmpeg runs in the work folder: relative paths would point there.
    let input = std::path::absolute(job.input)?;
    let output = std::path::absolute(job.output)?;
    // A bare name is looked up on the PATH; any other relative path is
    // taken from here, before the work folder applies.
    let ffmpeg = match job.ffmpeg.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => std::path::absolute(job.ffmpeg)?,
        _ => job.ffmpeg.to_path_buf(),
    };
    if same_file(&input, &output) {
        return Err(BurnError::SameAsSource);
    }
    let mut probe = probe(&ffmpeg, &input, cancel)?;
    // 4:2:0 encoders (x264 and others) need even sizes: an odd frame gets
    // one black row or column, and every later step uses the padded size.
    let odd = probe.width % 2 == 1 || probe.height % 2 == 1;
    probe.width += probe.width % 2;
    probe.height += probe.height % 2;
    let encoder = match job.encoder {
        Some(e) => e,
        None => match pick_encoder(&ffmpeg, probe.width, probe.height, cancel) {
            _ if cancel.load(Ordering::Relaxed) => return Err(BurnError::Cancelled),
            Some(e) => e,
            None => return Err(BurnError::NoEncoder),
        },
    };
    let font = font_for(job.language);

    // ffmpeg runs inside a work folder and gets plain relative names:
    // filter arguments would need escaping for drive letters and colons.
    let work = std::env::temp_dir().join(format!("moonlens-burn-{}", std::process::id()));
    std::fs::create_dir_all(work.join("fonts"))?;
    let _cleanup = RemoveOnDrop(work.clone());
    // Subtitle times keep the file's own clock (the audio decoder fills
    // silence from its start); ffmpeg filters on a clock starting at 0.
    let shifted: Vec<SubtitleLine> = job
        .lines
        .iter()
        .filter(|l| l.end_ms > probe.start_ms as i64)
        .map(|l| SubtitleLine {
            start_ms: (l.start_ms - probe.start_ms as i64).max(0),
            end_ms: l.end_ms - probe.start_ms as i64,
            ..l.clone()
        })
        .collect();
    std::fs::write(
        work.join("subs.ass"),
        render_ass(
            &shifted,
            job.content,
            probe.width,
            probe.height,
            font.family,
        ),
    )?;
    let mut filter = if odd {
        format!("pad={}:{},subtitles=subs.ass", probe.width, probe.height)
    } else {
        "subtitles=subs.ass".to_string()
    };
    if let Some(file) = &font.file {
        std::fs::copy(
            file,
            work.join("fonts")
                .join(file.file_name().unwrap_or_default()),
        )?;
        filter.push_str(":fontsdir=fonts");
    }

    // ffmpeg writes a file of its own next to the output; it replaces the
    // output only once complete, so a failure never touches what is there.
    // The file is newly created here, so it is never the source or a file
    // of the user's, and only it is removed on failure.
    let partial = Staging::reserve(&output)?;

    let mut cmd = command(&ffmpeg);
    cmd.current_dir(&work)
        .args(["-hide_banner", "-nostats", "-loglevel", "error", "-y"])
        .args(["-progress", "pipe:1", "-stats_period", "0.5"])
        .args(["-hwaccel", "auto", "-i"])
        .arg(&input)
        .args([
            "-map", "0:V:0", "-map", "0:a?", "-vf", &filter, "-pix_fmt", "yuv420p",
        ])
        .args(encoder.args(target_kbps(&probe)))
        .args(["-c:a", "copy"])
        .arg(&partial.0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(BurnError::Spawn)?;
    let mut stderr = child.stderr.take().expect("piped");
    let errors = std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = stderr.read_to_string(&mut buf);
        buf
    });
    // Progress is read on its own thread: ffmpeg can stay silent (stalled
    // input, slow start), and cancelling must not wait for its next line.
    let stdout = child.stdout.take().expect("piped");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if let Some(us) = line
                .strip_prefix("out_time_us=")
                .and_then(|v| v.parse::<u64>().ok())
            {
                if tx.send(us / 1000).is_err() {
                    break;
                }
            }
        }
    });
    let mut cancelled = false;
    while child.try_wait()?.is_none() {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            cancelled = true;
            break;
        }
        if let Ok(ms) = rx.recv_timeout(std::time::Duration::from_millis(100)) {
            progress(ms);
        }
    }
    let status = child.wait()?;
    let errors = errors.join().unwrap_or_default();
    if cancelled || cancel.load(Ordering::Relaxed) {
        return Err(BurnError::Cancelled);
    }
    if !status.success() {
        let tail: String = errors
            .lines()
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        return Err(BurnError::Failed(tail));
    }
    std::fs::rename(&partial.0, &output)?;
    std::mem::forget(partial);
    Ok(Report {
        encoder,
        width: probe.width,
        height: probe.height,
        duration_ms: probe.duration_ms,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

/// Whether `a` and `b` are one file, also through links, junctions or
/// another spelling of the path.
fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// `talk.ja-subtitled.mp4` → `talk.ja-subtitled.partial.mp4` (`n` > 0:
/// `.partial-n`): same folder (the rename stays on one drive), same
/// extension (ffmpeg picks the container by it).
fn partial_path(output: &Path, n: u32) -> PathBuf {
    let stem = output.file_stem().unwrap_or_default().to_string_lossy();
    let tag = if n == 0 {
        "partial".to_string()
    } else {
        format!("partial-{n}")
    };
    let name = match output.extension() {
        Some(ext) => format!("{stem}.{tag}.{}", ext.to_string_lossy()),
        None => format!("{stem}.{tag}"),
    };
    output.with_file_name(name)
}

/// A file this run created for ffmpeg to write; removed when dropped.
struct Staging(PathBuf);

impl Staging {
    /// Creates the first free `partial_path` (never an existing file).
    fn reserve(output: &Path) -> std::io::Result<Self> {
        for n in 0..1000 {
            let path = partial_path(output, n);
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(_) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(std::io::ErrorKind::AlreadyExists.into())
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start_ms: i64, end_ms: i64, original: &str, translated: &str) -> SubtitleLine {
        SubtitleLine {
            seq: 0,
            start_ms,
            end_ms,
            original: original.into(),
            translated: translated.into(),
        }
    }

    #[test]
    fn probe_reads_size_length_and_bitrate() {
        let banner = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'a.mp4':\n  \
            Duration: 01:02:03.45, start: 0.000000, bitrate: 9000 kb/s\n  \
            Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(progressive), 3840x2160 [SAR 1:1 DAR 16:9], 8500 kb/s, 30 fps, 30 tbr (default)\n  \
            Stream #0:1[0x2](und): Audio: aac (LC), 48000 Hz, stereo, fltp, 128 kb/s (default)\n";
        assert_eq!(
            parse_probe(banner),
            Some(Probe {
                duration_ms: Some(3_723_450),
                start_ms: 0,
                width: 3840,
                height: 2160,
                video_kbps: Some(8500),
                has_audio: true,
            })
        );
    }

    #[test]
    fn probe_reads_a_late_start() {
        let banner = "  Duration: 00:01:00.00, start: 10.000000, bitrate: 2000 kb/s\n  \
            Stream #0:0: Video: h264 (High), yuv420p(progressive), 1280x720, 30 fps\n";
        assert_eq!(parse_probe(banner).unwrap().start_ms, 10_000);
    }

    #[test]
    fn probe_swaps_size_for_a_quarter_turned_video() {
        let banner = "  Duration: 00:00:10.00, start: 0.000000, bitrate: 2000 kb/s\n  \
            Stream #0:0[0x1](und): Video: h264 (High), yuv420p(progressive), 1920x1080, 1900 kb/s, 30 fps (default)\n    \
            Side data:\n      \
            displaymatrix: rotation of -90.00 degrees\n  \
            Stream #0:1[0x2](und): Audio: aac (LC), 48000 Hz, stereo, fltp, 128 kb/s (default)\n";
        let p = parse_probe(banner).unwrap();
        assert_eq!((p.width, p.height), (1080, 1920));
        let upside_down = banner.replace("-90.00", "180.00");
        let p = parse_probe(&upside_down).unwrap();
        assert_eq!((p.width, p.height), (1920, 1080));
    }

    #[test]
    fn probe_skips_cover_art_and_falls_back_to_file_bitrate() {
        let banner = "  Duration: 00:00:10.00, start: 0.000000, bitrate: 320 kb/s\n  \
            Stream #0:0: Audio: mp3, 44100 Hz, stereo, fltp, 320 kb/s\n  \
            Stream #0:1: Video: mjpeg (Baseline), yuvj420p(pc), 600x600, 90k tbr (attached pic)\n";
        assert_eq!(parse_probe(banner), None);
        let banner = "  Duration: 00:00:10.00, start: 0.000000, bitrate: 2000 kb/s\n  \
            Stream #0:0: Video: vp9 (Profile 0), yuv420p(tv), 1920x1080, SAR 1:1 DAR 16:9, 30 fps\n";
        let p = parse_probe(banner).unwrap();
        assert_eq!(
            (p.width, p.height, p.video_kbps, p.has_audio),
            (1920, 1080, Some(2000), false)
        );
    }

    #[test]
    fn wrap_keeps_lines_inside_the_frame_and_even() {
        let text = "本日は晴天なり。".repeat(6);
        let lines = wrap(&text, 20.0);
        assert!(lines.len() >= 3);
        assert_eq!(lines.concat(), text);
        let widths: Vec<f32> = lines.iter().map(|l| l.chars().map(char_em).sum()).collect();
        assert!(widths.iter().all(|&w| w <= 20.0), "{widths:?}");
        let (min, max) = widths
            .iter()
            .fold((f32::MAX, 0f32), |(a, b), &w| (a.min(w), b.max(w)));
        assert!(max - min <= 4.0, "{widths:?}");
    }

    #[test]
    fn wrap_breaks_latin_only_at_spaces() {
        let text = "the quick brown fox jumps over the lazy dog and keeps running far away";
        for l in wrap(text, 16.0) {
            assert!(text.split(' ').any(|w| l.starts_with(w)), "{l}");
            assert!(!l.starts_with(' ') && !l.ends_with(' '));
        }
        assert_eq!(wrap("short", 16.0), vec!["short"]);
    }

    #[test]
    fn wrap_keeps_closing_punctuation_on_its_line() {
        for l in wrap(&"あいうえおかきくけこ、".repeat(5), 12.0) {
            assert!(!l.starts_with('、'), "{l}");
        }
    }

    #[test]
    fn ass_has_events_in_frame_pixels() {
        let lines = [
            line(1_000, 2_500, "Hello {world}", "こんにちは\\世界"),
            line(3_600_000, 3_601_230, "Bye", ""),
        ];
        let ass = render_ass(&lines, ExportContent::Translated, 1920, 1080, "Meiryo");
        assert!(ass.contains("PlayResY: 1080"));
        assert!(ass.contains("Style: Main,Meiryo,59,"));
        assert!(ass.contains("Dialogue: 0,0:00:01.00,0:00:02.50,Main,,0,0,0,,こんにちは＼世界\n"));
        // No translation: the original stands in.
        assert!(ass.contains("Dialogue: 0,1:00:00.00,1:00:01.23,Main,,0,0,0,,Bye\n"));
        let both = render_ass(&lines, ExportContent::Both, 1920, 1080, "Meiryo");
        assert!(both.contains(",,{\\fs44}Hello ｛world｝\\N{\\r}こんにちは＼世界\n"));
    }

    #[test]
    fn line_breaks_in_the_text_stay_inside_one_event() {
        let lines = [line(0, 1_000, "a", "First line\nSecond line\r\n")];
        let ass = render_ass(&lines, ExportContent::Translated, 1920, 1080, "Meiryo");
        assert!(
            ass.ends_with(
                "Dialogue: 0,0:00:00.00,0:00:01.00,Main,,0,0,0,,First line\\NSecond line\n"
            ),
            "{ass}"
        );
    }

    #[test]
    fn partial_file_sits_next_to_the_output_with_its_extension() {
        assert_eq!(
            partial_path(Path::new("/v/talk.ja-subtitled.mp4"), 0),
            Path::new("/v/talk.ja-subtitled.partial.mp4")
        );
    }

    /// A file already named like the staging file (here the source itself)
    /// is skipped and left alone; the reserved one goes away when dropped.
    #[test]
    fn staging_never_takes_an_existing_file() {
        let dir = std::env::temp_dir().join(format!("moonlens-staging-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("clip.partial.mp4");
        std::fs::write(&source, b"source").unwrap();
        let staging = Staging::reserve(&dir.join("clip.mp4")).unwrap();
        assert_eq!(staging.0, dir.join("clip.partial-1.mp4"));
        let reserved = staging.0.clone();
        drop(staging);
        assert!(!reserved.exists());
        assert_eq!(std::fs::read(&source).unwrap(), b"source");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The source reached through a link is still the source: it is
    /// refused before ffmpeg runs, and the file stays as it was.
    #[cfg(unix)]
    #[test]
    fn output_aliasing_the_source_is_refused() {
        let dir = std::env::temp_dir().join(format!("moonlens-burn-alias-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("in.mp4");
        std::fs::write(&source, b"video").unwrap();
        let link = dir.join("link.mp4");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&source, &link).unwrap();
        let job = Job {
            ffmpeg: Path::new("/nonexistent/ffmpeg"),
            input: &link,
            output: &source,
            lines: &[],
            content: ExportContent::Translated,
            language: "ja",
            encoder: Some(Encoder::X264),
        };
        // Refused before probing: the missing ffmpeg is never run.
        assert!(matches!(
            burn(&job, |_| {}, &AtomicBool::new(false)),
            Err(BurnError::SameAsSource)
        ));
        assert_eq!(std::fs::read(&source).unwrap(), b"video");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn output_keeps_mp4_and_uses_matroska_otherwise() {
        assert_eq!(output_extension(Path::new("a/B.MP4")), "mp4");
        assert_eq!(output_extension(Path::new("a.webm")), "mkv");
        assert_eq!(output_extension(Path::new("a.MOV")), "mov");
        assert_eq!(output_extension(Path::new("a.avi")), "mkv");
    }

    /// The whole run with the ffmpeg on this machine, when there is one:
    /// a short clip comes out with the subtitles drawn on its lower part.
    /// A stalled ffmpeg (here one that never answers) is stopped as soon
    /// as cancel is pressed, also before encoding starts.
    #[cfg(unix)]
    #[test]
    fn cancel_stops_a_stalled_probe() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("moonlens-stall-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ffmpeg = dir.join("ffmpeg");
        std::fs::write(&ffmpeg, "#!/bin/sh\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&ffmpeg, std::fs::Permissions::from_mode(0o755)).unwrap();
        let input = dir.join("in.mp4");
        std::fs::write(&input, b"").unwrap();
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            flag.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        let result = burn(
            &Job {
                ffmpeg: &ffmpeg,
                input: &input,
                output: &dir.join("out.mp4"),
                lines: &[],
                content: ExportContent::Translated,
                language: "ja",
                encoder: None,
            },
            |_| {},
            &cancel,
        );
        assert!(matches!(result, Err(BurnError::Cancelled)));
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn burns_subtitles_with_real_ffmpeg() {
        let Some(ffmpeg) = locate_ffmpeg("") else {
            eprintln!("no ffmpeg: skipped");
            return;
        };
        let dir = std::env::temp_dir().join(format!("moonlens-burn-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("in.mp4");
        let ok = command(&ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
            ])
            .arg("color=c=black:s=320x180:d=2:r=10")
            .args([
                "-f",
                "lavfi",
                "-i",
                "sine=d=2",
                "-c:v",
                "mpeg4",
                "-c:a",
                "aac",
                "-shortest",
            ])
            .arg(&input)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let output = dir.join("out.mp4");
        let lines = [line(0, 2_000, "Hello", "ＷＷＷＷＷＷ")];
        let mut seen = 0;
        let report = burn(
            &Job {
                ffmpeg: &ffmpeg,
                input: &input,
                output: &output,
                lines: &lines,
                content: ExportContent::Translated,
                language: "ja",
                encoder: None,
            },
            |ms| seen = seen.max(ms),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!((report.width, report.height), (320, 180));
        assert!(seen >= 1_000, "progress {seen}");
        let out = probe(&ffmpeg, &output, &AtomicBool::new(false)).unwrap();
        assert!(out.has_audio && out.duration_ms.unwrap() >= 1_900);
        // The bottom band holds white text; the top stays black.
        let gray = |y: u32| {
            let raw = command(&ffmpeg)
                .args(["-hide_banner", "-loglevel", "error", "-ss", "1", "-i"])
                .arg(&output)
                .args(["-frames:v", "1", "-vf"])
                .arg(format!("crop=320:40:0:{y},format=gray"))
                .args(["-f", "rawvideo", "-"])
                .output()
                .unwrap()
                .stdout;
            raw.iter().copied().max().unwrap_or(0)
        };
        assert!(gray(0) < 40, "top {}", gray(0));
        assert!(gray(130) > 200, "bottom {}", gray(130));
        assert_eq!(check_ffmpeg(&ffmpeg), FfmpegCheck::Ok);
        assert_eq!(check_ffmpeg(&input), FfmpegCheck::NotFfmpeg);

        // A file whose clock starts late gets its subtitles on time.
        let late = dir.join("late.mkv");
        let made = command(&ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
            ])
            .arg("color=c=black:s=320x180:d=2:r=10")
            .args(["-c:v", "mpeg4", "-output_ts_offset", "10"])
            .arg(&late)
            .status()
            .is_ok_and(|s| s.success());
        assert!(made);
        assert_eq!(
            probe(&ffmpeg, &late, &AtomicBool::new(false))
                .unwrap()
                .start_ms,
            10_000
        );
        let late_out = dir.join("late-out.mkv");
        burn(
            &Job {
                ffmpeg: &ffmpeg,
                input: &late,
                output: &late_out,
                lines: &[line(10_000, 12_000, "Hello", "ＷＷＷＷＷＷ")],
                content: ExportContent::Translated,
                language: "ja",
                encoder: Some(report.encoder),
            },
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let raw = command(&ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-ss", "0.5", "-i"])
            .arg(&late_out)
            .args(["-frames:v", "1", "-vf", "crop=320:40:0:130,format=gray"])
            .args(["-f", "rawvideo", "-"])
            .output()
            .unwrap()
            .stdout;
        assert!(
            raw.iter().copied().max().unwrap_or(0) > 200,
            "late cue not drawn"
        );

        // An odd-sized frame is padded to even for 4:2:0 encoders.
        let odd = dir.join("odd.mp4");
        let made = command(&ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
            ])
            .arg("color=c=black:s=320x180:d=1:r=10,format=yuv444p,scale=321:181")
            .args(["-c:v", "ffv1"])
            .arg(dir.join("odd.mkv"))
            .status()
            .is_ok_and(|s| s.success());
        assert!(made);
        let report = burn(
            &Job {
                ffmpeg: &ffmpeg,
                input: &dir.join("odd.mkv"),
                output: &odd,
                lines: &lines,
                content: ExportContent::Translated,
                language: "ja",
                encoder: None,
            },
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!((report.width, report.height), (322, 182));
        let p = probe(&ffmpeg, &odd, &AtomicBool::new(false)).unwrap();
        assert_eq!((p.width, p.height), (322, 182));

        // A relative ffmpeg path is taken from the current folder, not
        // from the work folder ffmpeg runs in.
        #[cfg(unix)]
        {
            let link_dir = Path::new("target").join(format!("ff-rel-{}", std::process::id()));
            std::fs::create_dir_all(&link_dir).unwrap();
            let link = link_dir.join("ffmpeg");
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(std::fs::canonicalize(&ffmpeg).unwrap(), &link).unwrap();
            assert!(link.is_relative());
            let relative = burn(
                &Job {
                    ffmpeg: &link,
                    input: &input,
                    output: &dir.join("relative.mp4"),
                    lines: &lines,
                    content: ExportContent::Translated,
                    language: "ja",
                    encoder: Some(report.encoder),
                },
                |_| {},
                &AtomicBool::new(false),
            );
            std::fs::remove_dir_all(&link_dir).unwrap();
            assert!(relative.is_ok(), "{:?}", relative.err());
        }

        // A quarter-turned video is laid out on its upright frame.
        let turned = dir.join("turned.mp4");
        let tagged = command(&ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-display_rotation",
                "90",
                "-i",
            ])
            .arg(&input)
            .args(["-c", "copy"])
            .arg(&turned)
            .status()
            .is_ok_and(|s| s.success());
        if tagged {
            let p = probe(&ffmpeg, &turned, &AtomicBool::new(false)).unwrap();
            assert_eq!((p.width, p.height), (180, 320));
        }

        // Cancelling stops ffmpeg without waiting for its output and
        // leaves no file behind.
        let cancelled = burn(
            &Job {
                ffmpeg: &ffmpeg,
                input: &input,
                output: &dir.join("cancelled.mp4"),
                lines: &lines,
                content: ExportContent::Translated,
                language: "ja",
                encoder: Some(report.encoder),
            },
            |_| {},
            &AtomicBool::new(true),
        );
        assert!(matches!(cancelled, Err(BurnError::Cancelled)));
        assert!(std::fs::read_dir(&dir).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains("cancelled")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
