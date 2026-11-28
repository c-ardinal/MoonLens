//! Start-up splash (Windows): a plain native window shown the moment the
//! process starts, before the WebView2 runtime and the main window's
//! page are up (several seconds after a click on a fresh build).
//!
//! It holds the app icon, the logo of the main window's header and a
//! stepped loading bar (the segment style of the pixel theme), needs no
//! WebView, and closes when the main window shows ([`close`], see
//! [`crate::startup`]).

use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    CreateSolidBrush, DeleteDC, DeleteObject, EndPaint, FillRect, GdiFlush,
    GetTextExtentPoint32W, InvalidateRect, SelectObject, SetBkMode, SetTextColor, TextOutW,
    UpdateWindow, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    FW_BOLD, HBRUSH, HDC, HGDIOBJ, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForSystem, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, DrawIconEx,
    GetMessageW, GetSystemMetrics, KillTimer, LoadImageW, PostMessageW, PostQuitMessage,
    RegisterClassW, SetTimer, ShowWindow, DI_NORMAL, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, MSG,
    SM_CXSCREEN, SM_CYSCREEN, SW_SHOWNOACTIVATE, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_PAINT,
    WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

/// The splash window while it is open, else 0.
static WINDOW: AtomicIsize = AtomicIsize::new(0);

// Layout in 96-DPI pixels (scaled to the screen's DPI).
const WIDTH: i32 = 480;
const HEIGHT: i32 = 296;
const BORDER: i32 = 2;
const ICON: i32 = 112;
const ICON_TOP: i32 = 36;
const LOGO_TOP: i32 = ICON_TOP + ICON + 16;
/// Size of one logo dot (the header draws the same logo at 2).
const LOGO_DOT: i32 = 3;
const BAR_TOP: i32 = 248;
const SEGMENTS: i32 = 16;
const SEGMENT: i32 = 14;
const SEGMENT_GAP: i32 = 4;
const SEGMENT_HEIGHT: i32 = 10;
/// Segments lit at once; the lit run moves one segment per step.
const LIT: i32 = 4;
const STEP_MS: u32 = 70;
const TIMER_ID: usize = 1;

/// The logo as `PixelLogo.svelte` draws it: the word in the title
/// typeface, bold, 23 px, cut to two levels at [`LOGO_INK`] (of 255),
/// slanted by [`LOGO_SLANT`] per row, with a shadow one dot down-right.
const LOGO_TEXT: &str = "MOONLENS";
const LOGO_FONT: PCWSTR = w!("BIZ UDGothic");
const LOGO_SIZE: i32 = 23;
const LOGO_INK: u8 = 115;
const LOGO_SLANT: f32 = 0.3;

/// The app icon tauri-build embeds (the id Windows uses as the default
/// application icon).
const ICON_RESOURCE: u16 = 32512;
/// Colours of the main window's pixel theme (COLORREF is 0x00BBGGRR):
/// black surface, amber accent, dim amber (logo shadow), dark amber
/// for unlit segments.
const BACKGROUND: COLORREF = COLORREF(0x0005_080b);
const ACCENT: COLORREF = COLORREF(0x0047_b5ff);
const SHADOW: COLORREF = COLORREF(0x0024_5f8a);
const UNLIT: COLORREF = COLORREF(0x0010_283a);

/// The logo's dots: `rows` of `width`, already slanted.
struct Logo {
    width: i32,
    rows: Vec<Vec<bool>>,
}

/// What the window procedure draws, owned by the splash thread.
struct State {
    /// Dots per inch of the screen (96 = 100 %).
    dpi: i32,
    step: i32,
    icon: Option<HICON>,
    logo: Option<Logo>,
}

impl State {
    fn px(&self, v: i32) -> i32 {
        v * self.dpi / 96
    }
}

thread_local! {
    static STATE: RefCell<State> = const {
        RefCell::new(State { dpi: 96, step: 0, icon: None, logo: None })
    };
}

/// Show the splash on a thread of its own (it needs a message loop
/// while the main thread builds the app).
pub fn show() {
    std::thread::Builder::new()
        .name("splash".into())
        .spawn(run)
        .ok();
}

