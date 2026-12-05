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
#[cfg(windows)]
mod uia;

#[derive(Debug, Clone, Copy)]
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
    let area = GlobalRect {
        x: frame.x + 60,
        y: frame.y + 180,
        w: frame.w.saturating_sub(120).min(1200),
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
