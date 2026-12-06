//! Windows: the Lens window must not appear in its own screen captures.
//!
//! The v0.1.0-rc.1 Lens window hid itself and grabbed the screen 60 ms
//! later; Windows was still fading the window out, so the grab read the
//! lens UI (Japanese text) and nothing was translated. The fix gives the
//! window `content_protected(true)`, which Tauri (tao) maps to
//! `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`.
//!
//! This test puts a solid magenta, topmost window over a screen region
//! and reads that region with MoonLens' own capture function
//! ([`moonlens_lib::capture::capture_global_rect`], the one
//! `lens::capture_lens` uses):
//!
//! 1. Without the affinity the window must be in the capture (otherwise
//!    the test proves nothing, e.g. no desktop session).
//! 2. With `WDA_EXCLUDEFROMCAPTURE` it must not be, while it stays shown.
//!
//! Leaving the affinity on for good kept the window out of the user's
//! screenshots too. `lens_shield::excluded` switches it on for one
//! capture only; the second test checks, capture after capture and
//! from another thread (as the app does), that the window is missing
//! from MoonLens' capture and back in the very next plain one.
#![cfg(windows)]

use std::time::{Duration, Instant};

use moonlens_lib::{capture::capture_global_rect, lens_shield};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{CreateSolidBrush, UpdateWindow},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW,
            RegisterClassW, SetWindowDisplayAffinity, ShowWindow, TranslateMessage, MSG, PM_REMOVE,
            SW_SHOWNOACTIVATE, WDA_EXCLUDEFROMCAPTURE, WNDCLASSW, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
        },
    },
};

const X: i32 = 120;
const Y: i32 = 140;
const W: i32 = 240;
const H: i32 = 160;

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Pump messages for `ms` so the window paints and DWM composes it.
fn pump(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Share of pixels in the region that are (close to) magenta.
fn magenta_share() -> f64 {
    let img = capture_global_rect(X, Y, W as u32, H as u32)
        .expect("screen capture")
        .to_rgba8();
    let n = img.pixels().count().max(1);
    let hits = img
        .pixels()
        .filter(|p| p[0] > 200 && p[1] < 60 && p[2] > 200)
        .count();
    hits as f64 / n as f64
}

#[test]
fn excluded_window_is_not_in_the_capture() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = wide("MoonLensCaptureProbe");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: GetModuleHandleW(std::ptr::null()),
            lpszClassName: class.as_ptr(),
            // COLORREF is 0x00BBGGRR: magenta.
            hbrBackground: CreateSolidBrush(0x00FF00FF),
            ..std::mem::zeroed()
        };
        assert_ne!(RegisterClassW(&wc), 0, "RegisterClassW");
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            wide("probe").as_ptr(),
            WS_POPUP | WS_VISIBLE,
            X,
            Y,
            W,
            H,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            wc.hInstance,
            std::ptr::null(),
        );
        assert!(!hwnd.is_null(), "CreateWindowExW");
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        UpdateWindow(hwnd);
        pump(500);

        let visible = magenta_share();
        println!("magenta share, plain window: {:.1}%", visible * 100.0);
        assert!(
            visible > 0.9,
            "the probe window should be captured before exclusion ({:.1}%); \
             no interactive desktop?",
            visible * 100.0
        );

        assert_ne!(
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE),
            0,
            "SetWindowDisplayAffinity (needs Windows 10 2004+)"
        );
        pump(300);
        let excluded = magenta_share();
        println!("magenta share, excluded window: {:.1}%", excluded * 100.0);
        // For the CI log: what one reading of a window-translation
        // region costs next to copying the whole monitor.
        let per_run = |f: &dyn Fn()| {
            let t = Instant::now();
            (0..5).for_each(|_| f());
            t.elapsed().as_secs_f64() * 1000.0 / 5.0
        };
        let region = per_run(&|| {
            capture_global_rect(X, Y, W as u32, H as u32).expect("screen capture");
        });
        let whole = per_run(&|| {
            moonlens_lib::capture::capture_primary_full().expect("screen capture");
        });
        println!("capture: region {W}x{H} {region:.1} ms, whole monitor {whole:.1} ms");
        DestroyWindow(hwnd);
        assert!(
            excluded < 0.01,
            "excluded window still captured ({:.1}%)",
            excluded * 100.0
        );
    }
}

