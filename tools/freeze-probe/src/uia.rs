//! [`ScreenText`] of Windows: UI Automation.
//!
//! The top-level windows over the area are taken in z-order (topmost
//! first); MoonLens's own are not read but cover what lies under them,
//! unless the capture leaves them out. Of each, one cached snapshot of the
//! control view is fetched in one call ([`IUIAutomationElement::BuildUpdatedCache`]);
//! an element with the text pattern gives the lines it shows
//! (`GetVisibleRanges`, one range per line), a label without one its
//! name. Text under a window that lies above it is dropped. A window
//! that covers the whole area ends the walk.
//!
//! Calls into other processes are bounded: short connection and
//! transaction timeouts, and a time budget for the whole read. What is
//! not read in time is left to OCR.
//!
//! An application answers these calls on the thread that handles its
//! input (Chromium-based browsers among them): while it builds one
//! answer, it cannot react to the mouse. So the tree is fetched one
//! level at a time ([`IUIAutomationElement::BuildUpdatedCache`] of an
//! element and its children), only down the branches that reach into
//! the area, never the whole window in one call. Even short calls
//! delay input that arrives while one is being answered, so nothing is
//! asked while the user works the mouse or keyboard: a read starts only
//! after [`QUIET`] without input (and without a button held) and stops
//! at the next input, the rest then left to OCR.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use windows::core::{Interface, BOOL};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, SAFEARRAY,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
    VK_XBUTTON1, VK_XBUTTON2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowLongW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE,
    WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

use crate::{GlobalRect, LineKind, ScreenLine, ScreenText};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Variant B: fewer cross-process calls per line.
pub static LEAN: AtomicBool = AtomicBool::new(false);
/// Reads skipped because the user counted as busy.
pub static BUSY_SKIPS: AtomicU64 = AtomicU64::new(0);
/// 0: as MoonLens (tree walk, offscreen filter), 1: tree walk without
/// the offscreen filter, 2: text pattern of the document under the
/// area's center (ElementFromPoint), no tree walk.
pub static WALK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// Durations (ms) of single cross-process requests.
pub static CALLS: std::sync::Mutex<Vec<(&'static str, f64)>> = std::sync::Mutex::new(Vec::new());

fn timed<T>(label: &'static str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let out = f();
    CALLS.lock().unwrap().push((label, t.elapsed().as_secs_f64() * 1000.0));
    out
}

/// The whole read, all windows together.
const BUDGET: Duration = Duration::from_millis(400);
/// UI Automation timeouts per call into another process.
const CONNECTION_TIMEOUT_MS: u32 = 300;
const TRANSACTION_TIMEOUT_MS: u32 = 300;
/// Lines taken from one text range at most (a long document scrolled
/// into view reports only its visible part; this guards against one
/// that does not).
const MAX_LINES_PER_RANGE: usize = 400;
/// Pixels a reported box may reach past the window it belongs to, or
/// under a window above, before it counts as partly covered (boxes
/// include some padding around the text).
const EDGE_SLACK: i32 = 2;
/// Time without user input before applications are asked for text.
const QUIET: Duration = Duration::from_millis(1000);
/// Characters of one line at most.
const MAX_LINE_CHARS: i32 = 2000;

pub struct Automation;

impl ScreenText for Automation {
    fn read(&self, area: GlobalRect, see_through: &[isize]) -> Option<Vec<ScreenLine>> {
        if user_busy() {
            BUSY_SKIPS.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        DOC.with(|d| d.borrow_mut().clear());
        let deadline = Instant::now() + std::env::var("BUDGET_MS").ok().and_then(|v| v.parse().ok()).map_or(BUDGET, Duration::from_millis);
        let read = with_client(|client| read_area(client, area, see_through, deadline));
        Some(match read {
            Some(Ok(lines)) => lines,
            Some(Err(e)) => {
                eprintln!("screen text: {e}");
                Vec::new()
            }
            None => Vec::new(),
        })
    }
}

thread_local! {
    /// Variant 4: text patterns of the documents being walked.
    static DOC: RefCell<Vec<IUIAutomationTextPattern>> = const { RefCell::new(Vec::new()) };
    static CLIENT: RefCell<Option<IUIAutomation>> = const { RefCell::new(None) };
}

/// Run `f` with this thread's UI Automation client (created once per
/// thread, in the multithreaded apartment).
fn with_client<R>(f: impl FnOnce(&IUIAutomation) -> R) -> Option<R> {
    CLIENT.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            // SAFETY: COM initialisation of this thread (a second call
            // returns S_FALSE or a mode error, both harmless here), then
            // the documented creation of the UI Automation client with
            // timeouts (`CUIAutomation8`, Windows 8 and later) and its
            // plain setters. Without timeouts an unresponsive application
            // could hold the reading: no client then, OCR reads it all.
            let client: windows::core::Result<IUIAutomation> = unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                CoCreateInstance::<_, IUIAutomation2>(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                    .and_then(|c| {
                        c.SetConnectionTimeout(timeout_ms(CONNECTION_TIMEOUT_MS))?;
                        c.SetTransactionTimeout(timeout_ms(TRANSACTION_TIMEOUT_MS))?;
                        c.cast::<IUIAutomation>()
                    })
            };
            match client {
                Ok(c) => *slot = Some(c),
                Err(e) => {
                    eprintln!("UI Automation unavailable: {e}");
                    return None;
                }
            }
        }
        slot.as_ref().map(f)
    })
}

