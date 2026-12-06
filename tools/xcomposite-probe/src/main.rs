//! XComposite capture probe.
//!
//! Creates a red window and a magenta window over it ("translation
//! window"), redirects the root's children (automatic), and puts the
//! region together from the windows' own pixmaps, bottom to top, the
//! magenta one left out (Render `Over` onto a pixmap, one GetImage).
//! A second connection reads the root at the same time, as `x11grab`
//! does: every frame must still show the magenta window.
//!
//! Prints one `RESULT` line per case.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use x11rb::connection::Connection;
use x11rb::protocol::composite::{ConnectionExt as _, Redirect};
use x11rb::protocol::render::{ConnectionExt as _, CreatePictureAux, PictOp, Pictformat};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

const RED: u32 = 0xff0000;
const MAGENTA: u32 = 0xff00ff;

struct Region {
    x: i16,
    y: i16,
    w: u16,
    h: u16,
}

fn make_window(
    c: &RustConnection,
    screen: &Screen,
    colour: u32,
    (x, y, w, h): (i16, i16, u16, u16),
    override_redirect: bool,
) -> Result<Window> {
    let win = c.generate_id()?;
    c.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        win,
        screen.root,
        x,
        y,
        w,
        h,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new()
            .background_pixel(colour)
            .override_redirect(u32::from(override_redirect)),
    )?;
    c.map_window(win)?;
    c.configure_window(win, &ConfigureWindowAux::new().x(x as i32).y(y as i32).stack_mode(StackMode::ABOVE))?;
    c.flush()?;
    Ok(win)
}

/// The child of the root that holds `win` (its frame under a
/// reparenting window manager, or `win` itself).
fn top_level(c: &RustConnection, root: Window, mut win: Window) -> Result<Window> {
    loop {
        let tree = c.query_tree(win)?.reply()?;
        if tree.parent == root || tree.parent == 0 {
            return Ok(win);
        }
        win = tree.parent;
    }
}

struct Formats {
    by_visual: Vec<(Visualid, Pictformat)>,
    argb: Vec<Pictformat>,
}

fn formats(c: &RustConnection) -> Result<Formats> {
    let reply = c.render_query_pict_formats()?.reply()?;
    let mut by_visual = Vec::new();
    for s in &reply.screens {
        for d in &s.depths {
            for v in &d.visuals {
                by_visual.push((v.visual, v.format));
            }
        }
    }
    let argb = reply
        .formats
        .iter()
        .filter(|f| f.depth == 32 && f.direct.alpha_mask != 0)
        .map(|f| f.id)
        .collect();
    Ok(Formats { by_visual, argb })
}