/// A probe window of its own class and place, so both tests can run
/// side by side.
unsafe fn probe(class: &str, x: i32) -> HWND {
    probe_in(class, x, Y, 0x00FF00FF)
}

/// A probe window of its own class, place and colour (`0x00BBGGRR`).
unsafe fn probe_in(class: &str, x: i32, y: i32, colour: u32) -> HWND {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let class = wide(class);
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: GetModuleHandleW(std::ptr::null()),
        lpszClassName: class.as_ptr(),
        hbrBackground: CreateSolidBrush(colour),
        ..std::mem::zeroed()
    };
    assert_ne!(RegisterClassW(&wc), 0, "RegisterClassW");
    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        class.as_ptr(),
        wide("probe").as_ptr(),
        WS_POPUP | WS_VISIBLE,
        x,
        y,
        W,
        H,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        wc.hInstance,
        std::ptr::null(),
    );
    assert!(!hwnd.is_null(), "CreateWindowExW");
    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    UpdateWindow(hwnd);
    hwnd
}

fn magenta_share_at(x: i32) -> f64 {
    let img = capture_global_rect(x, Y, W as u32, H as u32)
        .expect("screen capture")
        .to_rgba8();
    let n = img.pixels().count().max(1);
    let hits = img
        .pixels()
        .filter(|p| p[0] > 200 && p[1] < 60 && p[2] > 200)
        .count();
    hits as f64 / n as f64
}

#[test]
fn window_is_excluded_for_one_capture_only() {
    const X2: i32 = X + W + 80;
    const ROUNDS: usize = 40;
    let hwnd = unsafe { probe("MoonLensShieldProbe", X2) };
    pump(500);
    assert!(
        magenta_share_at(X2) > 0.9,
        "the probe window should be captured; no interactive desktop?"
    );

    // The app switches the exclusion from a worker thread while the
    // window's own thread keeps running its message loop.
    let handle = hwnd as lens_shield::Handle;
    let worker = std::thread::spawn(move || {
        let mut read = Vec::new();
        let mut seen = Vec::new();
        let mut cost = Duration::ZERO;
        for _ in 0..ROUNDS {
            let started = Instant::now();
            read.push(lens_shield::excluded(&[handle], false, || {
                magenta_share_at(X2)
            }));
            cost += started.elapsed();
            // What a screenshot taken right after the reading shows.
            seen.push(magenta_share_at(X2));
            std::thread::sleep(Duration::from_millis(7));
        }
        (read, seen, cost)
    });
    while !worker.is_finished() {
        pump(20);
    }
    let (read, seen, cost) = worker.join().expect("worker");
    let worst_read = read.iter().cloned().fold(0.0, f64::max);
    let worst_seen = seen.iter().cloned().fold(1.0, f64::min);
    println!(
        "shielded capture: {:.1} ms each; window in MoonLens' capture at most {:.1}%, \
         in the following plain capture at least {:.1}%",
        cost.as_secs_f64() * 1000.0 / ROUNDS as f64,
        worst_read * 100.0,
        worst_seen * 100.0
    );

    // `keep`: the window stays excluded (setting off).
    let kept = lens_shield::excluded(&[handle], true, || magenta_share_at(X2));
    let after_keep = magenta_share_at(X2);
    lens_shield::persist(&[handle], false);
    let restored = magenta_share_at(X2);
    unsafe { DestroyWindow(hwnd) };

    assert!(
        worst_read < 0.01,
        "window read back by MoonLens ({:.1}%)",
        worst_read * 100.0
    );
    assert!(
        worst_seen > 0.9,
        "window missing from a screenshot right after a reading ({:.1}%)",
        worst_seen * 100.0
    );
    assert!(kept < 0.01 && after_keep < 0.01, "kept exclusion lost");
    assert!(
        restored > 0.9,
        "exclusion not lifted ({:.1}%)",
        restored * 100.0
    );
}