#[derive(Clone, Copy)]
struct Rect {
    l: i32,
    t: i32,
    r: i32,
    b: i32,
}

impl Rect {
    fn of(r: RECT) -> Self {
        Self {
            l: r.left,
            t: r.top,
            r: r.right,
            b: r.bottom,
        }
    }
    fn of_area(a: GlobalRect) -> Self {
        Self {
            l: a.x,
            t: a.y,
            r: a.x + a.w as i32,
            b: a.y + a.h as i32,
        }
    }
    fn empty(&self) -> bool {
        self.r <= self.l || self.b <= self.t
    }
    fn intersects(&self, o: &Rect) -> bool {
        self.l < o.r && o.l < self.r && self.t < o.b && o.t < self.b
    }
    fn contains(&self, o: &Rect) -> bool {
        self.l <= o.l && self.t <= o.t && self.r >= o.r && self.b >= o.b
    }
    /// `by` pixels smaller on every side (never inverted).
    fn shrunk(&self, by: i32) -> Self {
        let bx = by.min((self.r - self.l) / 2);
        let byy = by.min((self.b - self.t) / 2);
        Self {
            l: self.l + bx,
            t: self.t + byy,
            r: self.r - bx,
            b: self.b - byy,
        }
    }
    fn xywh(&self) -> [i32; 4] {
        [self.l, self.t, self.r - self.l, self.b - self.t]
    }
}

/// A window over the area.
struct Over {
    hwnd: HWND,
    frame: Rect,
    /// A window of MoonLens itself (in the picture unless the capture
    /// leaves it out) or a click-through overlay: covers what lies under
    /// it, never read.
    cover_only: bool,
}

/// Visible top-level windows over `area`, topmost first, with their
/// frames as drawn. `see_through`: windows the capture leaves out.
fn windows_over(area: Rect, see_through: &[isize]) -> Vec<Over> {
    struct Walk<'a> {
        own: u32,
        area: Rect,
        see_through: &'a [isize],
        found: Vec<Over>,
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the `Walk` passed to `EnumWindows` below,
        // alive for the whole enumeration.
        let walk = unsafe { &mut *(data.0 as *mut Walk) };
        // SAFETY: window queries on a handle the enumeration hands over.
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return true.into();
            }
            if walk.see_through.contains(&(hwnd.0 as isize)) {
                return true.into();
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            // Click-through overlays (layered and transparent) may draw
            // over what lies under them anywhere: covers only, not read.
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let overlay = ex & (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0)
                == (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0);
            let mut cloaked = 0u32;
            let got = DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&raw mut cloaked).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            if got.is_ok() && cloaked != 0 {
                return true.into();
            }
            let mut r = RECT::default();
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut r).cast(),
                std::mem::size_of::<RECT>() as u32,
            )
            .is_err()
            {
                return true.into();
            }
            let r = Rect::of(r);
            if !r.empty() && r.intersects(&walk.area) {
                walk.found.push(Over {
                    hwnd,
                    frame: r,
                    cover_only: pid == walk.own || overlay,
                });
            }
        }
        true.into()
    }
    let mut walk = Walk {
        own: std::process::id(),
        area,
        see_through,
        found: Vec::new(),
    };
    // SAFETY: the callback only dereferences `walk`, which outlives the
    // call.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut walk as isize));
    }
    walk.found
}

