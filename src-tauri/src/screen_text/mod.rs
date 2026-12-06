//! Text of other applications read through the OS accessibility
//! interface instead of off the screen picture.
//!
//! A [`ScreenText`] source returns the text lines an area of the screen
//! shows, in screen pixels, as the applications under it report them
//! (Windows: UI Automation, [`uia`]). [`known_lines`] turns them into
//! OCR-like lines of a capture of that area, so the layout of a reading
//! (`layout::group_lines`) and the display stay as they are. The rest of
//! the capture, where no application reported text (pictures, games,
//! applications without accessibility), is read by OCR as before, with
//! the known lines painted over ([`mask`]) so OCR does not read them
//! again.
//!
//! Lines are checked against the capture: a line with nothing drawn
//! where its application says it is (hidden, covered, out of date) is
//! dropped, and boxes are fitted to what is drawn, so the font size of
//! a translation comes out as with OCR.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use image::{DynamicImage, Rgba, RgbaImage};

use crate::capture::rect::GlobalRect;
use crate::providers::OcrLine;

#[cfg(windows)]
mod uia;

/// One piece of text an application reports, in screen pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenLine {
    pub text: String,
    /// `[x, y, w, h]`, physical screen pixels.
    pub rect: [i32; 4],
    pub kind: LineKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    /// One line of a text (a document, an edit field).
    Line,
    /// The text of a label, which may wrap onto several lines.
    Label,
}

/// Where text on the screen comes from.
pub trait ScreenText: Send + Sync {
    /// The text `area` shows, topmost application first. Empty when no
    /// application there reports any. Windows of MoonLens itself are
    /// not read, and cover what lies under them unless they are in
    /// `see_through` (native handles of the windows the capture leaves
    /// out). `None` when the applications were not asked this time (the
    /// user is working the mouse or keyboard).
    fn read(&self, area: GlobalRect, see_through: &[isize]) -> Option<Vec<ScreenLine>>;
}

/// The source of the platform, read ahead ([`Ahead`]), managed as
/// Tauri state.
#[derive(Clone)]
pub struct Handle(pub Arc<Ahead>);

impl Handle {
    pub fn system() -> Self {
        #[cfg(windows)]
        let source: Arc<dyn ScreenText> = Arc::new(Backoff::new(uia::Automation));
        #[cfg(not(windows))]
        let source: Arc<dyn ScreenText> = Arc::new(Backoff::new(Nothing));
        Self(Arc::new(Ahead::new(source)))
    }
}

/// A source read on a thread of its own, one capture ahead.
///
/// Asking the applications takes up to half a second, and a capture
/// that waited for the answer reached OCR that much later. Instead a
/// capture starts a read and takes the answer to the one before
/// ([`Ahead::take`]): with the picture that read was started for, so
/// that only lines whose pixels stayed the same since are kept (see
/// [`still`]), as when the picture was taken again after the read.
///
/// A capture the same as the one the last read was started for starts
/// none when that read reported text, until [`Ahead::SAME_PICTURE`] has
/// passed: every request costs the application time on its UI thread,
/// and nothing on the screen there has changed. The last answer stays
/// in use meanwhile. It is asked again after that time all the same: an
/// answer can be short of the picture (a read cut by its time budget,
/// a browser still laying out the page on the first request).
pub struct Ahead {
    source: Arc<dyn ScreenText>,
    /// By area: whether a read is under way, and the last answer.
    areas: Arc<Mutex<HashMap<AreaKey, Slot>>>,
    requests: Mutex<Option<std::sync::mpsc::Sender<Request>>>,
    /// See [`Ahead::SAME_PICTURE`].
    same_picture: Duration,
}

#[derive(Default)]
struct Slot {
    reading: bool,
    /// The picture the read was started for, and the lines reported.
    answer: Option<(Arc<RgbaImage>, Vec<ScreenLine>)>,
    /// The picture the last read was started for, and when; `None` when
    /// that read did not ask the applications (the user was busy, a
    /// pause) or got no text.
    asked_for: Option<(Arc<RgbaImage>, Instant)>,
}

