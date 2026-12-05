//! Measurement tool (Windows only).
//!
//! `freeze-probe uia <title> <mode> <secs> [lean]`
//!   Reads the area of the window whose title contains `<title>` with a
//!   copy of MoonLens's UI Automation reader while measuring how fast
//!   that window's UI thread answers `WM_NULL`.
//!   mode: `none` | `continuous` (as `screen_text::Ahead`: a new read on
//!   the first 250 ms tick after the last one ended) | `every:<ms>`.
//! `freeze-probe flicker <wda|mag> <secs>`
//!   A red test window, a "recorder" sampling the screen at ~60 fps, and
//!   a MoonLens-like capture every 250 ms that leaves the window out:
//!   by toggling WDA_EXCLUDEFROMCAPTURE (current) or with the
//!   Magnification API exclude list.

#[cfg(windows)]
mod flicker;
/// MoonLens's own module, as built into the app.
#[path = "../../../src-tauri/src/screen_text/mod.rs"]
#[allow(dead_code)]
mod screen_text;
mod capture {
    pub mod rect {
        pub use crate::GlobalRect;
    }
}
mod providers {
    #[derive(Debug, Clone)]
    pub struct OcrLine {
        pub text: String,
        pub bbox: [f32; 4],
        pub confidence: f32,
    }
}
#[cfg(windows)]
mod uia;
/// The app's own UI Automation reading, built a second time for raw
/// output (the copy inside `screen_text` is private).
#[cfg(windows)]
#[allow(dead_code)]
mod real {
    pub use crate::screen_text::{LineKind, ScreenLine, ScreenText, SlowApps};
    #[path = "../../../../src-tauri/src/screen_text/uia.rs"]
    pub mod uia;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobalRect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScreenLine {
    pub text: String,
    pub rect: [i32; 4],
    pub kind: LineKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Line,
    Label,
}

pub trait ScreenText: Send + Sync {
    fn read(&self, area: GlobalRect, see_through: &[isize]) -> Option<Vec<ScreenLine>>;
}

pub fn stats(name: &str, v: &mut [f64]) -> String {
    if v.is_empty() {
        return format!("\"{name}\":{{\"n\":0}}");
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |p: f64| v[((v.len() as f64 - 1.0) * p).round() as usize];
    let over = |t: f64| v.iter().filter(|&&x| x > t).count();
    format!(
        "\"{name}\":{{\"n\":{},\"p50\":{:.1},\"p95\":{:.1},\"p99\":{:.1},\"max\":{:.1},\"over100\":{},\"over500\":{},\"over1000\":{},\"over5000\":{}}}",
        v.len(),
        q(0.5),
        q(0.95),
        q(0.99),
        v[v.len() - 1],
        over(100.0),
        over(500.0),
        over(1000.0),
        over(5000.0)
    )
}

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    // SAFETY: process-wide DPI mode, set before any window exists.
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    match args.get(1).map(String::as_str) {
        Some("uia") => uia_probe(
            &args[2],
            &args[3],
            args[4].parse().unwrap(),
            args.get(5).is_some_and(|a| a == "lean"),
        ),
        Some("flicker") => flicker::run(&args[2], args[3].parse().unwrap()),
        Some("layout") => flicker::layout(&args[2]),
        Some("app") => app_probe(&args[2], args[3].parse().unwrap()),
        _ => eprintln!("usage: see source"),
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

#[cfg(windows)]
fn find_window(title: &str) -> Option<(windows::Win32::Foundation::HWND, GlobalRect)> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, IsWindowVisible};
    struct Walk {
        title: String,
        found: Option<(HWND, GlobalRect)>,
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        let walk = unsafe { &mut *(data.0 as *mut Walk) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return true.into();
            }
            let mut buf = [0u16; 512];
            let n = GetWindowTextW(hwnd, &mut buf);
            let t = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
            if !t.contains(&walk.title) {
                return true.into();
            }
            let mut r = RECT::default();
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut r).cast(),
                std::mem::size_of::<RECT>() as u32,
            )
            .is_ok()
            {
                eprintln!("window: {t:?} {r:?}");
                walk.found = Some((
                    hwnd,
                    GlobalRect {
                        x: r.left,
                        y: r.top,
                        w: (r.right - r.left) as u32,
                        h: (r.bottom - r.top) as u32,
                    },
                ));
                return false.into();
            }
        }
        true.into()
    }
    let mut walk = Walk {
        title: title.to_string(),
        found: None,
    };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut walk as isize));
    }
    walk.found
}