/// Close the splash. Does nothing when it is not open.
pub fn close() {
    let hwnd = WINDOW.swap(0, Ordering::SeqCst);
    if hwnd != 0 {
        // SAFETY: posting to a window of this process; a window already
        // gone makes the call fail, which is harmless.
        let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

fn run() {
    let class_name = w!("MoonLensSplash");
    // SAFETY: plain Win32 window creation with static strings; the
    // window procedure below touches only its own window and this
    // thread's state.
    let hwnd = unsafe {
        // Sharp at any scaling: this thread's windows get real pixels
        // (the rest of the process is set up by the windowing library).
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let dpi = GetDpiForSystem().max(96) as i32;
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let (width, height) = STATE.with_borrow_mut(|s| {
            s.dpi = dpi;
            s.icon = LoadImageW(
                Some(instance.into()),
                PCWSTR(ICON_RESOURCE as usize as *const u16),
                IMAGE_ICON,
                s.px(ICON),
                s.px(ICON),
                LR_DEFAULTCOLOR,
            )
            .ok()
            .map(|h| HICON(h.0));
            s.logo = logo();
            (s.px(WIDTH), s.px(HEIGHT))
        });
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&class);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class_name,
            w!("MoonLens"),
            WS_POPUP,
            (sw - width) / 2,
            (sh - height) / 2,
            width,
            height,
            None,
            None,
            Some(instance.into()),
            None,
        )
    };
    let Ok(hwnd) = hwnd else {
        release();
        return;
    };
    WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
    // SAFETY: the window was just created on this thread.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = UpdateWindow(hwnd);
        SetTimer(Some(hwnd), TIMER_ID, STEP_MS, None);
    }
    let mut msg = MSG::default();
    // SAFETY: the standard message loop of this thread's window.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        unsafe { DispatchMessageW(&msg) };
    }
    release();
}

/// Free the icon once the window is gone.
fn release() {
    STATE.with_borrow_mut(|s| {
        if let Some(icon) = s.icon.take() {
            // SAFETY: created on this thread; nothing draws with it now.
            let _ = unsafe { DestroyIcon(icon) };
        }
    });
}

/// Rasterise the logo the way the header does: the word drawn white
/// on black at its real size, each pixel lit when brighter than
/// [`LOGO_INK`], rows shifted right the higher they are.
fn logo() -> Option<Logo> {
    let text: Vec<u16> = LOGO_TEXT.encode_utf16().collect();
    // SAFETY: a memory DC and a DIB section of this function only,
    // freed before it returns; the pixel slice covers the DIB exactly.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let font = CreateFontW(
            -LOGO_SIZE,
            0,
            0,
            0,
            FW_BOLD.0 as i32,
            0,
            0,
            0,
            Default::default(),
            Default::default(),
            Default::default(),
            ANTIALIASED_QUALITY,
            0,
            LOGO_FONT,
        );
        let old_font = SelectObject(dc, HGDIOBJ(font.0));
        let mut size = SIZE::default();
        let _ = GetTextExtentPoint32W(dc, &text, &mut size);
        let (w, h) = (size.cx + 2, (LOGO_SIZE as f32 * 1.15).ceil() as i32 + 2);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let rows = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(bitmap) if !bits.is_null() => {
                let old_bitmap = SelectObject(dc, HGDIOBJ(bitmap.0));
                // A new DIB section is all zero: black.
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, COLORREF(0x00ff_ffff));
                let _ = TextOutW(dc, 0, 1, &text);
                let _ = GdiFlush();
                let pixels = std::slice::from_raw_parts(bits as *const u32, (w * h) as usize);
                let rows: Vec<Vec<bool>> = (0..h)
                    .map(|y| {
                        (0..w)
                            .map(|x| {
                                let p = pixels[(y * w + x) as usize];
                                // Grey anti-aliasing: any channel.
                                ((p >> 8) & 0xff) as u8 > LOGO_INK
                            })
                            .collect()
                    })
                    .collect();
                SelectObject(dc, old_bitmap);
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
                Some(rows)
            }
            _ => None,
        };
        SelectObject(dc, old_font);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteDC(dc);
        slant(rows?)
    }
}

