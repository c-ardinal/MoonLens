//! Flicker seen by a screen recorder while MoonLens-like captures leave
//! a window out: WDA toggle (current) vs Magnification API exclusion.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateSolidBrush, DeleteDC, DeleteObject,
    GetDC, GetPixel, ReleaseDC, SelectObject, HBRUSH, HDC, HRGN, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Magnification::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const X: i32 = 200;
const Y: i32 = 200;
const W: i32 = 400;
const H: i32 = 300;

extern "system" {
    fn SetWindowDisplayAffinity(hwnd: HWND, affinity: u32) -> i32;
}
const WDA_NONE: u32 = 0;
const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

fn is_red(c: COLORREF) -> bool {
    let v = c.0;
    let (r, g, b) = (v & 0xff, (v >> 8) & 0xff, (v >> 16) & 0xff);
    r > 200 && g < 60 && b < 60
}

/// Center pixel of (x, y, w, h) on the screen, via BitBlt (what GDI
/// recorders and MoonLens's capture see).
unsafe fn sample(screen: HDC, mem: HDC, x: i32, y: i32) -> COLORREF {
    unsafe {
        let _ = BitBlt(mem, 0, 0, 1, 1, Some(screen), x, y, SRCCOPY);
        GetPixel(mem, 0, 0)
    }
}

