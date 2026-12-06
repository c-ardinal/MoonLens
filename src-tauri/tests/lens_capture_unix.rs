//! macOS and Linux (X11): the translation windows must be missing from
//! MoonLens' own capture, and nowhere else.
//!
//! macOS: content protection (`NSWindowSharingNone`) kept the windows
//! out of MoonLens' capture, but also out of the user's screenshots and
//! (up to macOS 14) out of every recording; the picture is now put
//! together from the windows on screen minus the translation windows
//! (`macos_capture`). Linux: the window was hidden for every capture
//! (flicker on screen); the picture is now put together from the
//! windows' own pictures (`x11_capture`, Composite).
//!
//! A magenta window (standing in for a translation window) lies over a
//! red one. Read with `lens_shield::grab`, the region must show the red
//! window under it; read with the plain capture (what any other program
//! gets), the magenta window must be there, capture after capture.
//!
//! Needs a desktop session (X11 on Linux), screen recording permission
//! (macOS) and Python with Tk (`MOONLENS_E2E_PYTHON`, default
//! `python3`); run with `--ignored`.
#![cfg(any(target_os = "macos", target_os = "linux"))]

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use moonlens_lib::{
    capture::{capture_global_rect, rect::GlobalRect},
    lens_shield,
};

const X: i32 = 160;
const Y: i32 = 180;
const W: u32 = 320;
const H: u32 = 200;

/// A solid-colour window of another process (with the X window id it
/// reported), closed when dropped.
struct Shown(Child, u32);

impl Drop for Shown {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn show(colour: &str, x: i32, y: i32, w: u32, h: u32) -> Shown {
    let python = std::env::var("MOONLENS_E2E_PYTHON").unwrap_or_else(|_| "python3".into());
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../scripts/e2e/show-colour.py");
    let mut child = Command::new(python)
        .arg(script)
        .arg(colour)
        .args([x.to_string(), y.to_string(), w.to_string(), h.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the colour window");
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .expect("colour window output");
    let mut words = line.split_whitespace();
    assert_eq!(words.next(), Some("ready"), "colour window did not come up");
    let id = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
    Shown(child, id)
}

/// The id of the shown window: its window number on macOS (looked up by
/// process), the X window id it reported on Linux.
fn window_of(shown: &Shown) -> u32 {
    if cfg!(target_os = "linux") {
        return shown.1;
    }
    let pid = shown.0.id();
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let found = xcap::Window::all()
            .unwrap_or_default()
            .into_iter()
            .find(|w| w.pid().ok() == Some(pid) && w.width().unwrap_or(0) >= W / 2);
        if let Some(w) = found {
            return w.id().expect("window number");
        }
        assert!(Instant::now() < end, "no window of process {pid}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Share of pixels matching `colour`.
fn share(img: &image::RgbaImage, colour: fn(&image::Rgba<u8>) -> bool) -> f64 {
    let n = img.pixels().count().max(1);
    img.pixels().filter(|p| colour(p)).count() as f64 / n as f64
}

fn magenta(p: &image::Rgba<u8>) -> bool {
    p[0] > 200 && p[1] < 60 && p[2] > 200
}

fn red(p: &image::Rgba<u8>) -> bool {
    p[0] > 200 && p[1] < 60 && p[2] < 60
}

#[test]
#[ignore = "needs a desktop session, screen recording permission and Tk"]
fn translation_windows_stay_in_recordings_while_read() {
    // Red under and around the region, magenta over the region.
    let _red = show("#ff0000", X - 60, Y - 60, W + 120, H + 120);
    let magenta_window = show("#ff00ff", X, Y, W, H);
    let id = window_of(&magenta_window) as lens_shield::Handle;
    std::thread::sleep(Duration::from_millis(500));

    let region = GlobalRect {
        x: X,
        y: Y,
        w: W,
        h: H,
    };
    let plain = capture_global_rect(X, Y, W, H).unwrap().to_rgba8();
    eprintln!("plain capture: magenta {:.3}", share(&plain, magenta));
    assert!(
        share(&plain, magenta) > 0.9,
        "the window must be on screen (else the test proves nothing)"
    );

    let mut lowest_plain = 1.0_f64;
    let mut slowest = Duration::ZERO;
    for round in 0..20 {
        let started = Instant::now();
        let (own, at) = lens_shield::grab(&[id], false, region).expect("own capture");
        slowest = slowest.max(started.elapsed());
        let own = own.to_rgba8();
        assert_eq!(at, region);
        let (m, r) = (share(&own, magenta), share(&own, red));
        assert!(
            m < 0.01,
            "round {round}: window in MoonLens' capture ({m:.3})"
        );
        assert!(
            r > 0.9,
            "round {round}: what lies under the window is missing ({r:.3})"
        );
        let plain = capture_global_rect(X, Y, W, H).unwrap().to_rgba8();
        lowest_plain = lowest_plain.min(share(&plain, magenta));
    }
    eprintln!("own capture: slowest {slowest:?}; plain capture: lowest magenta {lowest_plain:.3}");
    assert!(
        lowest_plain > 0.9,
        "the window left a plain capture ({lowest_plain:.3})"
    );

    // Kept out of every capture (setting off): the plain path is used.
    let (kept, _) = lens_shield::grab(&[id], true, region).expect("plain capture");
    assert!(share(&kept.to_rgba8(), magenta) > 0.9);
}

#[test]
#[ignore = "needs a desktop session, screen recording permission and Tk"]
fn a_translation_window_over_the_bare_desktop_is_left_out() {
    // Nothing of another program under the window: only the desktop.
    let (x, y) = (X + W as i32 + 200, Y);
    let magenta_window = show("#ff00ff", x, y, W, H);
    let id = window_of(&magenta_window) as lens_shield::Handle;
    std::thread::sleep(Duration::from_millis(500));
    let region = GlobalRect { x, y, w: W, h: H };
    let plain = capture_global_rect(x, y, W, H).unwrap().to_rgba8();
    assert!(share(&plain, magenta) > 0.9, "the window must be on screen");
    for round in 0..5 {
        let (own, _) = lens_shield::grab(&[id], false, region).expect("own capture");
        let own = own.to_rgba8();
        if round == 0 {
            eprintln!(
                "desktop under the window: {:?}",
                own.get_pixel(W / 2, H / 2).0
            );
        }
        let m = share(&own, magenta);
        assert!(
            m < 0.01,
            "round {round}: window in MoonLens' capture ({m:.3})"
        );
    }
}