/// Shift each row right by its slant and crop to the lit dots.
fn slant(rows: Vec<Vec<bool>>) -> Option<Logo> {
    let h = rows.len();
    let shift = |j: usize| ((h - 1 - j) as f32 * LOGO_SLANT).floor() as usize;
    let lit = |j: usize| rows[j].iter().enumerate().filter(|(_, on)| **on);
    let top = (0..h).find(|&j| lit(j).next().is_some())?;
    let bottom = (0..h).rev().find(|&j| lit(j).next().is_some())?;
    let left = (top..=bottom)
        .filter_map(|j| lit(j).next().map(|(i, _)| i + shift(j)))
        .min()?;
    let right = (top..=bottom)
        .filter_map(|j| lit(j).next_back().map(|(i, _)| i + shift(j)))
        .max()?;
    let width = right - left + 1;
    let rows = (top..=bottom)
        .map(|j| {
            let mut row = vec![false; width];
            for (i, _) in lit(j) {
                row[i + shift(j) - left] = true;
            }
            row
        })
        .collect();
    Some(Logo {
        width: width as i32,
        rows,
    })
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wparam.0 == TIMER_ID => {
            STATE.with_borrow_mut(|s| s.step = (s.step + 1) % SEGMENTS);
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        // The whole window is drawn in WM_PAINT (no flicker).
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            STATE.with_borrow(|s| paint(hwnd, s));
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = KillTimer(Some(hwnd), TIMER_ID);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Draw a frame off screen and copy it in one go.
unsafe fn paint(hwnd: HWND, s: &State) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    let (width, height) = (s.px(WIDTH), s.px(HEIGHT));
    let mem = CreateCompatibleDC(Some(dc));
    let bitmap = CreateCompatibleBitmap(dc, width, height);
    let old_bitmap = SelectObject(mem, HGDIOBJ(bitmap.0));
    draw(mem, s);
    let _ = BitBlt(dc, 0, 0, width, height, Some(mem), 0, 0, SRCCOPY);
    SelectObject(mem, old_bitmap);
    let _ = DeleteObject(HGDIOBJ(bitmap.0));
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

/// Accent frame; icon, logo and loading bar centred on the dark surface.
unsafe fn draw(dc: HDC, s: &State) {
    let (width, height) = (s.px(WIDTH), s.px(HEIGHT));
    let brush = |c: COLORREF| CreateSolidBrush(c);
    let (accent, shadow, unlit, background) =
        (brush(ACCENT), brush(SHADOW), brush(UNLIT), brush(BACKGROUND));
    let fill = |r: RECT, b: HBRUSH| {
        FillRect(dc, &r, b);
    };
    fill(rect(0, 0, width, height), accent);
    let border = s.px(BORDER).max(1);
    fill(
        rect(border, border, width - 2 * border, height - 2 * border),
        background,
    );

    if let Some(icon) = s.icon {
        let _ = DrawIconEx(
            dc,
            (width - s.px(ICON)) / 2,
            s.px(ICON_TOP),
            icon,
            s.px(ICON),
            s.px(ICON),
            0,
            None,
            DI_NORMAL,
        );
    }

    if let Some(logo) = &s.logo {
        // Whole device pixels per dot, as the header does.
        let dot = s.px(LOGO_DOT).max(1);
        let left = (width - (logo.width + 1) * dot) / 2;
        let top = s.px(LOGO_TOP);
        for (offset, b) in [(dot, shadow), (0, accent)] {
            for (j, row) in logo.rows.iter().enumerate() {
                for (i, on) in row.iter().enumerate() {
                    if *on {
                        let (x, y) = (left + i as i32 * dot, top + j as i32 * dot);
                        fill(rect(x + offset, y + offset, dot, dot), b);
                    }
                }
            }
        }
    }

    let bar = SEGMENTS * (SEGMENT + SEGMENT_GAP) - SEGMENT_GAP;
    let left = (WIDTH - bar) / 2;
    for i in 0..SEGMENTS {
        let lit = (i - s.step).rem_euclid(SEGMENTS) < LIT;
        let x = left + i * (SEGMENT + SEGMENT_GAP);
        fill(
            rect(
                s.px(x),
                s.px(BAR_TOP),
                s.px(x + SEGMENT) - s.px(x),
                s.px(SEGMENT_HEIGHT),
            ),
            if lit { accent } else { unlit },
        );
    }

    for b in [accent, shadow, unlit, background] {
        let _ = DeleteObject(HGDIOBJ(b.0));
    }
}

fn rect(left: i32, top: i32, width: i32, height: i32) -> RECT {
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slant_shifts_higher_rows_right_and_crops() {
        // A vertical stroke ten rows tall becomes a slope: the top row
        // moves floor(9 * 0.3) = 2 dots right, the bottom one none.
        let tall: Vec<Vec<bool>> = (0..10).map(|_| vec![false, true, false, false]).collect();
        let logo = slant(tall).unwrap();
        assert_eq!((logo.width, logo.rows.len()), (3, 10));
        assert!(logo.rows[0][2] && logo.rows[9][0]);
    }

    #[test]
    fn slant_of_nothing_is_none() {
        assert!(slant(vec![vec![false; 4]; 4]).is_none());
    }
}
