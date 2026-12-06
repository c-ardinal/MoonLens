//! Screen capture that leaves given windows out, without hiding them
//! from anything else (macOS, CoreGraphics window list).
//!
//! The translation windows must be missing from MoonLens' own captures.
//! Content protection (`NSWindowSharingNone`) did that, but also kept the
//! windows out of the user's screenshots and, up to macOS 14, out of
//! every screen recording. Here the picture is put together from the
//! windows on screen minus the translation windows
//! (`CGWindowListCreateImageFromArray`), for MoonLens alone; the windows
//! themselves stay capturable for everything else.
//!
//! Where the call fails, [`capture`] answers `None`; there is no
//! per-capture switch on macOS to fall back to (see
//! [`crate::lens_shield::grab`]).

use crate::capture::rect::GlobalRect;
use image::RgbaImage;

/// `rect` (display coordinates, as the monitor capture takes them)
/// without the windows `leave_out` (window numbers), or `None` where
/// that is not available.
#[cfg(target_os = "macos")]
pub fn capture(rect: GlobalRect, leave_out: &[isize]) -> Option<RgbaImage> {
    sys::capture(rect, leave_out)
}

/// `rect` without the windows `leave_out`, or `None` where that is not
/// available.
#[cfg(not(target_os = "macos"))]
pub fn capture(_rect: GlobalRect, _leave_out: &[isize]) -> Option<RgbaImage> {
    None
}

/// The windows to put into the picture: `on_screen` (front to back, as
/// the window server lists them) without `leave_out`, order kept.
pub fn kept(on_screen: &[u32], leave_out: &[isize]) -> Vec<u32> {
    on_screen
        .iter()
        .copied()
        .filter(|&id| !leave_out.contains(&(id as isize)))
        .collect()
}

/// An RGBA picture from `width` x `height` BGRA pixels, `stride` bytes
/// a row (rows may carry padding at the end). `None` when the data is
/// too short.
pub fn from_bgra(data: &[u8], width: usize, height: usize, stride: usize) -> Option<RgbaImage> {
    if width == 0
        || height == 0
        || stride < width * 4
        || data.len() < stride * (height - 1) + width * 4
    {
        return None;
    }
    let mut out = Vec::with_capacity(width * height * 4);
    for row in 0..height {
        let line = &data[row * stride..row * stride + width * 4];
        for [b, g, r, a] in line.as_chunks::<4>().0 {
            out.extend_from_slice(&[*r, *g, *b, *a]);
        }
    }
    RgbaImage::from_raw(width as u32, height as u32, out)
}

#[cfg(target_os = "macos")]
mod sys {
    use super::GlobalRect;
    use image::RgbaImage;
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    type CFRef = *const c_void;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGWindowListCreate(option: u32, relative_to: u32) -> CFRef;
        fn CGWindowListCreateImageFromArray(bounds: CGRect, windows: CFRef, option: u32) -> CFRef;
        fn CGImageGetWidth(image: CFRef) -> usize;
        fn CGImageGetHeight(image: CFRef) -> usize;
        fn CGImageGetBytesPerRow(image: CFRef) -> usize;
        fn CGImageGetBitsPerPixel(image: CFRef) -> usize;
        fn CGImageGetDataProvider(image: CFRef) -> CFRef;
        fn CGDataProviderCopyData(provider: CFRef) -> CFRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFArrayCreate(
            allocator: CFRef,
            values: *const CFRef,
            count: isize,
            callbacks: *const c_void,
        ) -> CFRef;
        fn CFArrayGetCount(array: CFRef) -> isize;
        fn CFArrayGetValueAtIndex(array: CFRef, index: isize) -> CFRef;
        fn CFDataGetLength(data: CFRef) -> isize;
        fn CFDataGetBytePtr(data: CFRef) -> *const u8;
        fn CFRelease(object: CFRef);
    }

    const ON_SCREEN_ONLY: u32 = 1;
    const NULL_WINDOW: u32 = 0;
    const IMAGE_DEFAULT: u32 = 0;

    /// A CoreFoundation object released when dropped.
    struct Owned(CFRef);

    impl Owned {
        fn new(object: CFRef) -> Option<Self> {
            (!object.is_null()).then_some(Self(object))
        }
    }

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the object came from a Create/Copy call (owned).
            unsafe { CFRelease(self.0) };
        }
    }

    pub fn capture(rect: GlobalRect, leave_out: &[isize]) -> Option<RgbaImage> {
        if rect.w == 0 || rect.h == 0 {
            return None;
        }
        // SAFETY: every object passed on is checked for null and stays
        // alive (`Owned`) until the calls using it return. The window
        // arrays hold window numbers as values, not objects (no
        // callbacks), as the window server lists them.
        unsafe {
            let all = Owned::new(CGWindowListCreate(ON_SCREEN_ONLY, NULL_WINDOW))?;
            let on_screen: Vec<u32> = (0..CFArrayGetCount(all.0))
                .map(|i| CFArrayGetValueAtIndex(all.0, i) as usize as u32)
                .collect();
            let ids: Vec<CFRef> = super::kept(&on_screen, leave_out)
                .into_iter()
                .map(|id| id as usize as CFRef)
                .collect();
            let windows = Owned::new(CFArrayCreate(
                std::ptr::null(),
                ids.as_ptr(),
                ids.len() as isize,
                std::ptr::null(),
            ))?;
            let bounds = CGRect {
                x: rect.x as f64,
                y: rect.y as f64,
                w: rect.w as f64,
                h: rect.h as f64,
            };
            let image = Owned::new(CGWindowListCreateImageFromArray(
                bounds,
                windows.0,
                IMAGE_DEFAULT,
            ))?;
            if CGImageGetBitsPerPixel(image.0) != 32 {
                return None;
            }
            let (width, height) = (CGImageGetWidth(image.0), CGImageGetHeight(image.0));
            let stride = CGImageGetBytesPerRow(image.0);
            let provider = CGImageGetDataProvider(image.0);
            if provider.is_null() {
                return None;
            }
            let data = Owned::new(CGDataProviderCopyData(provider))?;
            let bytes = CFDataGetBytePtr(data.0);
            if bytes.is_null() {
                return None;
            }
            let pixels = std::slice::from_raw_parts(bytes, CFDataGetLength(data.0) as usize);
            super::from_bgra(pixels, width, height, stride)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_out_windows_are_dropped_and_the_order_kept() {
        assert_eq!(kept(&[40, 7, 12, 3], &[7, 3]), vec![40, 12]);
        assert_eq!(kept(&[5, 6], &[]), vec![5, 6]);
        assert_eq!(kept(&[], &[5]), Vec::<u32>::new());
    }

    #[test]
    fn rows_with_padding_turn_into_rgba() {
        // 2 x 2 BGRA, 12 bytes a row (4 bytes of padding).
        let data = [
            1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 0, 0, //
            9, 10, 11, 12, 13, 14, 15, 16, 0, 0, 0, 0,
        ];
        let img = from_bgra(&data, 2, 2, 12).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [3, 2, 1, 4]);
        assert_eq!(img.get_pixel(1, 1).0, [15, 14, 13, 16]);
    }

    #[test]
    fn short_data_gives_no_picture() {
        assert!(from_bgra(&[0; 15], 2, 2, 8).is_none());
        assert!(from_bgra(&[0; 16], 2, 2, 4).is_none());
        assert!(from_bgra(&[], 0, 0, 0).is_none());
    }
}