/// The region from the root's children bottom to top, `leave_out`
/// (top-level windows) skipped. Returns BGRX bytes.
fn compose(
    c: &RustConnection,
    screen: &Screen,
    fmts: &Formats,
    region: &Region,
    leave_out: &[Window],
) -> Result<Vec<u8>> {
    let root = screen.root;
    let root_format = fmts
        .by_visual
        .iter()
        .find(|(v, _)| *v == screen.root_visual)
        .map(|(_, f)| *f)
        .context("root format")?;
    let target = c.generate_id()?;
    c.create_pixmap(screen.root_depth, target, root, region.w, region.h)?;
    let target_pic = c.generate_id()?;
    c.render_create_picture(target_pic, target, root_format, &CreatePictureAux::new())?;
    // The desktop: the root's own content, its children clipped away.
    let root_pic = c.generate_id()?;
    c.render_create_picture(
        root_pic,
        root,
        root_format,
        &CreatePictureAux::new().subwindowmode(SubwindowMode::CLIP_BY_CHILDREN),
    )?;
    c.render_composite(PictOp::SRC, root_pic, 0u32, target_pic, region.x, region.y, 0, 0, 0, 0, region.w, region.h)?;
    c.render_free_picture(root_pic)?;

    let tree = c.query_tree(root)?.reply()?;
    let mut cookies = Vec::new();
    for &child in &tree.children {
        if leave_out.contains(&child) {
            continue;
        }
        cookies.push((child, c.get_window_attributes(child)?, c.get_geometry(child)?));
    }
    for (child, attrs, geo) in cookies {
        let (Ok(attrs), Ok(geo)) = (attrs.reply(), geo.reply()) else { continue };
        if attrs.map_state != MapState::VIEWABLE || attrs.class != WindowClass::INPUT_OUTPUT {
            continue;
        }
        let (wx, wy) = (geo.x as i32, geo.y as i32);
        let (ww, wh) = (geo.width as i32 + 2 * geo.border_width as i32, geo.height as i32 + 2 * geo.border_width as i32);
        let (rx, ry, rw, rh) = (region.x as i32, region.y as i32, region.w as i32, region.h as i32);
        if wx >= rx + rw || wy >= ry + rh || wx + ww <= rx || wy + wh <= ry {
            continue;
        }
        let Some(format) = fmts.by_visual.iter().find(|(v, _)| *v == attrs.visual).map(|(_, f)| *f) else {
            continue;
        };
        let pixmap = c.generate_id()?;
        if c.composite_name_window_pixmap(child, pixmap)?.check().is_err() {
            continue;
        }
        let pic = c.generate_id()?;
        c.render_create_picture(pic, pixmap, format, &CreatePictureAux::new())?;
        let op = if fmts.argb.contains(&format) { PictOp::OVER } else { PictOp::SRC };
        c.render_composite(op, pic, 0u32, target_pic, 0, 0, 0, 0, (wx - rx) as i16, (wy - ry) as i16, ww as u16, wh as u16)?;
        c.render_free_picture(pic)?;
        c.free_pixmap(pixmap)?;
    }
    let image = c
        .get_image(ImageFormat::Z_PIXMAP, target, 0, 0, region.w, region.h, !0)?
        .reply()?;
    c.render_free_picture(target_pic)?;
    c.free_pixmap(target)?;
    Ok(image.data)
}

fn share(data: &[u8], colour: u32) -> f64 {
    let (r, g, b) = ((colour >> 16) as u8, (colour >> 8) as u8, colour as u8);
    let px = data.chunks_exact(4);
    let n = px.len().max(1);
    let hits = data
        .chunks_exact(4)
        .filter(|p| p[2].abs_diff(r) < 40 && p[1].abs_diff(g) < 40 && p[0].abs_diff(b) < 40)
        .count();
    hits as f64 / n as f64
}

