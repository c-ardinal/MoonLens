//! Start-up splash (Windows): a plain native window shown the moment the
//! process starts, before the WebView2 runtime and the main window's
//! page are up (several seconds after a click on a fresh build).
//!
//! It draws what the main window's pixel theme draws: the striped,
//! dithered background, the header logo, a stepped loading bar and
//! the scanlines over everything. It needs no WebView and closes when
//! the main window shows ([`close`], see [`crate::startup`]). The
//! picture is composed in memory ([`Canvas`]) and copied in one go.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EndPaint,
    GdiFlush, InvalidateRect, SelectObject, UpdateWindow, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HDC, HGDIOBJ, PAINTSTRUCT, SRCCOPY,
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
/// [`close`] was called: a splash created after it closes at once.
static CLOSED: AtomicBool = AtomicBool::new(false);

const STEP_MS: u32 = 70;
const TIMER_ID: usize = 1;
const ICON_SIZE: i32 = 112;
const ICON_TOP: i32 = 36;

/// The app icon tauri-build embeds (the id Windows uses as the default
/// application icon).
const ICON_RESOURCE: u16 = 32512;

/// What the window procedure draws, owned by the splash thread.
struct State {
    /// Dots per inch of the screen (96 = 100 %).
    dpi: i32,
    step: i32,
    icon: Option<HICON>,
    /// Background, frame and logo: the part that never changes.
    base: Vec<u32>,
}