fn read_area(
    client: &IUIAutomation,
    area: GlobalRect,
    see_through: &[isize],
    deadline: Instant,
) -> windows::core::Result<Vec<ScreenLine>> {
    let area = Rect::of_area(area);
    if WALK.load(Ordering::Relaxed) == 2 {
        return read_document(client, area, deadline);
    }
    let cache = cache_request(client)?;
    let mut out: Vec<ScreenLine> = Vec::new();
    // Frames of the windows above the one being read.
    let mut above: Vec<Rect> = Vec::new();
    for Over {
        hwnd,
        frame,
        cover_only,
    } in windows_over(area, see_through)
    {
        if Instant::now() >= deadline || user_busy() {
            break;
        }
        if cover_only {
            // Covers what lies under it; OCR reads it.
            if frame.contains(&area) {
                break;
            }
            above.push(frame);
            continue;
        }
        // SAFETY: COM calls on a live client; a stale handle fails.
        let root = unsafe {
            timed("ElementFromHandle", || client.ElementFromHandle(hwnd))
                .and_then(|e| timed("BuildUpdatedCache", || e.BuildUpdatedCache(&cache)))
        };
        if let Ok(root) = root {
            let mut lines = Vec::new();
            collect(&root, &cache, area, deadline, &mut lines);
            out.extend(lines.into_iter().filter(|l| {
                let r = Rect {
                    l: l.rect[0],
                    t: l.rect[1],
                    r: l.rect[0] + l.rect[2],
                    b: l.rect[1] + l.rect[3],
                };
                // Partly covered (by a window above, or cut by its own
                // frame): the text reported is more than is visible.
                // Left to OCR.
                frame.contains(&r.shrunk(EDGE_SLACK))
                    && !above.iter().any(|a| a.intersects(&r.shrunk(EDGE_SLACK)))
            }));
        }
        if frame.contains(&area) {
            break;
        }
        above.push(frame);
    }
    Ok(out)
}

fn cache_request(client: &IUIAutomation) -> windows::core::Result<IUIAutomationCacheRequest> {
    // SAFETY: COM calls on a live client with valid arguments.
    unsafe {
        let cache = client.CreateCacheRequest()?;
        for p in [
            UIA_NamePropertyId,
            UIA_BoundingRectanglePropertyId,
            UIA_ControlTypePropertyId,
            UIA_IsOffscreenPropertyId,
            UIA_IsPasswordPropertyId,
            UIA_IsTextPatternAvailablePropertyId,
        ] {
            cache.AddProperty(p)?;
        }
        // One level per call (see the module comment).
        cache.SetTreeScope(TreeScope(TreeScope_Element.0 | TreeScope_Children.0))?;
        let onscreen =
            client.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
        let filter = if WALK.load(Ordering::Relaxed) == 1 {
            client.ControlViewCondition()?
        } else {
            client.CreateAndCondition(&client.ControlViewCondition()?, &onscreen)?
        };
        cache.SetTreeFilter(&filter)?;
        Ok(cache)
    }
}

/// Control types whose name is the text they show.
fn shows_its_name(t: UIA_CONTROLTYPE_ID) -> bool {
    [
        UIA_TextControlTypeId,
        UIA_HyperlinkControlTypeId,
        UIA_MenuItemControlTypeId,
        UIA_TabItemControlTypeId,
        UIA_ListItemControlTypeId,
        UIA_TreeItemControlTypeId,
        UIA_DataItemControlTypeId,
        UIA_HeaderItemControlTypeId,
    ]
    .contains(&t)
}

/// The user works the mouse or keyboard: input within [`QUIET`], or a
/// mouse button held (a drag or a click in progress, maybe on the
/// window being read). Unknown counts as busy.
fn user_busy() -> bool {
    let held = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2]
        .into_iter()
        // SAFETY: plain query of the asynchronous key state.
        .any(|k| unsafe { GetAsyncKeyState(i32::from(k.0)) } as u16 & 0x8000 != 0);
    if held {
        return true;
    }
    let mut last = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `last` is a valid, sized LASTINPUTINFO.
    if !unsafe { GetLastInputInfo(&mut last) }.as_bool() {
        return true;
    }
    // SAFETY: plain query of the tick counter.
    let now = unsafe { GetTickCount() };
    // Both wrap after 49.7 days; the difference does not.
    u128::from(now.wrapping_sub(last.dwTime)) < QUIET.as_millis()
}

