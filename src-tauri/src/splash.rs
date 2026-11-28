//! Start-up splash (Windows): a plain native window shown the moment the
//! process starts, before the WebView2 runtime and the main window's
//! page are up (several seconds after a click on a fresh build).
//!
//! It holds the app icon, the name and a stepped loading bar (the
//! segment style of the main window's pixel theme), needs no WebView,
//! and closes when the main window shows ([`close`], see
//! [`crate::startup`]).

use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush,
    DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, InvalidateRect, SelectObject,
    SetBkMode, SetTextColor, UpdateWindow, DT_CENTER, DT_SINGLELINE, DT_VCENTER, FW_BOLD, HDC,
    HFONT, HGDIOBJ, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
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
const HEIGHT: i32 = 290;
const BORDER: i32 = 2;
const ICON: i32 = 112;
const ICON_TOP: i32 = 44;
const NAME_TOP: i32 = ICON_TOP + ICON + 12;
const NAME_HEIGHT: i32 = 48;
const NAME_SIZE: i32 = 40;
const BAR_TOP: i32 = NAME_TOP + NAME_HEIGHT + 20;
const SEGMENTS: i32 = 16;
const SEGMENT: i32 = 14;
const SEGMENT_GAP: i32 = 4;
const SEGMENT_HEIGHT: i32 = 10;
/// Segments lit at once; the lit run moves one segment per step.
const LIT: i32 = 4;
const STEP_MS: u32 = 70;
const TIMER_ID: usize = 1;

/// The app icon tauri-build embeds (the id Windows uses as the default
/// application icon).
const ICON_RESOURCE: u16 = 32512;
/// Colours of the main window's pixel theme (COLORREF is 0x00BBGGRR):
/// black surface, amber accent, cream ink, dim amber for unlit segments.
const BACKGROUND: COLORREF = COLORREF(0x0005_080b);
const ACCENT: COLORREF = COLORREF(0x0047_b5ff);
const INK: COLORREF = COLORREF(0x00a6_e0ff);
const UNLIT: COLORREF = COLORREF(0x0014_2a3d);

/// What the window procedure draws, owned by the splash thread.
struct State {
    /// Physical pixels per 96-DPI pixel, times 96.
    dpi: i32,
    step: i32,
    icon: Option<HICON>,
    font: Option<HFONT>,
}

impl State {
    fn px(&self, v: i32) -> i32 {
        v * self.dpi / 96
    }
}

thread_local! {
    static STATE: RefCell<State> = const {
        RefCell::new(State { dpi: 96, step: 0, icon: None, font: None })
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
            s.font = Some(CreateFontW(
                s.px(NAME_SIZE),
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
                Default::default(),
                0,
                w!("Segoe UI"),
            ));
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

/// Free the icon and the font once the window is gone.
fn release() {
    STATE.with_borrow_mut(|s| {
        // SAFETY: both were created on this thread and nothing draws
        // with them any more.
        unsafe {
            if let Some(icon) = s.icon.take() {
                let _ = DestroyIcon(icon);
            }
            if let Some(font) = s.font.take() {
                let _ = DeleteObject(HGDIOBJ(font.0));
            }
        }
    });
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

/// Accent frame; icon, name and loading bar centred on the dark surface.
unsafe fn draw(dc: HDC, s: &State) {
    let (width, height) = (s.px(WIDTH), s.px(HEIGHT));
    let fill = |rect: RECT, colour: COLORREF| {
        let brush = CreateSolidBrush(colour);
        FillRect(dc, &rect, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    };
    fill(rect(0, 0, width, height), ACCENT);
    let border = s.px(BORDER).max(1);
    fill(
        rect(border, border, width - 2 * border, height - 2 * border),
        BACKGROUND,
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

    if let Some(font) = s.font {
        let old = SelectObject(dc, HGDIOBJ(font.0));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, INK);
        let mut text: Vec<u16> = "MoonLens".encode_utf16().collect();
        let mut name = rect(0, s.px(NAME_TOP), width, s.px(NAME_HEIGHT));
        DrawTextW(
            dc,
            &mut text,
            &mut name,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        SelectObject(dc, old);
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
            if lit { ACCENT } else { UNLIT },
        );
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
