//! Screen capture that leaves given windows out, without hiding them
//! from anything else (Windows Magnification API).
//!
//! The translation windows must be missing from MoonLens' own captures.
//! `WDA_EXCLUDEFROMCAPTURE`, switched on around each capture
//! ([`crate::lens_shield::excluded`]), removes them from every capture
//! the system makes in that moment: a screen recorder lost the windows
//! four times a second (flicker in the recording). The magnifier control
//! renders the desktop with a list of windows left out
//! (`MagSetWindowFilterList`), for MoonLens alone.
//!
//! Limits found on Windows (CI with a virtual second monitor):
//! - The control must sit at the origin of the primary monitor; placed
//!   at the captured spot it captures nothing on a secondary one.
//! - A control larger than the primary monitor, or one resized between
//!   two captures, ends the process inside the API. The control keeps
//!   one size ([`tile_size`]) and a larger capture is put together from
//!   tiles of that size ([`plan`]).
//!
//! Where the API fails, [`capture`] answers `None` and the caller falls
//! back to the switched exclusion.

use crate::capture::rect::GlobalRect;

/// The largest tile: small enough for any primary monitor in use, large
/// enough that a translation window takes one or a few.
const TILE: (u32, u32) = (1024, 768);

/// The size of the magnifier control (and of every tile) for a primary
/// monitor of `primary` pixels.
pub fn tile_size(primary: (u32, u32)) -> (u32, u32) {
    (TILE.0.min(primary.0), TILE.1.min(primary.1))
}

/// One tile of a capture: `source` (the tile's size) is rendered, and
/// its part at `from` of `size` goes to `to` in the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    pub source: GlobalRect,
    pub from: (u32, u32),
    pub to: (u32, u32),
    pub size: (u32, u32),
}

/// The tiles of size `tile` that make up `rect`, each inside `screen`
/// (the virtual screen): a tile that would reach past its edge is moved
/// back and overlaps the one before. Empty when a tile does not fit on
/// the screen or `rect` is empty.
pub fn plan(rect: GlobalRect, tile: (u32, u32), screen: GlobalRect) -> Vec<Tile> {
    let (tw, th) = tile;
    if tw == 0 || th == 0 || tw > screen.w || th > screen.h || rect.w == 0 || rect.h == 0 {
        return Vec::new();
    }
    let place = |want: i32, size: u32, lo: i32, span: u32| -> i32 {
        want.clamp(lo, lo + (span - size) as i32)
    };
    let mut out = Vec::new();
    let mut ty = 0;
    while ty < rect.h {
        let h = th.min(rect.h - ty);
        let sy = place(rect.y + ty as i32, th, screen.y, screen.h);
        let mut tx = 0;
        while tx < rect.w {
            let w = tw.min(rect.w - tx);
            let sx = place(rect.x + tx as i32, tw, screen.x, screen.w);
            out.push(Tile {
                source: GlobalRect {
                    x: sx,
                    y: sy,
                    w: tw,
                    h: th,
                },
                from: (
                    (rect.x + tx as i32 - sx) as u32,
                    (rect.y + ty as i32 - sy) as u32,
                ),
                to: (tx, ty),
                size: (w, h),
            });
            tx += tw;
        }
        ty += th;
    }
    out
}

/// `rect` (physical pixels) without the windows `leave_out`, or `None`
/// where the magnifier is not available.
#[cfg(windows)]
pub fn capture(rect: GlobalRect, leave_out: &[isize]) -> Option<image::RgbaImage> {
    sys::capture(rect, leave_out)
}

/// `rect` (physical pixels) without the windows `leave_out`, or `None`
/// where the magnifier is not available.
#[cfg(not(windows))]
pub fn capture(_rect: GlobalRect, _leave_out: &[isize]) -> Option<image::RgbaImage> {
    None
}

#[cfg(windows)]
mod sys {
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
    use std::time::Duration;

    use image::RgbaImage;
    use parking_lot::Mutex;
    use windows::core::{w, BOOL};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::HRGN;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Magnification::{
        MagInitialize, MagSetImageScalingCallback, MagSetWindowFilterList, MagSetWindowSource,
        MAGIMAGEHEADER, MW_FILTERMODE_EXCLUDE, WC_MAGNIFIER,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetSystemMetrics,
        PeekMessageW, RegisterClassW, TranslateMessage, MSG, PM_REMOVE, SM_CXSCREEN,
        SM_CXVIRTUALSCREEN, SM_CYSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        SYSTEM_METRICS_INDEX, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW, WS_CHILD, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
    };

    use super::{plan, tile_size, GlobalRect};

    /// The magnifier failed once: the switched exclusion from then on.
    static BROKEN: AtomicBool = AtomicBool::new(false);
    /// The magnifier's own thread (its windows live there).
    static WORKER: Mutex<Option<Sender<Job>>> = Mutex::new(None);
    /// Longest wait for one capture before giving up on the magnifier.
    const ANSWER: Duration = Duration::from_secs(3);

    struct Job {
        rect: GlobalRect,
        leave_out: Vec<isize>,
        answer: Sender<Option<RgbaImage>>,
    }