thread_local! {
    static STATE: RefCell<State> = const {
        RefCell::new(State { dpi: 96, step: 0, icon: None, base: Vec::new() })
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

/// Close the splash, also one whose thread has not made its window
/// yet (it then closes as soon as it has).
pub fn close() {
    CLOSED.store(true, Ordering::SeqCst);
    let hwnd = WINDOW.swap(0, Ordering::SeqCst);
    if hwnd != 0 {
        // SAFETY: posting to a window of this process; a window already
        // gone makes the call fail, which is harmless.
        let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

fn run() {
    if CLOSED.load(Ordering::SeqCst) {
        return;
    }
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
            let icon = px(ICON_SIZE, dpi);
            s.icon = LoadImageW(
                Some(instance.into()),
                PCWSTR(ICON_RESOURCE as usize as *const u16),
                IMAGE_ICON,
                icon,
                icon,
                LR_DEFAULTCOLOR,
            )
            .ok()
            .map(|h| HICON(h.0));
            let mut canvas = Canvas::new(dpi);
            canvas.base();
            let size = (canvas.w, canvas.h);
            s.base = canvas.px;
            size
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
    // A close that came while the window was being made saw no window:
    // close it here. (Store before load, as `close` does the reverse,
    // so one of the two sees the other.)
    if CLOSED.load(Ordering::SeqCst) && WINDOW.swap(0, Ordering::SeqCst) != 0 {
        // SAFETY: the window was just created on this thread.
        let _ = unsafe { DestroyWindow(hwnd) };
        release();
        return;
    }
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

/// Compose one frame in a DIB section and copy it to the window.
unsafe fn paint(hwnd: HWND, s: &State) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut canvas = Canvas::new(s.dpi);
    let (w, h) = (canvas.w, canvas.h);
    let mem = CreateCompatibleDC(Some(dc));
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
    if let Ok(bitmap) = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
        if !bits.is_null() {
            let old = SelectObject(mem, HGDIOBJ(bitmap.0));
            canvas.px.copy_from_slice(&s.base);
            canvas.bar(s.step);
            write(bits, &canvas.px);
            if let Some(icon) = s.icon {
                draw_icon(mem, icon, s.dpi, w);
            }
            let _ = GdiFlush();
            read(bits, &mut canvas.px);
            canvas.scanlines();
            write(bits, &canvas.px);
            let _ = BitBlt(dc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
            SelectObject(mem, old);
        }
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
    }
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

/// SAFETY (both): `bits` is a top-down 32-bit DIB section of exactly
/// `px.len()` pixels.
unsafe fn write(bits: *mut std::ffi::c_void, px: &[u32]) {
    std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u32, px.len());
}

unsafe fn read(bits: *mut std::ffi::c_void, px: &mut [u32]) {
    std::ptr::copy_nonoverlapping(bits as *const u32, px.as_mut_ptr(), px.len());
}

unsafe fn draw_icon(dc: HDC, icon: HICON, dpi: i32, width: i32) {
    let size = px(ICON_SIZE, dpi);
    let _ = DrawIconEx(
        dc,
        (width - size) / 2,
        px(ICON_TOP, dpi),
        icon,
        size,
        size,
        0,
        None,
        DI_NORMAL,
    );
}

// ---- The picture (no Win32 below: composed in plain memory) ----

/// Window size in 96-DPI pixels (scaled to the screen's DPI).
const WIDTH: i32 = 480;
const HEIGHT: i32 = 296;
const BORDER: i32 = 2;
/// One dot of the theme: the main window draws its pixel art at 2.
const DOT: i32 = 2;
/// One dot of the logo (the header draws it at [`DOT`]).
const LOGO_DOT: i32 = 3;
const LOGO_TOP: i32 = ICON_TOP + ICON_SIZE + 16;
const BAR_TOP: i32 = 248;
const SEGMENTS: i32 = 16;
const SEGMENT: i32 = 14;
const SEGMENT_GAP: i32 = 4;
const SEGMENT_HEIGHT: i32 = 10;
/// Segments lit at once; the lit run moves one segment per step.
const LIT: i32 = 4;

/// The theme's colours (`palette.svelte.ts`, dark), as 0x00RRGGBB.
const BLACK: u32 = 0x0b_08_05; // 0 surface
const STRIPE: u32 = 0x1c_12_07; // 1 stripes
const FRAME: u32 = 0x3a_28_10; // 2 frame, unlit segments
const DIM: u32 = 0x8a_5f_24; // 3 logo shadow
const AMBER: u32 = 0xff_b5_47; // 5 main colour

/// Background stripes (`stripeTile` in `pix.ts`): diagonal bands of a
/// 4×4 Bayer dither, in dots.
const STRIPE_PERIOD: f32 = 56.0;
const STRIPE_WIDTH: f32 = 22.0;
const STRIPE_SLANT: f32 = 0.6;
const STRIPE_LEVEL: f32 = 0.55;
const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
/// Scanlines (`pixel.css`): every other 96-DPI row darkened by 16 %.
const SCANLINE_KEEP: u32 = 84;

/// The header logo, dot for dot as `PixelLogo.svelte` draws it on
/// Windows (taken from its rendering; `#` = main colour, the shadow
/// one dot down-right is added when drawn).
const LOGO: [&str; 20] = [
    "......................###........###.......................................................###..",
    ".....####....###...######......######...####...###...###........#########..###....###...#######.",
    ".....####...####..########....########..####...###...###........#########..####...###..#########",
    ".....####...####..####.####..####.####..#####..###...###........########...####...###..####..##.",
    ".....#####..####.####..####..####..####.#####..###...###........###........#####..###.####......",
    "....#####..####.####...###..###...####.#####..###...###........###........#####..###.####.......",
    "....#####..####.####...########....###.######.###...###........###........#####..###..###.......",
    "....#####.#########....########....###.######.###...###........###........######.###..####......",
    "...#####.#########....########....###.##########...###........###........######.###..#####......",
    "...###############....########....###.###.######...###........########...##########...#####.....",
    "...###############....########....###.###.######...###........########...##########....#####....",
    "..###############....########....###.###.######...###........###........###.######......####....",
    "..###############....########....###.###..#####...###........###........###.######.......####...",
    "..###########.###....########....###.###..#####...###........###........###..#####........###...",
    "..###.#######.####...###..###...####.###..#####...###........###........###..#####........###...",
    ".###.#######.####...###..###...####.###...####...###........###........###..#####..#.....###....",
    ".###.###.###..###..####..####..###..###...####...###........###........###...####.###...####....",
    ".###.....###..########....########..###....###...#########..#########..###...####.##########....",
    "###.....###...#######....#######...###....###...#########..#########..###...####..########......",
    "###.....###....#####......#####....###....###...########...#########..###....###...######.......",
];

/// `v` 96-DPI pixels in device pixels.
fn px(v: i32, dpi: i32) -> i32 {
    v * dpi / 96
}

/// A frame in memory: `w`×`h` pixels of 0x00RRGGBB, top row first.
struct Canvas {
    dpi: i32,
    w: i32,
    h: i32,
    px: Vec<u32>,
}

impl Canvas {
    fn new(dpi: i32) -> Self {
        let (w, h) = (px(WIDTH, dpi), px(HEIGHT, dpi));
        Self {
            dpi,
            w,
            h,
            px: vec![BLACK; (w * h) as usize],
        }
    }

    /// Fill a rectangle given in 96-DPI pixels; the edges land on
    /// device pixels the way neighbouring rectangles' do (no gaps).
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let (x0, y0) = (px(x, self.dpi).max(0), px(y, self.dpi).max(0));
        let (x1, y1) = (
            px(x + w, self.dpi).min(self.w),
            px(y + h, self.dpi).min(self.h),
        );
        for yy in y0..y1 {
            let row = (yy * self.w) as usize;
            self.px[row + x0 as usize..row + x1 as usize].fill(c);
        }
    }

    /// Stripes, frame and logo.
    fn base(&mut self) {
        // Stripes, dot by dot, from the window's top left.
        for dy in 0..HEIGHT / DOT {
            for dx in 0..WIDTH / DOT {
                let v = (dx as f32 + dy as f32 * STRIPE_SLANT).rem_euclid(STRIPE_PERIOD);
                let dither = BAYER[(dy & 3) as usize][(dx & 3) as usize] as f32 / 16.0;
                if v < STRIPE_WIDTH && dither < STRIPE_LEVEL {
                    self.rect(dx * DOT, dy * DOT, DOT, DOT, STRIPE);
                }
            }
        }
        // Frame: two dots of amber around the edge.
        self.rect(0, 0, WIDTH, BORDER, AMBER);
        self.rect(0, HEIGHT - BORDER, WIDTH, BORDER, AMBER);
        self.rect(0, 0, BORDER, HEIGHT, AMBER);
        self.rect(WIDTH - BORDER, 0, BORDER, HEIGHT, AMBER);
        // Logo: shadow first, then the letters over it.
        let width = LOGO[0].len() as i32;
        let left = (WIDTH - (width + 1) * LOGO_DOT) / 2;
        for (offset, c) in [(LOGO_DOT, DIM), (0, AMBER)] {
            for (j, row) in LOGO.iter().enumerate() {
                for (i, b) in row.bytes().enumerate() {
                    if b == b'#' {
                        let (x, y) = (left + i as i32 * LOGO_DOT, LOGO_TOP + j as i32 * LOGO_DOT);
                        self.rect(x + offset, y + offset, LOGO_DOT, LOGO_DOT, c);
                    }
                }
            }
        }
    }

    /// The loading bar at `step`: a run of [`LIT`] segments moving
    /// right, round and round.
    fn bar(&mut self, step: i32) {
        let bar = SEGMENTS * (SEGMENT + SEGMENT_GAP) - SEGMENT_GAP;
        let left = (WIDTH - bar) / 2;
        for i in 0..SEGMENTS {
            let lit = (i - step).rem_euclid(SEGMENTS) < LIT;
            let x = left + i * (SEGMENT + SEGMENT_GAP);
            let c = if lit { AMBER } else { FRAME };
            self.rect(x, BAR_TOP, SEGMENT, SEGMENT_HEIGHT, c);
        }
    }

    /// Darken every other 96-DPI row, the icon included.
    fn scanlines(&mut self) {
        for y in 0..self.h {
            if (y * 96 / self.dpi) % 2 == 1 {
                let row = (y * self.w) as usize;
                for p in &mut self.px[row..row + self.w as usize] {
                    let ch = |s: u32| ((*p >> s & 0xff) * SCANLINE_KEEP / 100) << s;
                    *p = ch(16) | ch(8) | ch(0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_rows_are_one_width_of_dots() {
        let width = LOGO[0].len();
        assert!(LOGO
            .iter()
            .all(|r| r.len() == width && r.bytes().all(|b| b == b'#' || b == b'.')));
        // It fits the window with its shadow.
        assert!((width as i32 + 1) * LOGO_DOT <= WIDTH - 2 * BORDER);
        assert!(LOGO_TOP + (LOGO.len() as i32 + 1) * LOGO_DOT < BAR_TOP);
    }

    #[test]
    fn frame_fills_the_window_at_any_scaling() {
        for dpi in [96, 120, 144, 192] {
            let mut c = Canvas::new(dpi);
            c.base();
            c.bar(3);
            c.scanlines();
            assert_eq!(c.px.len(), (c.w * c.h) as usize);
            // Frame on every edge (row 0 is never a scanline).
            assert_eq!(c.px[0], AMBER);
            assert_eq!(c.px[(c.w - 1) as usize], AMBER);
        }
    }

    #[test]
    fn the_lit_run_moves_and_wraps() {
        let lit = |step: i32| -> Vec<i32> {
            (0..SEGMENTS)
                .filter(|i| (i - step).rem_euclid(SEGMENTS) < LIT)
                .collect()
        };
        assert_eq!(lit(0), [0, 1, 2, 3]);
        assert_eq!(lit(14), [0, 1, 14, 15]);
    }

    #[test]
    fn scanlines_darken_odd_rows_only() {
        let mut c = Canvas::new(96);
        c.px.fill(AMBER);
        c.scanlines();
        assert_eq!(c.px[0], AMBER);
        let dark = c.px[c.w as usize];
        assert_eq!(dark >> 16, 0xff * 84 / 100);
    }
}
