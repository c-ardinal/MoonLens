//! Start-up splash (Windows): a plain native window shown the moment the
//! process starts, before the WebView2 runtime and the main window's
//! page are up (several seconds after a click on a fresh build).
//!
//! It holds the app icon and name only, needs no WebView, and closes
//! when the main window shows ([`close`], see [`crate::startup`]).

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect,
    SelectObject, SetBkMode, SetTextColor, UpdateWindow, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
    FW_SEMIBOLD, HGDIOBJ, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, DrawIconEx, GetMessageW,
    GetSystemMetrics, LoadImageW, PostMessageW, PostQuitMessage, RegisterClassW, ShowWindow,
    DI_NORMAL, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, MSG, SM_CXSCREEN, SM_CYSCREEN,
    SW_SHOWNOACTIVATE, WM_CLOSE, WM_DESTROY, WM_PAINT, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

/// The splash window while it is open, else 0.
static WINDOW: AtomicIsize = AtomicIsize::new(0);

const WIDTH: i32 = 320;
const HEIGHT: i32 = 180;
const ICON: i32 = 64;
/// The app icon tauri-build embeds (the id Windows uses as the default
/// application icon).
const ICON_RESOURCE: u16 = 32512;
/// Background and text: the dark surface and ink of the main window.
const BACKGROUND: COLORREF = COLORREF(0x0014_0f0d);
const INK: COLORREF = COLORREF(0x00e8_e2dc);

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
    // window procedure below touches only its own window.
    let hwnd = unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&class);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name,
            w!("MoonLens"),
            WS_POPUP,
            (sw - WIDTH) / 2,
            (sh - HEIGHT) / 2,
            WIDTH,
            HEIGHT,
            None,
            None,
            Some(instance.into()),
            None,
        )
    };
    let Ok(hwnd) = hwnd else {
        return;
    };
    WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
    // SAFETY: the window was just created on this thread.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = UpdateWindow(hwnd);
    }
    let mut msg = MSG::default();
    // SAFETY: the standard message loop of this thread's window.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        unsafe { DispatchMessageW(&msg) };
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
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

/// Icon above the name, centred on the dark surface.
unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    let all = RECT {
        left: 0,
        top: 0,
        right: WIDTH,
        bottom: HEIGHT,
    };
    let brush = CreateSolidBrush(BACKGROUND);
    FillRect(dc, &all, brush);
    let _ = DeleteObject(HGDIOBJ(brush.0));

    let instance = GetModuleHandleW(None).unwrap_or_default();
    if let Ok(icon) = LoadImageW(
        Some(instance.into()),
        PCWSTR(ICON_RESOURCE as usize as *const u16),
        IMAGE_ICON,
        ICON,
        ICON,
        LR_DEFAULTCOLOR,
    ) {
        let _ = DrawIconEx(
            dc,
            (WIDTH - ICON) / 2,
            32,
            HICON(icon.0),
            ICON,
            ICON,
            0,
            None,
            DI_NORMAL,
        );
    }

    let font = CreateFontW(
        26,
        0,
        0,
        0,
        FW_SEMIBOLD.0 as i32,
        0,
        0,
        0,
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
        0,
        w!("Segoe UI"),
    );
    let old = SelectObject(dc, HGDIOBJ(font.0));
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, INK);
    let mut text: Vec<u16> = "MoonLens".encode_utf16().collect();
    let mut below = RECT {
        left: 0,
        top: 32 + ICON + 8,
        right: WIDTH,
        bottom: 32 + ICON + 8 + 36,
    };
    DrawTextW(
        dc,
        &mut text,
        &mut below,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
    SelectObject(dc, old);
    let _ = DeleteObject(HGDIOBJ(font.0));
    let _ = EndPaint(hwnd, &ps);
}