struct Request {
    area: GlobalRect,
    see_through: Vec<isize>,
    picture: Arc<RgbaImage>,
}

impl Ahead {
    /// Areas remembered at most; windows that moved leave theirs behind.
    const AREAS: usize = 32;
    /// How long the same picture goes without a new read.
    const SAME_PICTURE: Duration = Duration::from_secs(3);

    pub fn new(source: Arc<dyn ScreenText>) -> Self {
        Self {
            source,
            areas: Arc::default(),
            requests: Mutex::new(None),
            same_picture: Self::SAME_PICTURE,
        }
    }

    /// The text of `area` the last finished read reported, as lines of
    /// `picture` (a capture of `area`) that are drawn the same in it as
    /// in the capture that read was started for. Starts a read for
    /// `picture` unless one for `area` is under way or the last one was
    /// started for the same picture.
    pub fn take(
        &self,
        area: GlobalRect,
        see_through: &[isize],
        picture: &RgbaImage,
    ) -> Vec<OcrLine> {
        let key = (area.x, area.y, area.w, area.h);
        let answer = {
            let mut areas = self.areas.lock();
            if !areas.contains_key(&key) && areas.len() >= Self::AREAS {
                areas.retain(|_, slot| slot.reading);
            }
            let slot = areas.entry(key).or_default();
            let answer = slot.answer.clone();
            let start = !slot.reading
                && slot.asked_for.as_ref().is_none_or(|(asked, at)| {
                    asked.as_ref() != picture || at.elapsed() >= self.same_picture
                });
            let request = start.then(|| {
                let picture = Arc::new(picture.clone());
                slot.reading = true;
                slot.asked_for = Some((Arc::clone(&picture), Instant::now()));
                Request {
                    area,
                    see_through: see_through.to_vec(),
                    picture,
                }
            });
            drop(areas);
            if let Some(request) = request {
                self.request(request);
            }
            answer
        };
        let Some((before, lines)) = answer else {
            return Vec::new();
        };
        let known = known_lines(&before, (area.x, area.y), &lines);
        still(&before, picture, known)
    }

    /// The text of `area` asked for now, as lines of `picture` (a
    /// capture of `area` taken before asking): for a capture with none
    /// after it to take the answer.
    pub fn read_now(
        &self,
        area: GlobalRect,
        see_through: &[isize],
        picture: &RgbaImage,
    ) -> Vec<KnownLine> {
        let lines = self.source.read(area, see_through).unwrap_or_default();
        known_lines(picture, (area.x, area.y), &lines)
    }

    fn request(&self, request: Request) {
        let mut requests = self.requests.lock();
        let sender = requests.get_or_insert_with(|| self.start());
        if let Err(std::sync::mpsc::SendError(r)) = sender.send(request) {
            // The reading thread is gone: start another.
            *requests = Some(self.start());
            if let Some(sender) = requests.as_ref() {
                let _ = sender.send(r);
            }
        }
    }