/// Share of pixels of `img` close to `rgb`.
fn share(img: &image::RgbaImage, rgb: [u8; 3]) -> f64 {
    let n = img.pixels().count().max(1);
    let hits = img
        .pixels()
        .filter(|p| (0..3).all(|c| (p[c] as i32 - rgb[c] as i32).abs() < 50))
        .count();
    hits as f64 / n as f64
}

/// Reading with `lens_shield::grab` leaves the translation window out of
/// MoonLens' picture while a screen recorder (plain captures from
/// another thread, all the time) never loses it: no flicker in a
/// recording. Another window in the picture keeps its colours.
#[test]
fn translation_windows_stay_in_recordings_while_read() {
    use moonlens_lib::capture::rect::GlobalRect;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    const Y3: i32 = Y + H + 60;
    const ROUNDS: usize = 40;
    // The translation window (magenta, left out) and an application
    // window beside it (red, read).
    let lens = unsafe { probe_in("MoonLensRecordProbe", X, Y3, 0x00FF00FF) };
    let other = unsafe { probe_in("MoonLensRecordOther", X + W, Y3, 0x000000FF) };
    pump(500);
    let lens_at = |x: i32| capture_global_rect(x, Y3, W as u32, H as u32).expect("screen capture");
    assert!(
        share(&lens_at(X).to_rgba8(), [255, 0, 255]) > 0.9,
        "the probe window should be captured; no interactive desktop?"
    );

    let handle = lens as lens_shield::Handle;
    let wanted = GlobalRect {
        x: X,
        y: Y3,
        w: (2 * W) as u32,
        h: H as u32,
    };
    let stop = Arc::new(AtomicBool::new(false));
    let recorder = {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut frames = Vec::new();
            while !stop.load(Ordering::Relaxed) {
                let img = capture_global_rect(X, Y3, W as u32, H as u32)
                    .expect("screen capture")
                    .to_rgba8();
                frames.push(share(&img, [255, 0, 255]));
                std::thread::sleep(Duration::from_millis(5));
            }
            frames
        })
    };
    let reader = std::thread::spawn(move || {
        let mut read = Vec::new();
        let mut cost = Duration::ZERO;
        for _ in 0..ROUNDS {
            let started = Instant::now();
            let (img, at) = lens_shield::grab(&[handle], false, wanted).expect("grab");
            cost += started.elapsed();
            let img = img.to_rgba8();
            assert_eq!((at.w, at.h), (img.width(), img.height()));
            let half =
                |x0: u32| image::imageops::crop_imm(&img, x0, 0, W as u32, H as u32).to_image();
            read.push((
                share(&half(0), [255, 0, 255]),
                share(&half(W as u32), [255, 0, 0]),
            ));
            std::thread::sleep(Duration::from_millis(20));
        }
        (read, cost)
    });
    while !reader.is_finished() {
        pump(20);
    }
    let (read, cost) = reader.join().expect("reader");
    stop.store(true, Ordering::Relaxed);
    let frames = recorder.join().expect("recorder");
    unsafe {
        DestroyWindow(lens);
        DestroyWindow(other);
    }
    let worst_lens = read.iter().map(|r| r.0).fold(0.0, f64::max);
    let worst_other = read.iter().map(|r| r.1).fold(1.0, f64::min);
    let worst_frame = frames.iter().cloned().fold(1.0, f64::min);
    println!(
        "grab: {:.1} ms each; translation window in MoonLens' picture at most {:.1}%, \
         other window at least {:.1}% red; recorder: {} frames, translation window at least {:.1}%",
        cost.as_secs_f64() * 1000.0 / ROUNDS as f64,
        worst_lens * 100.0,
        worst_other * 100.0,
        frames.len(),
        worst_frame * 100.0
    );
    assert!(
        worst_lens < 0.01,
        "translation window read back ({:.1}%)",
        worst_lens * 100.0
    );
    assert!(
        worst_other > 0.9,
        "the window under the reading lost its colours ({:.1}% red)",
        worst_other * 100.0
    );
    assert!(
        worst_frame > 0.9,
        "a recording lost the translation window ({:.1}%)",
        worst_frame * 100.0
    );
}
