//! Screen capture that leaves given windows out, without hiding them
//! from anything else (Linux on X11: Composite + Render).
//!
//! Without this, a translation window was hidden for every capture
//! (`hide`, 60 ms, `show`): it flickered on screen and in recordings,
//! and readings were kept a second apart. Here every top-level window
//! is redirected (automatic: the X server keeps painting the screen) so
//! that each one also has a picture of its own; the capture is put
//! together from those pictures, bottom to top, with the translation
//! windows left out, for MoonLens alone.
//!
//! The desktop under the windows comes from the wallpaper pixmap the
//! desktop publishes (black without one): the root window's own pixels
//! are the composed screen, translation windows included.
//!
//! The redirection lasts as long as MoonLens' connection (the process).
//! Effects a compositor draws itself (shadows) are not in the picture.
//! Wayland sessions have no such way: [`available`] is `false` there and
//! the window is hidden for the grab as before.

use crate::capture::rect::GlobalRect;
use image::RgbaImage;

/// Whether captures without given windows work in this session (X11,
/// Composite and Render present, no failure so far).
#[cfg(target_os = "linux")]
pub fn available() -> bool {
    sys::available()
}

/// Whether captures without given windows work in this session.
#[cfg(not(target_os = "linux"))]
pub fn available() -> bool {
    false
}

/// `rect` (root coordinates, physical pixels) without the windows
/// `leave_out` (X window ids), or `None` where that is not available.
#[cfg(target_os = "linux")]
pub fn capture(rect: GlobalRect, leave_out: &[isize]) -> Option<RgbaImage> {
    sys::capture(rect, leave_out)
}

/// `rect` without the windows `leave_out`, or `None` where that is not
/// available.
#[cfg(not(target_os = "linux"))]
pub fn capture(_rect: GlobalRect, _leave_out: &[isize]) -> Option<RgbaImage> {
    None
}

/// Whether GTK draws on X11 in a session with these variables (its own
/// choice: `GDK_BACKEND` first, then Wayland where a compositor is set).
pub fn x11_session(gdk_backend: Option<&str>, wayland_display: Option<&str>) -> bool {
    let asked = gdk_backend.and_then(|b| {
        b.split(',')
            .map(str::trim)
            .find(|b| !b.is_empty() && *b != "*")
    });
    match asked {
        Some(first) => first == "x11",
        None => wayland_display.is_none_or(str::is_empty),
    }
}

/// Where window `(x, y, w, h)` lies in `rect`: its offset there, or
/// `None` when the two do not meet.
pub fn placed(window: (i32, i32, i32, i32), rect: GlobalRect) -> Option<(i32, i32)> {
    let (x, y, w, h) = window;
    let (rx, ry, rw, rh) = (rect.x, rect.y, rect.w as i32, rect.h as i32);
    if w <= 0 || h <= 0 || x >= rx + rw || y >= ry + rh || x + w <= rx || y + h <= ry {
        return None;
    }
    Some((x - rx, y - ry))
}

/// An RGBA picture from `width` x `height` BGRX pixels (4 bytes each,
/// rows packed). `None` when the data is too short.
pub fn from_bgrx(data: &[u8], width: usize, height: usize) -> Option<RgbaImage> {
    if width == 0 || height == 0 || data.len() < width * height * 4 {
        return None;
    }
    let mut out = Vec::with_capacity(width * height * 4);
    for [b, g, r, _] in data[..width * height * 4].as_chunks::<4>().0 {
        out.extend_from_slice(&[*r, *g, *b, 255]);
    }
    RgbaImage::from_raw(width as u32, height as u32, out)
}

#[cfg(target_os = "linux")]
mod sys {
    use super::GlobalRect;
    use image::RgbaImage;
    use parking_lot::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use x11rb::connection::Connection;
    use x11rb::protocol::composite::{ConnectionExt as _, Redirect};
    use x11rb::protocol::render::{
        self, ConnectionExt as _, CreatePictureAux, PictOp, Pictformat, Picture,
    };
    use x11rb::protocol::xproto::*;
    use x11rb::rust_connection::RustConnection;

    /// Set on the first failure: the hidden-window capture is used from
    /// then on.
    static BROKEN: AtomicBool = AtomicBool::new(false);
    static STATE: Mutex<Option<State>> = Mutex::new(None);

    struct State {
        conn: RustConnection,
        root: Window,
        depth: u8,
        root_format: Pictformat,
        /// Render format of each visual.
        formats: Vec<(Visualid, Pictformat)>,
        /// Formats with an alpha channel (blended, not copied).
        alpha: Vec<Pictformat>,
    }

    pub fn available() -> bool {
        if BROKEN.load(Ordering::Relaxed) {
            return false;
        }
        let x11 = super::x11_session(
            std::env::var("GDK_BACKEND").ok().as_deref(),
            std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
        );
        if !x11 {
            return false;
        }
        let mut state = STATE.lock();
        if state.is_none() {
            match open() {
                Ok(s) => *state = Some(s),
                Err(e) => return give_up(&e),
            }
        }
        true
    }

