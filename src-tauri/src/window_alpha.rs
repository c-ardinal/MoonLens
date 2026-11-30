//! Keeps the transparent windows transparent (Windows).
//!
//! tao makes a window see-through once, when it is created: an empty
//! "blur behind" region asks DWM to take the window's own alpha. DWM can
//! drop that later (composition changes, the GPU process of WebView2
//! restarting, style or display-affinity changes, focus on some drivers)
//! and paints the window black from then on, while the page in it goes
//! on drawing (see tao's FIXME on `WM_DWMCOMPOSITIONCHANGED`).
//!
//! [`keep`] asks again after each window event that may have reset it
//! and once a [`PERIOD`] for the causes no event reports. Asking again
//! while the window is still transparent changes nothing on the screen.

use std::time::Duration;

use tauri::{AppHandle, Manager, WebviewWindow};

/// How often the request is renewed without an event.
pub const PERIOD: Duration = Duration::from_secs(1);

/// Whether a window event may have reset the transparency.
pub fn resets(event: &tauri::WindowEvent) -> bool {
    matches!(
        event,
        tauri::WindowEvent::Focused(_)
            | tauri::WindowEvent::Resized(_)
            | tauri::WindowEvent::ScaleFactorChanged { .. }
            | tauri::WindowEvent::ThemeChanged(_)
    )
}

/// Keep the transparent window `label` see-through for as long as it
/// exists. Without effect where the platform keeps it by itself.
pub fn keep(app: &AppHandle, label: &str) {
    if !cfg!(windows) {
        return;
    }
    let Some(win) = app.get_webview_window(label) else {
        return;
    };
    let ev_win = win.clone();
    win.on_window_event(move |event| {
        if resets(event) {
            refresh(&ev_win);
        }
    });
    let (app, label) = (app.clone(), label.to_string());
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(PERIOD).await;
            let Some(win) = app.get_webview_window(&label) else {
                break;
            };
            refresh(&win);
        }
    });
}

/// Ask DWM again to show `win` with its own alpha, on the thread that
/// owns the window. Callable from any thread.
pub fn refresh(win: &WebviewWindow) {
    #[cfg(windows)]
    {
        let owner = win.clone();
        let _ = win.run_on_main_thread(move || {
            if let Ok(hwnd) = owner.hwnd() {
                os::see_through(hwnd.0);
            }
        });
    }
    #[cfg(not(windows))]
    let _ = win;
}

#[cfg(windows)]
mod os {
    use std::ffi::c_void;

    #[repr(C)]
    struct BlurBehind {
        flags: u32,
        enable: i32,
        region: *mut c_void,
        transition_on_maximized: i32,
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmEnableBlurBehindWindow(hwnd: *mut c_void, blur: *const BlurBehind) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> *mut c_void;
        fn DeleteObject(object: *mut c_void) -> i32;
    }

    const DWM_BB_ENABLE: u32 = 0x1;
    const DWM_BB_BLURREGION: u32 = 0x2;

    /// The request tao makes at creation: blur behind an empty region,
    /// so nothing is blurred and the window's alpha shows through.
    pub fn see_through(hwnd: *mut c_void) {
        // SAFETY: the region is created, passed and deleted here; a
        // stale window handle only makes the DWM call fail.
        unsafe {
            let region = CreateRectRgn(0, 0, -1, -1);
            if region.is_null() {
                return;
            }
            let blur = BlurBehind {
                flags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                enable: 1,
                region,
                transition_on_maximized: 0,
            };
            DwmEnableBlurBehindWindow(hwnd, &blur);
            DeleteObject(region);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_that_may_reset_transparency() {
        assert!(resets(&tauri::WindowEvent::Focused(true)));
        assert!(resets(&tauri::WindowEvent::Focused(false)));
        assert!(resets(&tauri::WindowEvent::Resized(
            tauri::PhysicalSize::new(10, 10)
        )));
        assert!(!resets(&tauri::WindowEvent::Moved(
            tauri::PhysicalPosition::new(1, 1)
        )));
        assert!(!resets(&tauri::WindowEvent::Destroyed));
    }
}
