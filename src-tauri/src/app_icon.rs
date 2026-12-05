//! The app icon at the system's icon sizes (Windows).
//!
//! tauri gives every window, and the tray through `default_window_icon`,
//! one image: the large icon (32 px at 100 %). The shell shrinks it for the
//! title bar, Task Manager and the tray, which blurs the pixel art, while
//! `icons/icon.ico` holds a design drawn for each small and large size
//! (16/20/24/32 and 32/40/48/64 px at 100/125/150/200 %). These load the
//! entry for the exact size instead.

use tauri::{
    image::Image,
    plugin::{Builder, TauriPlugin},
    Runtime,
};

/// The app icon resource tauri-build embeds (the id Windows uses as the
/// default application icon).
#[cfg(windows)]
pub(crate) const RESOURCE: u16 = 32512;

/// The app icon at the tray's size; `None` off Windows (the default window
/// icon is used there).
pub fn small_image() -> Option<Image<'static>> {
    #[cfg(windows)]
    {
        let size = win::small_size() as u32;
        Image::from_icon_resource(RESOURCE, size, size)
            .map_err(|e| tracing::warn!("app icon: {e}"))
            .ok()
    }
    #[cfg(not(windows))]
    None
}

/// Replaces the shrunk icon tauri sets on each new window (Windows only).
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    let builder = Builder::new("app-icon");
    #[cfg(windows)]
    let builder = builder.on_window_ready(|window| {
        if let Ok(hwnd) = window.hwnd() {
            win::apply(hwnd.0);
        }
    });
    builder.build()
}

#[cfg(windows)]
mod win {
    use std::sync::OnceLock;

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON,
        LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON, SYSTEM_METRICS_INDEX, WM_SETICON,
    };

    /// A square icon size from the system metrics, with `fallback` when the
    /// call fails.
    fn metric(index: SYSTEM_METRICS_INDEX, fallback: i32) -> i32 {
        match unsafe { GetSystemMetrics(index) } {
            n if n > 0 => n,
            _ => fallback,
        }
    }

    pub fn small_size() -> i32 {
        metric(SM_CXSMICON, 16)
    }

    fn large_size() -> i32 {
        metric(SM_CXICON, 32)
    }

    /// The icon file's entry at `size`, owned by the process.
    fn load(size: i32) -> Option<isize> {
        let instance = unsafe { GetModuleHandleW(None) }.ok()?;
        // Not LR_SHARED: a shared load returns the first size cached for
        // the resource, whatever size is asked for.
        unsafe {
            LoadImageW(
                Some(instance.into()),
                PCWSTR(super::RESOURCE as usize as *const u16),
                IMAGE_ICON,
                size,
                size,
                LR_DEFAULTCOLOR,
            )
        }
        .map_err(|e| tracing::warn!("app icon: {e}"))
        .ok()
        .map(|h| h.0 as isize)
    }

    /// The small and large icons, loaded once and kept for the process's
    /// lifetime (every window holds them, so they are never destroyed).
    fn icons() -> [(u32, Option<isize>); 2] {
        static ICONS: OnceLock<[(u32, Option<isize>); 2]> = OnceLock::new();
        *ICONS.get_or_init(|| {
            [
                (ICON_SMALL, load(small_size())),
                (ICON_BIG, load(large_size())),
            ]
        })
    }

    /// Sets the icon file's small and large entries on the window (title
    /// bar, Task Manager, Alt+Tab, taskbar).
    pub fn apply(hwnd: *mut core::ffi::c_void) {
        let hwnd = HWND(hwnd);
        for (kind, icon) in icons() {
            if let Some(icon) = icon {
                unsafe {
                    SendMessageW(
                        hwnd,
                        WM_SETICON,
                        Some(WPARAM(kind as usize)),
                        Some(LPARAM(icon)),
                    );
                }
            }
        }
    }
}