fn main() -> Result<()> {
    let case = std::env::args().nth(1).unwrap_or_else(|| "bare".into());
    let rounds: usize = std::env::args().nth(2).and_then(|v| v.parse().ok()).unwrap_or(200);
    let (c, n) = x11rb::connect(None)?;
    let screen = c.setup().roots[n].clone();
    let cv = c.composite_query_version(0, 4)?.reply()?;
    let rv = c.render_query_version(0, 11)?.reply()?;
    println!("composite {}.{} render {}.{} screen {}x{}", cv.major_version, cv.minor_version, rv.major_version, rv.minor_version, screen.width_in_pixels, screen.height_in_pixels);
    let wm = case != "bare";
    let red = make_window(&c, &screen, RED, (100, 100, 800, 600), !wm)?;
    let lens = make_window(&c, &screen, MAGENTA, (300, 250, 400, 300), !wm)?;
    std::thread::sleep(Duration::from_millis(800));
    let _ = red;

    // Automatic redirection of every top-level window: the server keeps
    // painting the screen; each window also gets its own pixmap.
    c.composite_redirect_subwindows(screen.root, Redirect::AUTOMATIC)?.check().ok();
    c.flush()?;
    std::thread::sleep(Duration::from_millis(500));

    let fmts = formats(&c)?;
    let lens_top = top_level(&c, screen.root, lens)?;
    let geo = c.get_geometry(lens_top)?.reply()?;
    println!("lens top-level {lens_top:#x} (window {lens:#x}) at {},{} {}x{}", geo.x, geo.y, geo.width, geo.height);
    let small = Region { x: geo.x + 20, y: geo.y + 20, w: geo.width - 40, h: geo.height - 40 };

    // Recorder: reads the root (x11grab) continuously on its own connection.
    let stop = Arc::new(AtomicBool::new(false));
    let (frames, missing) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let recorder = {
        let (stop, frames, missing) = (stop.clone(), frames.clone(), missing.clone());
        let (x, y, w, h) = (small.x, small.y, small.w, small.h);
        std::thread::spawn(move || -> Result<()> {
            let (rc, rn) = x11rb::connect(None)?;
            let root = rc.setup().roots[rn].root;
            while !stop.load(Ordering::Relaxed) {
                let img = rc.get_image(ImageFormat::Z_PIXMAP, root, x, y, w, h, !0)?.reply()?;
                frames.fetch_add(1, Ordering::Relaxed);
                if share(&img.data, MAGENTA) < 0.9 {
                    missing.fetch_add(1, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(16));
            }
            Ok(())
        })
    };

    let mut worst_magenta = 0.0_f64;
    let mut worst_red = 1.0_f64;
    let mut times = Vec::new();
    for _ in 0..rounds {
        let t = Instant::now();
        let data = compose(&c, &screen, &fmts, &small, &[lens_top])?;
        times.push(t.elapsed());
        worst_magenta = worst_magenta.max(share(&data, MAGENTA));
        worst_red = worst_red.min(share(&data, RED));
    }
    let full = Region { x: 0, y: 0, w: screen.width_in_pixels, h: screen.height_in_pixels };
    let mut full_times = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        compose(&c, &screen, &fmts, &full, &[lens_top])?;
        full_times.push(t.elapsed());
    }
    // Plain root grab of the same size, for comparison.
    let mut plain = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        c.get_image(ImageFormat::Z_PIXMAP, screen.root, small.x, small.y, small.w, small.h, !0)?.reply()?;
        plain.push(t.elapsed());
    }
    // Fidelity: away from the lens the picture must equal the screen
    // (window frames, desktop, edges of windows).
    let edge = Region { x: 40, y: 40, w: 300, h: 200 };
    let own = compose(&c, &screen, &fmts, &edge, &[lens_top])?;
    let root_img = c.get_image(ImageFormat::Z_PIXMAP, screen.root, edge.x, edge.y, edge.w, edge.h, !0)?.reply()?;
    let same = own
        .chunks_exact(4)
        .zip(root_img.data.chunks_exact(4))
        .filter(|(a, b)| a[..3] == b[..3])
        .count() as f64
        / (edge.w as f64 * edge.h as f64);
    println!("fidelity (own vs screen, no lens in region): {same:.4}");
    stop.store(true, Ordering::Relaxed);
    recorder.join().unwrap()?;
    let med = |v: &mut Vec<Duration>| {
        v.sort();
        (v[v.len() / 2].as_secs_f64() * 1e3, v[v.len() - 1].as_secs_f64() * 1e3)
    };
    let (sm, sx) = med(&mut times);
    let (fm, fx) = med(&mut full_times);
    let (pm, _) = med(&mut plain);
    println!(
        "RESULT case={case} rounds={rounds} own_magenta_max={worst_magenta:.3} own_red_min={worst_red:.3} recorder_frames={} recorder_missing={} region_ms_median={sm:.2} region_ms_max={sx:.2} full_ms_median={fm:.2} full_ms_max={fx:.2} plain_ms_median={pm:.2}",
        frames.load(Ordering::Relaxed),
        missing.load(Ordering::Relaxed)
    );
    if worst_magenta > 0.01 || worst_red < 0.9 || missing.load(Ordering::Relaxed) > 0 {
        bail!("case {case} failed");
    }
    Ok(())
}