    fn start(&self) -> std::sync::mpsc::Sender<Request> {
        let (tx, rx) = std::sync::mpsc::channel::<Request>();
        let source = Arc::clone(&self.source);
        let areas = Arc::clone(&self.areas);
        let spawned = std::thread::Builder::new()
            .name("screen-text".into())
            .spawn(move || {
                for r in rx {
                    let key = (r.area.x, r.area.y, r.area.w, r.area.h);
                    let started = Instant::now();
                    let asked = source.read(r.area, &r.see_through);
                    let not_asked = asked.is_none();
                    let lines = asked.unwrap_or_default();
                    if !lines.is_empty() {
                        tracing::debug!(
                            "window translation: {} lines reported, {} ms",
                            lines.len(),
                            started.elapsed().as_millis()
                        );
                    }
                    let mut areas = areas.lock();
                    let slot = areas.entry(key).or_default();
                    slot.reading = false;
                    if not_asked || lines.is_empty() {
                        // Ask again for the same picture next time: no
                        // answer is no reason to stop asking (a browser
                        // building its page tree on the first request,
                        // an application paused as slow). `Backoff`
                        // spaces out areas that keep reporting nothing.
                        slot.asked_for = None;
                    }
                    if !not_asked {
                        slot.answer = (!lines.is_empty()).then_some((r.picture, lines));
                    }
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("screen text: no reading thread: {e}");
        }
        tx
    }
}

/// Joins the lines of `lines[from..]` that are pieces of one row of
/// text, in reading order: a paragraph with a link or emphasis inside
/// is reported piece by piece (one per element), and the pieces of a
/// row would otherwise be read, and translated, as separate texts.
/// Pieces join when they share the row (mostly the same rows of pixels)
/// and follow each other closely, as words do; table cells or columns
/// lie further apart.
pub fn join_row_pieces(lines: &mut Vec<ScreenLine>, from: usize) {
    if from >= lines.len() {
        return;
    }
    let rest = lines.split_off(from);
    for line in rest {
        let joinable = lines.len() > from;
        if let Some(last) = lines.last_mut().filter(|_| joinable) {
            if let Some(gap) = next_on_row(last.rect, line.rect) {
                if last.kind == LineKind::Line && line.kind == LineKind::Line {
                    let spaced = last.text.ends_with(char::is_whitespace)
                        || line.text.starts_with(char::is_whitespace);
                    let narrow = |c: Option<char>| c.is_some_and(|c| !wide(c));
                    let h = last.rect[3].max(line.rect[3]) as f32;
                    if !spaced
                        && gap as f32 > WORD_GAP * h
                        && narrow(last.text.chars().last())
                        && narrow(line.text.chars().next())
                    {
                        last.text.push(' ');
                    }
                    last.text.push_str(&line.text);
                    let [x, y, w, h] = last.rect;
                    let [lx, ly, lw, lh] = line.rect;
                    let (x0, y0) = (x.min(lx), y.min(ly));
                    let (x1, y1) = ((x + w).max(lx + lw), (y + h).max(ly + lh));
                    last.rect = [x0, y0, x1 - x0, y1 - y0];
                    continue;
                }
            }
        }
        lines.push(line);
    }
}

/// Space between two pieces of a row, as a share of the row height,
/// above which they were words apart (a space not in either text).
const WORD_GAP: f32 = 0.2;
/// The most space between two pieces of one row, as a share of the row
/// height (a wide space between words; cells lie further apart).
const PIECE_GAP: f32 = 0.6;

/// The gap from `a` to `b` when `b` follows `a` on the same row.
fn next_on_row(a: [i32; 4], b: [i32; 4]) -> Option<i32> {
    let top = a[1].max(b[1]);
    let bottom = (a[1] + a[3]).min(b[1] + b[3]);
    let shared = bottom - top;
    if shared <= 0 || (shared as f32) < 0.7 * a[3].min(b[3]) as f32 {
        return None;
    }
    let gap = b[0] - (a[0] + a[2]);
    let h = a[3].max(b[3]) as f32;
    (gap >= -2 && gap as f32 <= PIECE_GAP * h).then_some(gap)
}

/// No accessibility source on this platform (yet): OCR reads everything.
pub struct Nothing;

impl ScreenText for Nothing {
    fn read(&self, _area: GlobalRect, _see_through: &[isize]) -> Option<Vec<ScreenLine>> {
        Some(Vec::new())
    }
}

/// A source that stops asking an area whose applications report no
/// text, for longer each time they report none again.
///
/// Asking takes time even when nothing comes back (a browser that does
/// not expose its page text can take the whole time budget of a read),
/// and a translation window reads its area about once a second: the
/// picture would wait that long every time. OCR reads what is not
/// asked, as when nothing is reported.
pub struct Backoff<S> {
    inner: S,
    /// By area: reads in a row that found nothing, and when to ask again.
    quiet: Mutex<HashMap<AreaKey, (u32, Instant)>>,
}

/// An area by position and size.
type AreaKey = (i32, i32, u32, u32);

impl<S> Backoff<S> {
    /// The first pause after a read that found nothing; each further one
    /// doubles it, up to [`Self::LONGEST`].
    const FIRST: Duration = Duration::from_secs(2);
    const LONGEST: Duration = Duration::from_secs(30);

    pub fn new(inner: S) -> Self {
        Self {
            inner,
            quiet: Mutex::new(HashMap::new()),
        }
    }

    fn pause(empty_reads: u32) -> Duration {
        let doubled = Self::FIRST.saturating_mul(1 << empty_reads.saturating_sub(1).min(8));
        doubled.min(Self::LONGEST)
    }
}

impl<S: ScreenText> ScreenText for Backoff<S> {
    fn read(&self, area: GlobalRect, see_through: &[isize]) -> Option<Vec<ScreenLine>> {
        let key = (area.x, area.y, area.w, area.h);
        if let Some(&(_, until)) = self.quiet.lock().get(&key) {
            if Instant::now() < until {
                return None;
            }
        }
        let lines = self.inner.read(area, see_through)?;
        let mut quiet = self.quiet.lock();
        if lines.is_empty() {
            let empty_reads = quiet.get(&key).map_or(0, |&(n, _)| n) + 1;
            quiet.insert(
                key,
                (empty_reads, Instant::now() + Self::pause(empty_reads)),
            );
        } else {
            quiet.remove(&key);
        }
        Some(lines)
    }
}

/// Applications that were slow to answer, by process: not asked until
/// a pause has passed, longer each time they are slow again.
pub struct SlowApps {
    /// Process, slow reads in a row, and when to ask again.
    apps: Vec<(u32, u32, Instant)>,
}

impl Default for SlowApps {
    fn default() -> Self {
        Self::new()
    }
}

impl SlowApps {
    const FIRST: Duration = Duration::from_secs(2);
    const LONGEST: Duration = Duration::from_secs(60);
    /// Processes remembered at most.
    const MAX: usize = 64;

    pub const fn new() -> Self {
        Self { apps: Vec::new() }
    }

    fn pause(slow_reads: u32) -> Duration {
        Self::FIRST
            .saturating_mul(1 << slow_reads.saturating_sub(1).min(8))
            .min(Self::LONGEST)
    }

    /// Whether `pid` is not to be asked at `now`.
    pub fn paused(&self, pid: u32, now: Instant) -> bool {
        self.apps
            .iter()
            .any(|&(p, _, until)| p == pid && now < until)
    }

    /// The outcome of a read of `pid`: `slow` when one of its requests
    /// took long.
    pub fn record(&mut self, pid: u32, slow: bool, now: Instant) {
        let earlier = self.apps.iter().position(|&(p, _, _)| p == pid);
        if !slow {
            if let Some(i) = earlier {
                self.apps.swap_remove(i);
            }
            return;
        }
        let reads = earlier.map_or(0, |i| self.apps[i].1) + 1;
        let entry = (pid, reads, now + Self::pause(reads));
        match earlier {
            Some(i) => self.apps[i] = entry,
            None => {
                if self.apps.len() >= Self::MAX {
                    self.apps.retain(|&(_, _, until)| now < until);
                }
                self.apps.push(entry);
            }
        }
    }
}

/// A channel this far from the background counts as drawn.
const INK_DIFF: i32 = 48;
/// Fewer drawn pixels than this: nothing is drawn there.
const MIN_INK: u32 = 3;
/// A run of drawn rows lower than this share of the tallest run is part
/// of a neighbouring row (an accent, the dot of an i).
const FRAGMENT_SHARE: f32 = 0.4;
/// A row of a wrapped label is at least this share of the label's
/// height per row.
const ROW_SHARE: f32 = 0.5;
/// Pixels a reported box may reach past the capture before it counts as
/// cut off (boxes include some padding around the text).
const EDGE_SLACK: i32 = 2;
/// Narrowest widths of a character, as a share of the drawn row height
/// (condensed fonts, thin letters): below these a reported text cannot
/// be what is drawn.
const MIN_NARROW_WIDTH: f32 = 0.3;
const MIN_WIDE_WIDTH: f32 = 0.7;
const MIN_SPACE_WIDTH: f32 = 0.15;
/// Known text painted over a little wider than its box (anti-aliasing).
const MASK_PAD: u32 = 2;
/// An OCR line that overlaps known text by this share of its own area
/// is that text read again.
const OVERLAP_SHARE: f32 = 0.3;

/// A line of [`known_lines`].
#[derive(Debug, Clone)]
pub struct KnownLine {
    /// The text with its box fitted to the drawn pixels.
    pub line: OcrLine,
    /// The rect its application reported, in `img` pixels: where text
    /// added after the capture would be drawn (see [`still`]).
    pub reported: [u32; 4],
}

/// `lines` (screen pixels) as OCR lines of `img`, a capture whose top
/// left corner lies at `origin` on the screen. Lines with nothing drawn
/// in the capture are dropped, boxes are fitted to the drawn pixels,
/// and a label drawn on several rows is split at its line breaks (one
/// without a break per row is left to OCR).
pub fn known_lines(img: &RgbaImage, origin: (i32, i32), lines: &[ScreenLine]) -> Vec<KnownLine> {
    let mut out = Vec::new();
    for line in lines {
        let text = line.text.trim();
        if text.is_empty() {
            continue;
        }
        let [x, y, w, h] = line.rect;
        let reported = [x - origin.0, y - origin.1, w, h];
        let Some(rect) = clip(img, reported) else {
            continue;
        };
        // Cut by the capture edge: the text reported is more than the
        // capture shows. Left to OCR.
        if cut_off(reported, rect) {
            continue;
        }
        let bg = background(img, rect);
        let Some(ink) = fit(img, rect, bg) else {
            continue;
        };
        let rows = match line.kind {
            LineKind::Line => vec![ink],
            LineKind::Label => rows(img, ink, bg),
        };
        // More text than the drawn rows can hold: the application cut it
        // (an ellipsis, a narrow column) and reports the whole of it.
        if !fits(text, &rows) {
            continue;
        }
        let texts = match rows.len() {
            1 => vec![text.to_string()],
            // Which part of a wrapped text lies on which row is known
            // only from explicit line breaks; otherwise OCR reads it.
            n => match explicit_lines(text, n) {
                Some(lines) => lines,
                None => continue,
            },
        };
        for (row, text) in rows.into_iter().zip(texts) {
            if text.trim().is_empty() {
                continue;
            }
            out.push(KnownLine {
                line: OcrLine {
                    text: text.trim().to_string(),
                    bbox: row.map(|v| v as f32),
                    confidence: 1.0,
                },
                reported: rect,
            });
        }
    }
    out
}

/// The known lines whose pixels are the same in `before` and `after`,
/// two captures of one place: the text of a line that changed between
/// them may be newer than `before`. The whole reported rect is compared,
/// not only the drawn box: text added after `before` lies beyond it.
/// Captures of different sizes keep none.
pub fn still(before: &RgbaImage, after: &RgbaImage, known: Vec<KnownLine>) -> Vec<OcrLine> {
    if before.dimensions() != after.dimensions() {
        return Vec::new();
    }
    known
        .into_iter()
        .filter(|k| {
            let [x, y, w, h] = k.reported.map(|v| v as i32);
            let Some(r) = clip(before, [x, y, w, h]) else {
                return false;
            };
            (r[1]..r[1] + r[3]).all(|py| {
                (r[0]..r[0] + r[2]).all(|px| before.get_pixel(px, py) == after.get_pixel(px, py))
            })
        })
        .map(|k| k.line)
        .collect()
}

/// `img` with the known lines painted over in their background colour.
pub fn mask(img: &DynamicImage, known: &[OcrLine]) -> DynamicImage {
    let mut rgba = img.to_rgba8();
    for line in known {
        let [x, y, w, h] = line.bbox;
        let padded = [
            x as i32 - MASK_PAD as i32,
            y as i32 - MASK_PAD as i32,
            w as i32 + 2 * MASK_PAD as i32,
            h as i32 + 2 * MASK_PAD as i32,
        ];
        let Some(r) = clip(&rgba, padded) else {
            continue;
        };
        let bg = background(&rgba, r);
        for py in r[1]..r[1] + r[3] {
            for px in r[0]..r[0] + r[2] {
                rgba.put_pixel(px, py, Rgba([bg[0], bg[1], bg[2], 255]));
            }
        }
    }
    DynamicImage::ImageRgba8(rgba)
}

/// The OCR lines that are not known text read again.
pub fn outside(ocr: Vec<OcrLine>, known: &[OcrLine]) -> Vec<OcrLine> {
    ocr.into_iter()
        .filter(|o| {
            let area = o.bbox[2] * o.bbox[3];
            area <= 0.0
                || !known
                    .iter()
                    .any(|k| overlap(o.bbox, k.bbox) >= OVERLAP_SHARE * area)
        })
        .collect()
}

/// Known and OCR lines of one capture, top to bottom.
pub fn merge(known: &[OcrLine], ocr: Vec<OcrLine>) -> Vec<OcrLine> {
    let mut all: Vec<OcrLine> = known.iter().cloned().chain(ocr).collect();
    all.sort_by(|a, b| {
        a.bbox[1]
            .total_cmp(&b.bbox[1])
            .then(a.bbox[0].total_cmp(&b.bbox[0]))
    });
    all
}

fn overlap(a: [f32; 4], b: [f32; 4]) -> f32 {
    let w = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let h = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    w.max(0.0) * h.max(0.0)
}

/// Whether `text` can be drawn in `rows`: its narrowest plausible width
/// ([`MIN_NARROW_WIDTH`], [`MIN_WIDE_WIDTH`] of the row height per
/// character) is within the rows' total width.
fn fits(text: &str, rows: &[[u32; 4]]) -> bool {
    let mut heights: Vec<u32> = rows.iter().map(|r| r[3]).collect();
    heights.sort_unstable();
    let height = heights.get(heights.len() / 2).copied().unwrap_or(0) as f32;
    let width: f32 = rows.iter().map(|r| r[2] as f32).sum();
    let needed: f32 = text
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            ' ' => MIN_SPACE_WIDTH,
            c if wide(c) => MIN_WIDE_WIDTH,
            _ => MIN_NARROW_WIDTH,
        })
        .sum::<f32>()
        * height;
    needed <= width
}