    fn give_up(e: &anyhow::Error) -> bool {
        if !BROKEN.swap(true, Ordering::Relaxed) {
            tracing::warn!("x11 capture unavailable, hiding windows for captures: {e:#}");
        }
        false
    }

    fn open() -> anyhow::Result<State> {
        let (conn, n) = x11rb::connect(None)?;
        let screen = conn.setup().roots[n].clone();
        // Version 0.2: a window's own picture (NameWindowPixmap).
        let composite = conn.composite_query_version(0, 4)?.reply()?;
        anyhow::ensure!(
            (composite.major_version, composite.minor_version) >= (0, 2),
            "Composite {}.{}",
            composite.major_version,
            composite.minor_version
        );
        conn.render_query_version(0, 11)?.reply()?;
        // Pixels come back as 32-bit BGRX in this byte order only.
        anyhow::ensure!(
            conn.setup().image_byte_order == ImageOrder::LSB_FIRST
                && conn
                    .setup()
                    .pixmap_formats
                    .iter()
                    .any(|f| f.depth == screen.root_depth && f.bits_per_pixel == 32),
            "unsupported pixel layout"
        );
        let reply = conn.render_query_pict_formats()?.reply()?;
        let formats: Vec<(Visualid, Pictformat)> = reply
            .screens
            .iter()
            .flat_map(|s| &s.depths)
            .flat_map(|d| &d.visuals)
            .map(|v| (v.visual, v.format))
            .collect();
        let alpha = reply
            .formats
            .iter()
            .filter(|f| f.direct.alpha_mask != 0)
            .map(|f| f.id)
            .collect();
        let root_format = formats
            .iter()
            .find(|(v, _)| *v == screen.root_visual)
            .map(|(_, f)| *f)
            .ok_or_else(|| anyhow::anyhow!("no format for the root visual"))?;
        conn.composite_redirect_subwindows(screen.root, Redirect::AUTOMATIC)?
            .check()?;
        conn.flush()?;
        Ok(State {
            conn,
            root: screen.root,
            depth: screen.root_depth,
            root_format,
            formats,
            alpha,
        })
    }

    pub fn capture(rect: GlobalRect, leave_out: &[isize]) -> Option<RgbaImage> {
        if !available() || rect.w == 0 || rect.h == 0 {
            return None;
        }
        let state = STATE.lock();
        let state = state.as_ref()?;
        match compose(state, rect, leave_out) {
            Ok(picture) => Some(picture),
            Err(e) => {
                give_up(&e);
                None
            }
        }
    }

    /// The child of the root holding `win`: its frame under a
    /// reparenting window manager, or `win` itself.
    fn top_level(c: &RustConnection, root: Window, mut win: Window) -> anyhow::Result<Window> {
        for _ in 0..16 {
            let tree = c.query_tree(win)?.reply()?;
            if tree.parent == root || tree.parent == x11rb::NONE {
                return Ok(win);
            }
            win = tree.parent;
        }
        Ok(win)
    }

    fn compose(s: &State, rect: GlobalRect, leave_out: &[isize]) -> anyhow::Result<RgbaImage> {
        let c = &s.conn;
        let (w, h) = (rect.w as u16, rect.h as u16);
        let skip: Vec<Window> = leave_out
            .iter()
            .filter_map(|&id| top_level(c, s.root, id as Window).ok())
            .collect();
        let target = c.generate_id()?;
        c.create_pixmap(s.depth, target, s.root, w, h)?;
        let target_pic: Picture = c.generate_id()?;
        c.render_create_picture(target_pic, target, s.root_format, &CreatePictureAux::new())?;
        let result = paint(s, rect, &skip, target_pic).and_then(|()| {
            let image = c
                .get_image(ImageFormat::Z_PIXMAP, target, 0, 0, w, h, !0)?
                .reply()?;
            super::from_bgrx(&image.data, w as usize, h as usize)
                .ok_or_else(|| anyhow::anyhow!("short image"))
        });
        c.render_free_picture(target_pic)?;
        c.free_pixmap(target)?;
        c.flush()?;
        result
    }

    /// The wallpaper pixmap a desktop or wallpaper setter published on the
    /// root (`_XROOTPMAP_ID`, `ESETROOT_PMAP_ID`), at the root's depth.
    fn wallpaper(s: &State) -> anyhow::Result<Option<Pixmap>> {
        let c = &s.conn;
        for name in [&b"_XROOTPMAP_ID"[..], b"ESETROOT_PMAP_ID"] {
            let atom = c.intern_atom(true, name)?.reply()?.atom;
            if atom == x11rb::NONE {
                continue;
            }
            let prop = c
                .get_property(false, s.root, atom, AtomEnum::PIXMAP, 0, 1)?
                .reply()?;
            let Some(pixmap) = prop.value32().and_then(|mut v| v.next()) else {
                continue;
            };
            let fits = c
                .get_geometry(pixmap)?
                .reply()
                .is_ok_and(|g| g.depth == s.depth);
            if pixmap != x11rb::NONE && fits {
                return Ok(Some(pixmap));
            }
        }
        Ok(None)
    }