fn pump() {
    let mut msg = MSG::default();
    // SAFETY: standard message pump of this thread.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

thread_local! {
    static MAG_PIXEL: Cell<Option<[u8; 4]>> = const { Cell::new(None) };
    static MAG_SIZE: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
}

unsafe extern "system" fn on_mag(
    _hwnd: HWND,
    src: *mut core::ffi::c_void,
    header: MAGIMAGEHEADER,
    _dest: *mut core::ffi::c_void,
    _dh: MAGIMAGEHEADER,
    _u: RECT,
    _c: RECT,
    _d: HRGN,
) -> windows::core::BOOL {
    MAG_SIZE.set((header.width, header.height));
    if !src.is_null() && header.width > 0 && header.height > 0 {
        let off = header.offset as usize
            + (header.height as usize / 2) * header.stride as usize
            + (header.width as usize / 2) * 4;
        if off + 4 <= header.cbSize {
            // SAFETY: inside the buffer the header describes.
            let p = unsafe { std::slice::from_raw_parts((src as *const u8).add(off), 4) };
            MAG_PIXEL.set(Some([p[0], p[1], p[2], p[3]]));
        }
    }
    true.into()
}

pub fn run(mode: &str, secs: u64) {
    // SAFETY: plain window creation and GDI on this thread.
    unsafe {
        let inst = GetModuleHandleW(None).unwrap();
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc_),
            hInstance: inst.into(),
            lpszClassName: w!("FreezeProbeRed"),
            hbrBackground: HBRUSH(CreateSolidBrush(COLORREF(0x0000ff)).0),
            ..Default::default()
        };
        RegisterClassW(&class);
        let red = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("FreezeProbeRed"),
            w!("red"),
            WS_POPUP | WS_VISIBLE,
            X,
            Y,
            W,
            H,
            None,
            None,
            Some(inst.into()),
            None,
        )
        .unwrap();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            pump();
            std::thread::sleep(Duration::from_millis(16));
        }

        // Magnifier (mode "mag").
        let mut mag = HWND::default();
        let mut mag_init = false;
        if mode == "mag" {
            mag_init = MagInitialize().as_bool();
            let host_class = WNDCLASSW {
                lpfnWndProc: Some(proc_),
                hInstance: inst.into(),
                lpszClassName: w!("FreezeProbeMagHost"),
                ..Default::default()
            };
            RegisterClassW(&host_class);
            let host = CreateWindowExW(
                WS_EX_LAYERED,
                w!("FreezeProbeMagHost"),
                w!("host"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(inst.into()),
                None,
            )
            .unwrap();
            mag = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                WC_MAGNIFIER,
                w!("mag"),
                WS_CHILD | WS_VISIBLE,
                0,
                0,
                0,
                0,
                Some(host),
                None,
                Some(inst.into()),
                None,
            )
            .unwrap_or_default();
            let _ = ShowWindow(host, SW_HIDE);
            let cb = MagSetImageScalingCallback(mag, Some(on_mag)).as_bool();
            let mut list = [red];
            let filt = MagSetWindowFilterList(mag, MW_FILTERMODE_EXCLUDE, 1, list.as_mut_ptr()).as_bool();
            eprintln!(
                "mag init={mag_init} ctrl={} callback={cb} filter={filt} monitors={}",
                !mag.is_invalid(),
                GetSystemMetrics(SM_CMONITORS)
            );
        }

        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, 1, 1);
        SelectObject(mem, bmp.into());
        let before = sample(screen, mem, X + W / 2, Y + H / 2);
        eprintln!("red visible before: {} ({:06x})", is_red(before), before.0);

        // Recorder thread.
        let stop = Arc::new(AtomicBool::new(false));
        let rec = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let screen = GetDC(None);
                let mem = CreateCompatibleDC(Some(screen));
                let bmp = CreateCompatibleBitmap(screen, 1, 1);
                SelectObject(mem, bmp.into());
                let (mut frames, mut missing) = (0u32, 0u32);
                while !stop.load(Ordering::Relaxed) {
                    frames += 1;
                    if !is_red(sample(screen, mem, X + W / 2, Y + H / 2)) {
                        missing += 1;
                    }
                    std::thread::sleep(Duration::from_millis(16));
                }
                (frames, missing)
            })
        };

        let mut times = Vec::new();
        let (mut captures, mut excluded_ok, mut failed) = (0u32, 0u32, 0u32);
        let mut last_mag = None;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(secs) {
            pump();
            let t = Instant::now();
            captures += 1;
            match mode {
                "wda" => {
                    SetWindowDisplayAffinity(red, WDA_EXCLUDEFROMCAPTURE);
                    let _ = DwmFlush();
                    let c = sample(screen, mem, X + W / 2, Y + H / 2);
                    SetWindowDisplayAffinity(red, WDA_NONE);
                    if !is_red(c) {
                        excluded_ok += 1;
                    }
                }
                "mag" => {
                    MAG_PIXEL.set(None);
                    let _ = SetWindowPos(mag, None, X, Y, W, H, SWP_NOZORDER);
                    let ok = MagSetWindowSource(
                        mag,
                        RECT {
                            left: X,
                            top: Y,
                            right: X + W,
                            bottom: Y + H,
                        },
                    )
                    .as_bool();
                    match MAG_PIXEL.get() {
                        Some(p) if ok => {
                            last_mag = Some(p);
                            // BGRA: red is p[2].
                            let red_px = p[2] > 200 && p[1] < 60 && p[0] < 60;
                            if !red_px {
                                excluded_ok += 1;
                            }
                        }
                        _ => failed += 1,
                    }
                }
                _ => {}
            }
            times.push(t.elapsed().as_secs_f64() * 1000.0);
            std::thread::sleep(Duration::from_millis(250));
        }
        stop.store(true, Ordering::Relaxed);
        let (frames, missing) = rec.join().unwrap();
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if mag_init {
            let _ = MagUninitialize();
        }
        let _ = DestroyWindow(red);
        println!(
            "{{\"flicker_mode\":\"{mode}\",\"secs\":{secs},\"captures\":{captures},\"excluded_ok\":{excluded_ok},\"capture_failed\":{failed},\"last_mag_pixel_bgra\":\"{:?}\",\"mag_size\":\"{:?}\",\"recorder_frames\":{frames},\"recorder_missing\":{missing},{}}}",
            last_mag,
            MAG_SIZE.get(),
            crate::stats("capture_ms", &mut times)
        );
    }
}