/// Text of `el` (itself and its children cached with `cache`) and of
/// its descendants inside `area`, fetched level by level.
fn collect(
    el: &IUIAutomationElement,
    cache: &IUIAutomationCacheRequest,
    area: Rect,
    deadline: Instant,
    out: &mut Vec<ScreenLine>,
) {
    if Instant::now() >= deadline || user_busy() {
        return;
    }
    // SAFETY: cached property reads of a cached element.
    let (rect, kind, password, text_pattern) = unsafe {
        (
            el.CachedBoundingRectangle().map(Rect::of),
            el.CachedControlType(),
            el.CachedIsPassword().map(|b| b.as_bool()).unwrap_or(false),
            el.GetCachedPropertyValue(UIA_IsTextPatternAvailablePropertyId)
                .ok()
                .and_then(|v| bool::try_from(&v).ok())
                .unwrap_or(false),
        )
    };
    let Ok(rect) = rect else { return };
    // An element without a box (a container) may still hold children.
    if !rect.empty() && !rect.intersects(&area) {
        return;
    }
    if password {
        return;
    }
    let walk = WALK.load(Ordering::Relaxed);
    // SAFETY: cached tree of a cached element.
    let children = unsafe { el.GetCachedChildren() }.ok();
    // SAFETY: plain reads of a live element array.
    let count = children
        .as_ref()
        .and_then(|c| unsafe { c.Length() }.ok())
        .unwrap_or(0);
    // Variant 5: a text-pattern element whose children show text
    // (text, groups, links...) is walked like variant 4; one whose
    // children are only controls (scroll bars, buttons) is an edit
    // field: its own visible ranges.
    let content_children = count > 0
        && children.as_ref().is_some_and(|c| {
            (0..count).any(|i| unsafe {
                c.GetElement(i)
                    .and_then(|e| e.CachedControlType())
                    .is_ok_and(|t| {
                        [
                            UIA_TextControlTypeId,
                            UIA_GroupControlTypeId,
                            UIA_HyperlinkControlTypeId,
                            UIA_ListControlTypeId,
                            UIA_ListItemControlTypeId,
                            UIA_TableControlTypeId,
                            UIA_DocumentControlTypeId,
                            UIA_CustomControlTypeId,
                        ]
                        .contains(&t)
                    })
            })
        });
    let walk = if walk == 5 {
        if content_children { 4 } else { 0 }
    } else {
        walk
    };
    if text_pattern && !rect.empty() && walk != 3 && !(walk == 4 && count > 0) {
        let before = out.len();
        text_lines(el, area, deadline, out);
        if out.len() > before {
            // The text pattern covers what its descendants say.
            return;
        }
    }
    // Variant 4: a container with the text pattern (a document) gives
    // the ranges of its leaves (RangeFromChild), never its visible ranges.
    if walk == 4 && text_pattern && count > 0 {
        let pattern = timed("GetCurrentPattern", || unsafe {
            el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
        });
        if let Ok(p) = pattern {
            DOC.with(|d| d.borrow_mut().push(p));
        }
    }
    if count == 0 && (walk == 4 || WALK.load(Ordering::Relaxed) == 5) {
        let doc = DOC.with(|d| d.borrow().last().cloned());
        if let Some(doc) = doc {
            if let Ok(range) = timed("RangeFromChild", || unsafe { doc.RangeFromChild(el) }) {
                let before = out.len();
                // SAFETY: a live range.
                let _ = unsafe { range_lines(&range, area, deadline, out) };
                if out.len() > before {
                    return;
                }
            }
        }
    }
    if count == 0 {
        if let Ok(kind) = kind {
            if shows_its_name(kind) && !rect.empty() {
                // SAFETY: cached property read.
                if let Ok(name) = unsafe { el.CachedName() } {
                    let text = name.to_string();
                    if !text.trim().is_empty() {
                        out.push(ScreenLine {
                            text,
                            rect: rect.xywh(),
                            kind: LineKind::Label,
                        });
                    }
                }
            }
        }
        return;
    }
    if let Some(children) = children {
        for i in 0..count {
            // Checked before every request: new input stops the whole walk,
            // not only the branch it was noticed in.
            if Instant::now() >= deadline || user_busy() {
                return;
            }
            // SAFETY: index inside the array's length.
            let Ok(child) = (unsafe { children.GetElement(i) }) else {
                continue;
            };
            // Its box is cached with the parent: a child outside the
            // area is not asked for its own children.
            // SAFETY: cached property read.
            if let Ok(rect) = unsafe { child.CachedBoundingRectangle() }.map(Rect::of) {
                if !rect.empty() && !rect.intersects(&area) {
                    continue;
                }
            }
            // SAFETY: COM call on a live element; a stale one fails.
            if let Ok(child) = timed("BuildUpdatedCache", || unsafe { child.BuildUpdatedCache(cache) }) {
                collect(&child, cache, area, deadline, out);
            }
        }
    }
}