    pub fn capture(rect: GlobalRect, leave_out: &[isize]) -> Option<RgbaImage> {
        if BROKEN.load(Ordering::Relaxed) {
            return None;
        }
        let (answer, got) = mpsc::channel();
        let job = Job {
            rect,
            leave_out: leave_out.to_vec(),
            answer,
        };
        {
            let mut worker = WORKER.lock();
            let sender = worker.get_or_insert_with(start);
            if sender.send(job).is_err() {
                *worker = None;
                give_up("magnifier thread ended");
                return None;
            }
        }
        match got.recv_timeout(ANSWER) {
            Ok(image) => image,
            Err(_) => {
                give_up("no answer from the magnifier");
                None
            }
        }
    }

    fn give_up(why: &str) {
        if !BROKEN.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                "window translation: {why}; capture exclusion of the translation windows is switched per capture instead"
            );
        }
    }

    fn start() -> Sender<Job> {
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("magnifier".into())
            .spawn(move || run(rx));
        if let Err(e) = spawned {
            give_up(&format!("no magnifier thread: {e}"));
        }
        tx
    }

    /// The control and its hidden host window.
    struct Control {
        host: HWND,
        view: HWND,
        tile: (u32, u32),
    }

    impl Drop for Control {
        fn drop(&mut self) {
            // SAFETY: a window created on this thread; the control goes
            // with its host.
            unsafe {
                let _ = DestroyWindow(self.host);
            }
        }
    }

    /// The magnifier thread: captures one job at a time, its windows'
    /// messages pumped in between. Ends at the first failure.
    fn run(jobs: Receiver<Job>) {
        // SAFETY: plain initialisation of the API on this thread.
        if !unsafe { MagInitialize() }.as_bool() {
            give_up("MagInitialize failed");
            return;
        }
        let mut control: Option<Control> = None;
        loop {
            pump();
            match jobs.recv_timeout(Duration::from_millis(250)) {
                Ok(job) => {
                    let image = take(&mut control, job.rect, &job.leave_out);
                    let failed = image.is_none();
                    let _ = job.answer.send(image);
                    if failed {
                        give_up("a capture failed");
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn pump() {
        // SAFETY: the message loop of this thread's own windows.
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    fn metric(i: SYSTEM_METRICS_INDEX) -> i32 {
        // SAFETY: plain query.
        unsafe { GetSystemMetrics(i) }
    }

    fn take(
        control: &mut Option<Control>,
        rect: GlobalRect,
        leave_out: &[isize],
    ) -> Option<RgbaImage> {
        let primary = (
            metric(SM_CXSCREEN).max(0) as u32,
            metric(SM_CYSCREEN).max(0) as u32,
        );
        let tile = tile_size(primary);
        // A control of another size is a new control: resizing one
        // between captures ends the process.
        if control.as_ref().is_some_and(|c| c.tile != tile) {
            *control = None;
        }
        if control.is_none() {
            *control = Some(create(tile)?);
        }
        let view = control.as_ref()?.view;
        let screen = GlobalRect {
            x: metric(SM_XVIRTUALSCREEN),
            y: metric(SM_YVIRTUALSCREEN),
            w: metric(SM_CXVIRTUALSCREEN).max(0) as u32,
            h: metric(SM_CYVIRTUALSCREEN).max(0) as u32,
        };
        let tiles = plan(rect, tile, screen);
        if tiles.is_empty() {
            return None;
        }
        let mut list: Vec<HWND> = leave_out.iter().map(|&h| HWND(h as _)).collect();
        // SAFETY: `list` outlives the call, which copies it.
        let filtered = unsafe {
            MagSetWindowFilterList(
                view,
                MW_FILTERMODE_EXCLUDE,
                list.len() as i32,
                list.as_mut_ptr(),
            )
        };
        if !filtered.as_bool() {
            return None;
        }
        let mut out = RgbaImage::new(rect.w, rect.h);
        for t in tiles {
            FRAME.with(|f| f.borrow_mut().take());
            let source = RECT {
                left: t.source.x,
                top: t.source.y,
                right: t.source.x + t.source.w as i32,
                bottom: t.source.y + t.source.h as i32,
            };
            // SAFETY: a live control of this thread; `on_frame` runs
            // inside this call and copies the rendered pixels.
            if !unsafe { MagSetWindowSource(view, source) }.as_bool() {
                return None;
            }
            let frame = FRAME.with(|f| f.borrow_mut().take())?;
            if frame.width < t.from.0 + t.size.0 || frame.height < t.from.1 + t.size.1 {
                return None;
            }
            for row in 0..t.size.1 {
                let start = (t.from.1 + row) as usize * frame.stride + t.from.0 as usize * 4;
                let line = &frame.pixels[start..start + t.size.0 as usize * 4];
                for (col, p) in line.as_chunks::<4>().0.iter().enumerate() {
                    // The rendered pixels are BGRA.
                    out.put_pixel(
                        t.to.0 + col as u32,
                        t.to.1 + row,
                        image::Rgba([p[2], p[1], p[0], 255]),
                    );
                }
            }
        }
        Some(out)
    }

    unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: default handling of this thread's own window.
        unsafe { DefWindowProcW(hwnd, msg, w, l) }
    }

    fn create(tile: (u32, u32)) -> Option<Control> {
        // SAFETY: window creation on this thread; a second registration
        // of the class fails harmlessly.
        unsafe {
            let instance = GetModuleHandleW(None).ok()?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(host_proc),
                hInstance: instance.into(),
                lpszClassName: w!("MoonLensMagnifierHost"),
                ..Default::default()
            };
            RegisterClassW(&class);
            // Never shown: the control renders for the callback only.
            let host = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("MoonLensMagnifierHost"),
                w!(""),
                WS_POPUP,
                0,
                0,
                tile.0 as i32,
                tile.1 as i32,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .ok()?;
            let view = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                WC_MAGNIFIER,
                w!(""),
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0),
                0,
                0,
                tile.0 as i32,
                tile.1 as i32,
                Some(host),
                None,
                Some(instance.into()),
                None,
            );
            let control = Control {
                host,
                view: view.ok()?,
                tile,
            };
            if !MagSetImageScalingCallback(control.view, Some(on_frame)).as_bool() {
                return None;
            }
            Some(control)
        }
    }

    /// Pixels of the last rendered tile (BGRA rows of `stride` bytes).
    struct Frame {
        pixels: Vec<u8>,
        width: u32,
        height: u32,
        stride: usize,
    }

    thread_local! {
        static FRAME: RefCell<Option<Frame>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn on_frame(
        _hwnd: HWND,
        src: *mut core::ffi::c_void,
        header: MAGIMAGEHEADER,
        _dest: *mut core::ffi::c_void,
        _dest_header: MAGIMAGEHEADER,
        _unclipped: RECT,
        _clipped: RECT,
        _dirty: HRGN,
    ) -> BOOL {
        let (w, h, stride) = (header.width, header.height, header.stride as usize);
        let size = header.offset as usize + h as usize * stride;
        if src.is_null() || w == 0 || h == 0 || stride < w as usize * 4 || size > header.cbSize {
            return true.into();
        }
        // SAFETY: inside the buffer the header describes, valid for the
        // duration of this call.
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (src as *const u8).add(header.offset as usize),
                h as usize * stride,
            )
        };
        FRAME.with(|f| {
            *f.borrow_mut() = Some(Frame {
                pixels: bytes.to_vec(),
                width: w,
                height: h,
                stride,
            });
        });
        true.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: u32, h: u32) -> GlobalRect {
        GlobalRect { x, y, w, h }
    }

    #[test]
    fn a_small_capture_takes_one_tile_of_the_fixed_size() {
        let tiles = plan(r(100, 100, 400, 300), (1024, 768), r(0, 0, 1920, 1080));
        assert_eq!(
            tiles,
            vec![Tile {
                source: r(100, 100, 1024, 768),
                from: (0, 0),
                to: (0, 0),
                size: (400, 300),
            }]
        );
    }

    #[test]
    fn a_tile_past_the_screen_edge_moves_back_inside() {
        let tiles = plan(r(1700, 900, 200, 100), (1024, 768), r(0, 0, 1920, 1080));
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].source, r(896, 312, 1024, 768));
        assert_eq!(tiles[0].from, (804, 588));
        assert_eq!(tiles[0].size, (200, 100));
    }

    #[test]
    fn a_large_capture_is_covered_by_tiles_of_one_size() {
        let rect = r(1124, -980, 1800, 1000);
        let screen = r(0, -1080, 2944, 1848);
        let tiles = plan(rect, (1024, 768), screen);
        assert_eq!(tiles.len(), 4);
        let mut covered = vec![false; (rect.w * rect.h) as usize];
        for t in &tiles {
            assert_eq!((t.source.w, t.source.h), (1024, 768), "one control size");
            assert!(t.source.x >= screen.x && t.source.x + 1024 <= screen.x + screen.w as i32);
            assert!(t.source.y >= screen.y && t.source.y + 768 <= screen.y + screen.h as i32);
            // The part copied lies where the picture wants it.
            assert_eq!(t.source.x + t.from.0 as i32, rect.x + t.to.0 as i32);
            assert_eq!(t.source.y + t.from.1 as i32, rect.y + t.to.1 as i32);
            for y in t.to.1..t.to.1 + t.size.1 {
                for x in t.to.0..t.to.0 + t.size.0 {
                    covered[(y * rect.w + x) as usize] = true;
                }
            }
        }
        assert!(covered.iter().all(|&c| c), "every pixel from some tile");
    }

    #[test]
    fn the_tile_follows_a_small_primary_monitor() {
        assert_eq!(tile_size((1920, 1080)), (1024, 768));
        assert_eq!(tile_size((800, 600)), (800, 600));
    }

    #[test]
    fn no_tiles_when_the_tile_does_not_fit_on_the_screen() {
        assert!(plan(r(0, 0, 100, 100), (1024, 768), r(0, 0, 800, 600)).is_empty());
        assert!(plan(r(0, 0, 0, 100), (100, 100), r(0, 0, 800, 600)).is_empty());
    }
}