#[cfg(windows)]
fn uia_probe(title: &str, mode: &str, secs: u64, lean: bool) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_NORMAL, WM_NULL};

    uia::LEAN.store(lean, Ordering::Relaxed);
    let walk = std::env::var("WALK").ok().and_then(|w| w.parse().ok()).unwrap_or(0u8);
    uia::WALK.store(walk, Ordering::Relaxed);
    let Some((hwnd, frame)) = find_window(title) else {
        println!("{{\"error\":\"window not found\"}}");
        std::process::exit(2);
    };
    // The page body, away from the browser's own bars.
    // The whole width of the client area: a line cut by the area's
    // edge is left to OCR by design, so a narrower area reads none.
    let area = GlobalRect {
        x: frame.x + 2,
        y: frame.y + 180,
        w: frame.w.saturating_sub(4).min(1400),
        h: frame.h.saturating_sub(240).min(800),
    };
    let stop = Arc::new(AtomicBool::new(false));
    let t0 = Instant::now();
    let hwnd_raw = hwnd.0 as isize;

    let ping = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let mut lat = Vec::new();
            while !stop.load(Ordering::Relaxed) {
                let t = Instant::now();
                let mut res = 0usize;
                // SAFETY: plain message with no pointers; the window may be gone.
                unsafe {
                    SendMessageTimeoutW(
                        windows::Win32::Foundation::HWND(hwnd_raw as _),
                        WM_NULL,
                        WPARAM(0),
                        LPARAM(0),
                        SMTO_NORMAL,
                        20_000,
                        Some(&mut res),
                    );
                }
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                if ms > 500.0 {
                    eprintln!("stall at {:.1}s: {:.0} ms", t.duration_since(t0).as_secs_f64(), ms);
                }
                lat.push(ms);
                std::thread::sleep(Duration::from_millis(20));
            }
            lat
        })
    };

    let reader = {
        let stop = stop.clone();
        let mode = mode.to_string();
        std::thread::spawn(move || {
            let source = uia::Automation;
            let mut reads = Vec::new();
            let mut lines = Vec::new();
            let mut none = 0u32;
            let tick = match mode.as_str() {
                "none" => None,
                "continuous" => Some(250u64),
                m => Some(m.trim_start_matches("every:").parse::<u64>().unwrap()),
            };
            let Some(tick) = tick else {
                return (reads, lines, none);
            };
            let start = Instant::now();
            while !stop.load(Ordering::Relaxed) {
                let t = Instant::now();
                match source.read(area, &[]) {
                    Some(l) => {
                        if !l.is_empty() && !lines.iter().any(|&n: &f64| n > 0.0) {
                            eprintln!("first read with text: {} lines", l.len());
                            for x in l.iter().take(6) {
                                eprintln!("  {:?} {:?} {:?}", x.kind, x.rect, x.text.chars().take(90).collect::<String>());
                            }
                        }
                        lines.push(l.len() as f64)
                    }
                    None => none += 1,
                }
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                if reads.len() < 12 {
                    eprintln!("read at {:.1}s: {:.0} ms", t.duration_since(t0).as_secs_f64(), ms);
                }
                reads.push(ms);
                // Next tick after the read ended.
                let since = start.elapsed().as_millis() as u64;
                let next = (since / tick + 1) * tick;
                let until = start + Duration::from_millis(next);
                while Instant::now() < until && !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            (reads, lines, none)
        })
    };

    std::thread::sleep(Duration::from_secs(secs));
    stop.store(true, Ordering::Relaxed);
    let (mut reads, mut lines, none) = reader.join().unwrap();
    let mut lat = ping.join().unwrap();
    println!(
        "{{\"mode\":\"{mode}\",\"lean\":{lean},\"secs\":{secs},\"area\":[{},{},{},{}],{},{},{},\"busy_skips\":{},\"none\":{none},\"walk\":{walk},{}}}",
        area.x,
        area.y,
        area.w,
        area.h,
        stats("wm_null_ms", &mut lat),
        stats("read_ms", &mut reads),
        stats("lines", &mut lines),
        uia::BUSY_SKIPS.load(Ordering::Relaxed),
        {
            let calls = uia::CALLS.lock().unwrap();
            let mut labels: Vec<&str> = calls.iter().map(|c| c.0).collect();
            labels.sort();
            labels.dedup();
            let mut parts = Vec::new();
            for l in labels {
                let mut v: Vec<f64> = calls.iter().filter(|c| c.0 == l).map(|c| c.1).collect();
                let sum: f64 = v.iter().sum();
                parts.push(format!("{},\"{l}_sum_ms\":{sum:.0}", stats(l, &mut v)));
            }
            format!("\"calls\":{{{}}}", parts.join(","))
        }
    );
}