/// The visible lines of an element with the text pattern.
fn text_lines(el: &IUIAutomationElement, area: Rect, deadline: Instant, out: &mut Vec<ScreenLine>) {
    // SAFETY: COM calls on a live element and the ranges it returns.
    unsafe {
        let Ok(pattern) = timed("GetCurrentPattern", || el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId))
        else {
            return;
        };
        let Ok(ranges) = timed("GetVisibleRanges", || pattern.GetVisibleRanges()) else {
            return;
        };
        let count = ranges.Length().unwrap_or(0);
        for i in 0..count {
            let Ok(range) = ranges.GetElement(i) else {
                continue;
            };
            let _ = if LEAN.load(Ordering::Relaxed) {
                range_lines_lean(&range, area, deadline, out)
            } else {
                range_lines(&range, area, deadline, out)
            };
        }
    }
}

/// Walk `range` line by line.
unsafe fn range_lines(
    range: &IUIAutomationTextRange,
    area: Rect,
    deadline: Instant,
    out: &mut Vec<ScreenLine>,
) -> windows::core::Result<()> {
    // SAFETY: COM calls on live ranges (the caller's contract).
    unsafe {
        let line = range.Clone()?;
        // Collapse to the start of the range.
        line.MoveEndpointByRange(
            TextPatternRangeEndpoint_End,
            &line,
            TextPatternRangeEndpoint_Start,
        )?;
        for _ in 0..MAX_LINES_PER_RANGE {
            if Instant::now() >= deadline || user_busy() {
                break;
            }
            timed("ExpandToLine", || line.ExpandToEnclosingUnit(TextUnit_Line))?;
            // Past the end of the visible range.
            if timed("CompareEndpoints", || line.CompareEndpoints(
                TextPatternRangeEndpoint_Start,
                range,
                TextPatternRangeEndpoint_End,
            ))? >= 0
            {
                break;
            }
            // The line cut to the visible range: a line expands over
            // text scrolled out of view (a field scrolled sideways, the
            // first line of a range that starts mid-line).
            let piece = line.Clone()?;
            if timed("CompareEndpoints", || piece.CompareEndpoints(
                TextPatternRangeEndpoint_Start,
                range,
                TextPatternRangeEndpoint_Start,
            ))? < 0
            {
                piece.MoveEndpointByRange(
                    TextPatternRangeEndpoint_Start,
                    range,
                    TextPatternRangeEndpoint_Start,
                )?;
            }
            if timed("CompareEndpoints", || piece.CompareEndpoints(
                TextPatternRangeEndpoint_End,
                range,
                TextPatternRangeEndpoint_End,
            ))? > 0
            {
                piece.MoveEndpointByRange(
                    TextPatternRangeEndpoint_End,
                    range,
                    TextPatternRangeEndpoint_End,
                )?;
            }
            let text = timed("GetText", || piece.GetText(MAX_LINE_CHARS))?.to_string();
            if !text.trim().is_empty() {
                if let Some(r) = union(timed("GetBoundingRectangles", || piece.GetBoundingRectangles())?) {
                    if !r.empty() && r.intersects(&area) {
                        out.push(ScreenLine {
                            text: text.trim_end_matches(['\r', '\n']).to_string(),
                            rect: r.xywh(),
                            kind: LineKind::Line,
                        });
                    }
                }
            }
            if timed("MoveLine", || line.Move(TextUnit_Line, 1))? == 0 {
                break;
            }
        }
        Ok(())
    }
}

