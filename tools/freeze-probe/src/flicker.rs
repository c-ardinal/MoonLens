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
    let mons = monitors();
    eprintln!("monitors: {mons:?}");
    let idx: usize = std::env::var("MON").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let m = mons.get(idx).copied().unwrap_or(RECT { left: 0, top: 0, right: 1024, bottom: 768 });
    let (x, y) = (m.left + 100, m.top + 100);
    let (w, h): (i32, i32) = std::env::var("SIZE")
        .ok()
        .and_then(|v| v.split_once('x').map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap())))
        .unwrap_or((400, 300));
    let zero = std::env::var("MAG_ZERO").is_ok_and(|v| v == "1");
    eprintln!("monitor {idx}: {m:?}, red at ({x},{y}), mag at zero: {zero}");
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
            x,
            y,
            w,
            h,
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
        let before = sample(screen, mem, x + w / 2, y + h / 2);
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
                    if !is_red(sample(screen, mem, x + w / 2, y + h / 2)) {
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
                    let c = sample(screen, mem, x + w / 2, y + h / 2);
                    SetWindowDisplayAffinity(red, WDA_NONE);
                    if !is_red(c) {
                        excluded_ok += 1;
                    }
                }
                "mag" => {
                    // Tiles of at most TILE (default: the whole capture).
                    let (tw, th) = std::env::var("TILE")
                        .ok()
                        .and_then(|v| v.split_once('x').map(|(a, b)| (a.parse().unwrap_or(w), b.parse().unwrap_or(h))))
                        .unwrap_or((w, h));
                    let (mut all_ok, mut any_fail) = (true, false);
                    let mut ty = 0;
                    while ty < h {
                        let mut tx = 0;
                        while tx < w {
                            // Every tile the same size: the last one in a
                            // row or column overlaps the one before.
                            let (cw, ch) = (tw.min(w), th.min(h));
                            let (sx, sy) = (tx.min(w - cw), ty.min(h - ch));
                            MAG_PIXEL.set(None);
                            let (mx, my) = if zero { (0, 0) } else { (x + sx, y + sy) };
                            let _ = SetWindowPos(mag, None, mx, my, cw, ch, SWP_NOZORDER);
                            let ok = MagSetWindowSource(
                                mag,
                                RECT {
                                    left: x + sx,
                                    top: y + sy,
                                    right: x + sx + cw,
                                    bottom: y + sy + ch,
                                },
                            )
                            .as_bool();
                            match MAG_PIXEL.get() {
                                Some(p) if ok => {
                                    last_mag = Some(p);
                                    // BGRA: red is p[2].
                                    if p[2] > 200 && p[1] < 60 && p[0] < 60 {
                                        all_ok = false;
                                    }
                                }
                                _ => any_fail = true,
                            }
                            tx += tw;
                        }
                        ty += th;
                    }
                    if any_fail {
                        failed += 1;
                    } else if all_ok {
                        excluded_ok += 1;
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
            "{{\"flicker_mode\":\"{mode}\",\"monitor\":{idx},\"monitor_rect\":\"{m:?}\",\"mag_zero\":{zero},\"size\":\"{w}x{h}\",\"secs\":{secs},\"captures\":{captures},\"excluded_ok\":{excluded_ok},\"capture_failed\":{failed},\"last_mag_pixel_bgra\":\"{:?}\",\"mag_size\":\"{:?}\",\"recorder_frames\":{frames},\"recorder_missing\":{missing},{}}}",
            last_mag,
            MAG_SIZE.get(),
            crate::stats("capture_ms", &mut times)
        );
    }
}

/// Monitor rects (physical pixels), primary first.
pub fn monitors() -> Vec<RECT> {
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HMONITOR};
    unsafe extern "system" fn each(_m: HMONITOR, _dc: HDC, r: *mut RECT, data: LPARAM) -> windows::core::BOOL {
        let v = unsafe { &mut *(data.0 as *mut Vec<RECT>) };
        v.push(unsafe { *r });
        true.into()
    }
    let mut v: Vec<RECT> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut v as isize));
    }
    v.sort_by_key(|r| (r.left != 0 || r.top != 0) as u8);
    v
}

/// Put display 2 `where` (right|left|above|below) of the primary one.
pub fn layout(place: &str) {
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let mut names = Vec::new();
        let mut i = 0;
        loop {
            let mut dd = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            if !EnumDisplayDevicesW(None, i, &mut dd, 0).as_bool() {
                break;
            }
            let name = String::from_utf16_lossy(&dd.DeviceName).trim_end_matches('\0').to_string();
            let attached = (dd.StateFlags.0 & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP.0) != 0;
            let primary = (dd.StateFlags.0 & DISPLAY_DEVICE_PRIMARY_DEVICE.0) != 0;
            eprintln!("device {i}: {name} attached={attached} primary={primary} flags={:x}", dd.StateFlags.0);
            names.push((dd.DeviceName, attached, primary));
            i += 1;
        }
        let primary = names.iter().find(|n| n.2).map(|n| n.0);
        let mut pm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
        if let Some(p) = primary {
            let _ = EnumDisplaySettingsW(windows::core::PCWSTR(p.as_ptr()), ENUM_CURRENT_SETTINGS, &mut pm);
        }
        for (name, _attached, is_primary) in names.iter().filter(|n| !n.2) {
            let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
            if !EnumDisplaySettingsW(windows::core::PCWSTR(name.as_ptr()), ENUM_REGISTRY_SETTINGS, &mut dm).as_bool() {
                let _ = EnumDisplaySettingsW(windows::core::PCWSTR(name.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm);
            }
            let _ = is_primary;
            if dm.dmPelsWidth == 0 {
                dm.dmPelsWidth = 1920;
                dm.dmPelsHeight = 1080;
            }
            let (w, h) = (dm.dmPelsWidth as i32, dm.dmPelsHeight as i32);
            let (pw, ph) = (pm.dmPelsWidth as i32, pm.dmPelsHeight as i32);
            let (px, py) = match place {
                "left" => (-w, 0),
                "above" => (0, -h),
                "below" => (0, ph),
                _ => (pw, 0),
            };
            dm.Anonymous1.Anonymous2.dmPosition.x = px;
            dm.Anonymous1.Anonymous2.dmPosition.y = py;
            dm.dmFields |= DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT;
            let r = ChangeDisplaySettingsExW(
                windows::core::PCWSTR(name.as_ptr()),
                Some(&dm),
                None,
                CDS_UPDATEREGISTRY | CDS_NORESET,
                None,
            );
            eprintln!("place {} {w}x{h} at ({px},{py}): {r:?}", String::from_utf16_lossy(name).trim_end_matches('\0'));
        }
        let r = ChangeDisplaySettingsExW(None, None, None, CDS_TYPE(0), None);
        eprintln!("apply: {r:?}");
        std::thread::sleep(Duration::from_secs(3));
        eprintln!("monitors now: {:?}", monitors());
    }
}