/// Characters set about a full em wide (CJK, kana, full-width forms).
fn wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6)
}

/// Whether clipping `reported` to the picture (giving `kept`) took
/// more than [`EDGE_SLACK`] pixels off any side.
fn cut_off(reported: [i32; 4], kept: [u32; 4]) -> bool {
    let [x, y, w, h] = reported;
    let [kx, ky, kw, kh] = kept.map(|v| v as i32);
    kx - x > EDGE_SLACK
        || ky - y > EDGE_SLACK
        || (x + w) - (kx + kw) > EDGE_SLACK
        || (y + h) - (ky + kh) > EDGE_SLACK
}

/// `[x, y, w, h]` cut to the picture. `None` when nothing is left.
fn clip(img: &RgbaImage, [x, y, w, h]: [i32; 4]) -> Option<[u32; 4]> {
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x.saturating_add(w)).min(img.width() as i32);
    let y1 = (y.saturating_add(h)).min(img.height() as i32);
    (x1 > x0 && y1 > y0).then(|| [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32])
}

/// The colour around `r`: per channel, the median of the ring of pixels
/// just outside it (its own edge where the picture ends).
fn background(img: &RgbaImage, r: [u32; 4]) -> [u8; 3] {
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    let [x, y, w, h] = r.map(i64::from);
    let mut ring: Vec<[u8; 3]> = Vec::new();
    let mut take = |px: i64, py: i64| {
        let px = px.clamp(0, iw - 1) as u32;
        let py = py.clamp(0, ih - 1) as u32;
        let p = img.get_pixel(px, py).0;
        ring.push([p[0], p[1], p[2]]);
    };
    for px in x - 1..=x + w {
        take(px, y - 1);
        take(px, y + h);
    }
    for py in y..y + h {
        take(x - 1, py);
        take(x + w, py);
    }
    let mut out = [0u8; 3];
    for (c, slot) in out.iter_mut().enumerate() {
        let mut v: Vec<u8> = ring.iter().map(|p| p[c]).collect();
        v.sort_unstable();
        *slot = v[v.len() / 2];
    }
    out
}