/// The app's own reading (`screen_text::Handle::system()`, change
/// detection included) on a capture every 250 ms, as a translation
/// window does, while timing the window's answers to `WM_NULL`.
#[cfg(windows)]
fn app_probe(title: &str, secs: u64) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_NORMAL, WM_NULL};

    let Some((hwnd, frame)) = find_window(title) else {
        println!("{{\"error\":\"window not found\"}}");
        std::process::exit(2);
    };
    // The whole width of the client area: a line cut by the area's
    // edge is left to OCR by design, so a narrower area reads none.
    let area = GlobalRect {
        x: frame.x + 2,
        y: frame.y + 180,
        w: frame.w.saturating_sub(4).min(1400),
        h: frame.h.saturating_sub(240).min(800),
    };
    let stop = Arc::new(AtomicBool::new(false));
    let t0 = Instant::now();
    let hwnd_raw = hwnd.0 as isize;
    let ping = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let mut lat = Vec::new();
            while !stop.load(Ordering::Relaxed) {
                let t = Instant::now();
                let mut res = 0usize;
                unsafe {
                    SendMessageTimeoutW(
                        windows::Win32::Foundation::HWND(hwnd_raw as _),
                        WM_NULL,
                        WPARAM(0),
                        LPARAM(0),
                        SMTO_NORMAL,
                        20_000,
                        Some(&mut res),
                    );
                }
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                if ms > 500.0 {
                    eprintln!("stall at {:.1}s: {:.0} ms", t.duration_since(t0).as_secs_f64(), ms);
                }
                lat.push(ms);
                std::thread::sleep(Duration::from_millis(20));
            }
            lat
        })
    };
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init();
    let handle = screen_text::Handle::system();
    let (w, h) = (area.w as i32, area.h as i32);
    let mut known = Vec::new();
    let mut shown = false;
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        SelectObject(mem, bmp.into());
        while t0.elapsed() < Duration::from_secs(secs) {
            let _ = BitBlt(mem, 0, 0, w, h, Some(screen), area.x, area.y, SRCCOPY);
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut buf = vec![0u8; (w * h * 4) as usize];
            GetDIBits(mem, bmp, 0, h as u32, Some(buf.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
            for px in buf.chunks_exact_mut(4) {
                px.swap(0, 2);
                px[3] = 255;
            }
            let img = image::RgbaImage::from_raw(w as u32, h as u32, buf).unwrap();
            let got = handle.0.take(area, &[], &img);
            if !got.is_empty() && !shown {
                shown = true;
                eprintln!("first known lines: {} at {:.1}s", got.len(), t0.elapsed().as_secs_f64());
                for l in got.iter().take(8) {
                    eprintln!("  {:?} {:?}", l.bbox, l.text.chars().take(90).collect::<String>());
                }
            }
            known.push(got.len() as f64);
            std::thread::sleep(Duration::from_millis(250));
        }
        // Diagnosis: the same capture read by the copy (structure rule)
        // and filtered line by line by the app's `known_lines`.
        let _ = BitBlt(mem, 0, 0, w, h, Some(screen), area.x, area.y, SRCCOPY);
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = w;
        info.bmiHeader.biHeight = -h;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut buf = vec![0u8; (w * h * 4) as usize];
        GetDIBits(mem, bmp, 0, h as u32, Some(buf.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        for px in buf.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        let img = image::RgbaImage::from_raw(w as u32, h as u32, buf).unwrap();
        if let Ok(dir) = std::env::var("DIAG_DIR") {
            let _ = img.save(format!("{dir}\\{title}.png"));
        }
        let mut idle = windows::Win32::UI::Input::KeyboardAndMouse::LASTINPUTINFO {
            cbSize: 8,
            dwTime: 0,
        };
        let got_idle = windows::Win32::UI::Input::KeyboardAndMouse::GetLastInputInfo(&mut idle).as_bool();
        eprintln!(
            "diag area={area:?} idle_ok={got_idle} idle_ms={}",
            windows::Win32::System::SystemInformation::GetTickCount().wrapping_sub(idle.dwTime)
        );
        let real_now = handle.0.read_now(area, &[], &img);
        eprintln!("diag app read_now: {} known lines", real_now.len());
        for round in 0..3 {
            let t = Instant::now();
            let raw = <real::uia::Automation as real::ScreenText>::read(&real::uia::Automation, area, &[]);
            eprintln!(
                "diag real raw #{round}: {:?} lines in {:.0} ms",
                raw.as_ref().map(Vec::len),
                t.elapsed().as_secs_f64() * 1000.0
            );
            if round == 0 {
                for l in raw.unwrap_or_default().iter().take(40) {
                    eprintln!("diag  real {:?} {:?} {:?}", l.kind, l.rect, l.text.chars().take(60).collect::<String>());
                }
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        uia::WALK.store(4, std::sync::atomic::Ordering::Relaxed);
        let raw = <uia::Automation as ScreenText>::read(&uia::Automation, area, &[]);
        eprintln!("diag copy raw: {:?} lines", raw.as_ref().map(Vec::len));
        for l in raw.unwrap_or_default().iter().take(40) {
            let one = screen_text::ScreenLine {
                text: l.text.clone(),
                rect: l.rect,
                kind: match l.kind {
                    LineKind::Line => screen_text::LineKind::Line,
                    LineKind::Label => screen_text::LineKind::Label,
                },
            };
            let kept = screen_text::known_lines(&img, (area.x, area.y), &[one]).len();
            eprintln!(
                "diag  kept={kept} {:?} {:?} {:?}",
                l.kind,
                l.rect,
                l.text.chars().take(60).collect::<String>()
            );
        }
        eprintln!("diag done");
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
    }
    stop.store(true, Ordering::Relaxed);
    let mut lat = ping.join().unwrap();
    eprintln!("ping joined");
    println!(
        "{{\"mode\":\"app\",\"secs\":{secs},{},{}}}",
        stats("wm_null_ms", &mut lat),
        stats("known_lines", &mut known)
    );
    // Leave without waiting for the reading thread or COM teardown (an
    // exit with a UI Automation client on the main thread hung).
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    unsafe {
        let _ = windows::Win32::System::Threading::TerminateProcess(
            windows::Win32::System::Threading::GetCurrentProcess(),
            0,
        );
    }
}