    /// Paint the desktop and every top-level window but `skip` into
    /// `target` (the size of `rect`).
    fn paint(s: &State, rect: GlobalRect, skip: &[Window], target: Picture) -> anyhow::Result<()> {
        let c = &s.conn;
        let (w, h) = (rect.w as u16, rect.h as u16);
        // The desktop: the wallpaper pixmap desktops publish on the root,
        // black without one. Not the root window itself: under the
        // redirection its pixels are the screen, every window included.
        c.render_fill_rectangles(
            PictOp::SRC,
            target,
            render::Color {
                red: 0,
                green: 0,
                blue: 0,
                alpha: 0xffff,
            },
            &[Rectangle {
                x: 0,
                y: 0,
                width: w,
                height: h,
            }],
        )?;
        if let Some(wallpaper) = wallpaper(s)? {
            let pic: Picture = c.generate_id()?;
            if c.render_create_picture(pic, wallpaper, s.root_format, &CreatePictureAux::new())?
                .check()
                .is_ok()
            {
                c.render_composite(
                    PictOp::SRC,
                    pic,
                    x11rb::NONE,
                    target,
                    rect.x as i16,
                    rect.y as i16,
                    0,
                    0,
                    0,
                    0,
                    w,
                    h,
                )?;
                c.render_free_picture(pic)?;
            }
        }
        // Bottom to top, as the server stacks them.
        let children = c.query_tree(s.root)?.reply()?.children;
        let mut asked = Vec::new();
        for child in children.into_iter().filter(|child| !skip.contains(child)) {
            asked.push((
                child,
                c.get_window_attributes(child)?,
                c.get_geometry(child)?,
            ));
        }
        for (child, attrs, geo) in asked {
            let (Ok(attrs), Ok(geo)) = (attrs.reply(), geo.reply()) else {
                continue;
            };
            if attrs.map_state != MapState::VIEWABLE || attrs.class != WindowClass::INPUT_OUTPUT {
                continue;
            }
            let border = 2 * geo.border_width as i32;
            let size = (geo.width as i32 + border, geo.height as i32 + border);
            let Some((dx, dy)) = super::placed((geo.x as i32, geo.y as i32, size.0, size.1), rect)
            else {
                continue;
            };
            let Some(format) = s
                .formats
                .iter()
                .find(|(v, _)| *v == attrs.visual)
                .map(|(_, f)| *f)
            else {
                continue;
            };
            let pixmap = c.generate_id()?;
            // A window unmapped in between has no picture: skipped.
            if c.composite_name_window_pixmap(child, pixmap)?
                .check()
                .is_err()
            {
                continue;
            }
            let pic: Picture = c.generate_id()?;
            c.render_create_picture(pic, pixmap, format, &CreatePictureAux::new())?;
            let op = if s.alpha.contains(&format) {
                PictOp::OVER
            } else {
                PictOp::SRC
            };
            c.render_composite(
                op,
                pic,
                x11rb::NONE,
                target,
                0,
                0,
                0,
                0,
                dx as i16,
                dy as i16,
                size.0 as u16,
                size.1 as u16,
            )?;
            c.render_free_picture(pic)?;
            c.free_pixmap(pixmap)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gtk_picks_x11_unless_wayland_is_there_or_asked_for() {
        assert!(x11_session(None, None));
        assert!(x11_session(None, Some("")));
        assert!(!x11_session(None, Some("wayland-0")));
        assert!(x11_session(Some("x11"), Some("wayland-0")));
        assert!(x11_session(Some("x11,wayland"), Some("wayland-0")));
        assert!(!x11_session(Some("wayland,x11"), None));
        assert!(!x11_session(Some("*"), Some("wayland-0")));
    }

    #[test]
    fn windows_are_placed_relative_to_the_capture() {
        let rect = GlobalRect {
            x: 100,
            y: 50,
            w: 200,
            h: 100,
        };
        assert_eq!(placed((90, 40, 50, 50), rect), Some((-10, -10)));
        assert_eq!(placed((300, 50, 10, 10), rect), None);
        assert_eq!(placed((0, 0, 100, 500), rect), None);
        assert_eq!(placed((150, 60, 0, 10), rect), None);
    }

    #[test]
    fn bgrx_turns_into_opaque_rgba() {
        let img = from_bgrx(&[1, 2, 3, 0, 4, 5, 6, 9], 2, 1).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [3, 2, 1, 255]);
        assert_eq!(img.get_pixel(1, 0).0, [6, 5, 4, 255]);
        assert!(from_bgrx(&[0; 7], 2, 1).is_none());
    }
}