fn is_ink(p: &Rgba<u8>, bg: [u8; 3]) -> bool {
    (0..3).any(|c| (p.0[c] as i32 - bg[c] as i32).abs() > INK_DIFF)
}

/// The box of the drawn pixels inside `r`. `None` when nothing is drawn.
fn fit(img: &RgbaImage, r: [u32; 4], bg: [u8; 3]) -> Option<[u32; 4]> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    let mut count = 0;
    for py in r[1]..r[1] + r[3] {
        for px in r[0]..r[0] + r[2] {
            if is_ink(img.get_pixel(px, py), bg) {
                count += 1;
                x0 = x0.min(px);
                x1 = x1.max(px);
                y0 = y0.min(py);
                y1 = y1.max(py);
            }
        }
    }
    (count >= MIN_INK).then(|| [x0, y0, x1 - x0 + 1, y1 - y0 + 1])
}

/// The rows of text inside `r` (fitted to the drawn pixels), top to
/// bottom, each fitted to its own pixels.
fn rows(img: &RgbaImage, r: [u32; 4], bg: [u8; 3]) -> Vec<[u32; 4]> {
    // Runs of rows with something drawn.
    let mut runs: Vec<(u32, u32)> = Vec::new();
    let mut start = None;
    for py in r[1]..r[1] + r[3] {
        let drawn = (r[0]..r[0] + r[2]).any(|px| is_ink(img.get_pixel(px, py), bg));
        match (drawn, start) {
            (true, None) => start = Some(py),
            (false, Some(s)) => {
                runs.push((s, py));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        runs.push((s, r[1] + r[3]));
    }
    let tallest = runs.iter().map(|(a, b)| b - a).max().unwrap_or(0);
    // Fragments join the nearer neighbour.
    let mut i = 0;
    while runs.len() > 1 && i < runs.len() {
        let (a, b) = runs[i];
        if ((b - a) as f32) >= FRAGMENT_SHARE * tallest as f32 {
            i += 1;
            continue;
        }
        let above = (i > 0).then(|| a - runs[i - 1].1);
        let below = runs.get(i + 1).map(|n| n.0 - b);
        let up = match (above, below) {
            (Some(u), Some(d)) => u <= d,
            (Some(_), None) => true,
            _ => false,
        };
        if up {
            runs[i - 1].1 = b;
        } else {
            runs[i + 1].0 = a;
        }
        runs.remove(i);
    }
    // Rows of a wrapped text each take a good part of the box; strokes
    // of one row of glyphs (the two of 二) take a small one.
    let share = r[3] as f32 / runs.len().max(1) as f32;
    if runs.len() < 2
        || runs
            .iter()
            .any(|(a, b)| ((b - a) as f32) < ROW_SHARE * share)
    {
        return vec![r];
    }
    runs.into_iter()
        .filter_map(|(a, b)| fit(img, [r[0], a, r[2], b - a], bg))
        .collect()
}

/// The lines of `text` when it has exactly `rows` non-empty ones.
fn explicit_lines(text: &str, rows: usize) -> Option<Vec<String>> {
    let lines: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
    (lines.len() == rows).then_some(lines)
}

#[cfg(test)]
mod tests;