/// The union of the rectangles (`x, y, w, h` doubles) in `sa`; the
/// array is freed.
unsafe fn union(sa: *mut SAFEARRAY) -> Option<Rect> {
    if sa.is_null() {
        return None;
    }
    // SAFETY: `sa` is a one-dimensional array of doubles owned by the
    // caller, accessed within its bounds and destroyed once.
    unsafe {
        let mut out: Option<Rect> = None;
        let (Ok(lo), Ok(hi)) = (SafeArrayGetLBound(sa, 1), SafeArrayGetUBound(sa, 1)) else {
            let _ = SafeArrayDestroy(sa);
            return None;
        };
        let n = (hi - lo + 1).max(0) as usize;
        let mut data: *mut core::ffi::c_void = std::ptr::null_mut();
        if n >= 4 && SafeArrayAccessData(sa, &mut data).is_ok() {
            let v = std::slice::from_raw_parts(data as *const f64, n);
            for q in v.as_chunks::<4>().0 {
                let r = Rect {
                    l: q[0].round() as i32,
                    t: q[1].round() as i32,
                    r: (q[0] + q[2]).round() as i32,
                    b: (q[1] + q[3]).round() as i32,
                };
                if r.empty() {
                    continue;
                }
                out = Some(match out {
                    None => r,
                    Some(o) => Rect {
                        l: o.l.min(r.l),
                        t: o.t.min(r.t),
                        r: o.r.max(r.r),
                        b: o.b.max(r.b),
                    },
                });
            }
            let _ = SafeArrayUnaccessData(sa);
        }
        let _ = SafeArrayDestroy(sa);
        out
    }
}

/// Variant B: per line ExpandToEnclosingUnit, GetText,
/// GetBoundingRectangles, Move (4 calls) instead of about 8. A line
/// without boxes (outside the visible range) ends the walk.
unsafe fn range_lines_lean(
    range: &IUIAutomationTextRange,
    area: Rect,
    deadline: Instant,
    out: &mut Vec<ScreenLine>,
) -> windows::core::Result<()> {
    unsafe {
        let line = range.Clone()?;
        line.MoveEndpointByRange(
            TextPatternRangeEndpoint_End,
            &line,
            TextPatternRangeEndpoint_Start,
        )?;
        for _ in 0..MAX_LINES_PER_RANGE {
            if Instant::now() >= deadline || user_busy() {
                break;
            }
            timed("ExpandToLine", || line.ExpandToEnclosingUnit(TextUnit_Line))?;
            let text = timed("GetText", || line.GetText(MAX_LINE_CHARS))?.to_string();
            let Some(r) = union(timed("GetBoundingRectangles", || line.GetBoundingRectangles())?) else {
                break;
            };
            if !text.trim().is_empty() && !r.empty() && r.intersects(&area) {
                out.push(ScreenLine {
                    text: text.trim_end_matches(['\r', '\n']).to_string(),
                    rect: r.xywh(),
                    kind: LineKind::Line,
                });
            }
            if timed("MoveLine", || line.Move(TextUnit_Line, 1))? == 0 {
                break;
            }
        }
        Ok(())
    }
}

/// Variant 2: the element under the area's center, up to the nearest
/// one with the text pattern (a document), and its visible lines.
fn read_document(
    client: &IUIAutomation,
    area: Rect,
    deadline: Instant,
) -> windows::core::Result<Vec<ScreenLine>> {
    use windows::Win32::Foundation::POINT;
    let mut out = Vec::new();
    unsafe {
        let pt = POINT {
            x: area.l + (area.r - area.l) / 2,
            y: area.t + (area.b - area.t) / 2,
        };
        let mut el = timed("ElementFromPoint", || client.ElementFromPoint(pt))?;
        let walker = client.ControlViewWalker()?;
        for _ in 0..30 {
            let has = timed("GetCurrentPropertyValue", || el.GetCurrentPropertyValue(UIA_IsTextPatternAvailablePropertyId))
                .ok()
                .and_then(|v| bool::try_from(&v).ok())
                .unwrap_or(false);
            let kind = timed("CurrentControlType", || el.CurrentControlType()).unwrap_or_default();
            if has && kind == UIA_DocumentControlTypeId {
                timed("text_lines_total", || text_lines(&el, area, deadline, &mut out));
                return Ok(out);
            }
            el = timed("GetParentElement", || walker.GetParentElement(&el))?;
        }
    }
    Ok(out)
}

/// `TIMEOUT_MS` overrides both UI Automation timeouts (measurement).
fn timeout_ms(default: u32) -> u32 {
    std::env::var("TIMEOUT_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}
