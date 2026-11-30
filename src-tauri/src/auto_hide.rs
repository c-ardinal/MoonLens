//! Auto-hide of the title bar and frame of translation windows
//! (ウィンドウ翻訳 and 音声翻訳), for use over game UIs and the like.
//!
//! With `appearance.auto_hide_title_bar` on, a window shows its title
//! bar, frame and resize grip only while the pointer is on the title bar
//! position; they hide `appearance.auto_hide_delay_s` seconds after the
//! pointer left. While shown, the pointer on the frame (resize edges,
//! grip) keeps them shown, and so does the renderer's hold (operate mode,
//! open menus). The window does not move or resize, so the range a
//! window translation reads stays the same.
//!
//! The windows already poll the pointer for click-through (see
//! [`crate::lens`] and [`crate::subtitle_mouse`]); each poll feeds a
//! [`Reveal`] and tells its renderer when the state changes
//! ([`CHROME_EVENT`]). While hidden, the title bar position, the edges
//! and the grip let the mouse through too.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

use crate::settings::{schema::Appearance, SettingsStore};

/// Title bar and frame shown (`true`) / hidden, for one window.
pub const CHROME_EVENT: &str = "moonlens://chrome-shown";

/// Where the pointer is, relative to a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    /// Not over the window.
    Outside,
    /// Over the body, which lets the mouse through.
    Body,
    /// On the title bar position.
    Bar,
    /// On a resize edge (including the frame outside the client area) or
    /// on the resize grip.
    Edge,
}

impl Zone {
    /// The window's own controls (title bar, edges, grip) are under the
    /// pointer.
    pub fn on_controls(self) -> bool {
        matches!(self, Zone::Bar | Zone::Edge)
    }

    /// The zone of a window that is pinned (`pinned`): it offers no
    /// edges to resize it by, they let the mouse through like the body.
    pub fn pinned(self, pinned: bool) -> Zone {
        if pinned && self == Zone::Edge {
            Zone::Body
        } else {
            self
        }
    }
}

/// The mode as set in the settings: off, or the delay before hiding.
/// Read by every pointer poll, so kept apart from the settings snapshot.
#[derive(Debug, Default)]
pub struct Mode {
    /// Milliseconds before hiding; 0 = the mode is off.
    delay_ms: AtomicU64,
}

impl Mode {
    pub fn new(appearance: &Appearance) -> Self {
        let mode = Self::default();
        mode.apply(appearance);
        mode
    }

    /// Take the settings over. Returns whether the mode switched on or
    /// off (the tray shows it).
    pub fn apply(&self, appearance: &Appearance) -> bool {
        let next = delay_ms(appearance);
        let before = self.delay_ms.swap(next, Ordering::Relaxed);
        (before == 0) != (next == 0)
    }

    /// `None` while the mode is off.
    pub fn delay(&self) -> Option<u64> {
        match self.delay_ms.load(Ordering::Relaxed) {
            0 => None,
            ms => Some(ms),
        }
    }

    pub fn on(&self) -> bool {
        self.delay().is_some()
    }
}

/// Shortest delay: hiding at once would hide the bar the moment the
/// pointer slips off it.
const MIN_DELAY_MS: u64 = 500;

fn delay_ms(appearance: &Appearance) -> u64 {
    if !appearance.auto_hide_title_bar {
        return 0;
    }
    ((appearance.auto_hide_delay_s.max(0.0) * 1000.0).round() as u64).max(MIN_DELAY_MS)
}

/// Shown / hidden state of one window, stepped by its pointer poll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reveal {
    shown: bool,
    /// Last time something kept the window shown (milliseconds, any
    /// monotonic clock).
    kept_at: u64,
}

impl Reveal {
    /// A new window starts shown, so it can be found and placed.
    pub fn new(now: u64) -> Self {
        Self {
            shown: true,
            kept_at: now,
        }
    }

    pub fn shown(self) -> bool {
        self.shown
    }

    /// One poll: `delay` from [`Mode::delay`], `zone` where the pointer
    /// is (`None`: unknown), `hold` the renderer's own reason to stay
    /// shown. Returns the new state when it changed.
    pub fn step(
        &mut self,
        now: u64,
        delay: Option<u64>,
        zone: Option<Zone>,
        hold: bool,
    ) -> Option<bool> {
        let before = self.shown;
        let keep = match delay {
            None => true,
            Some(_) => {
                hold
                    // Unknown: keep the window usable rather than lost.
                    || zone.is_none()
                    || zone == Some(Zone::Bar)
                    // The frame keeps a shown window shown (resizing),
                    // but does not bring a hidden one back.
                    || (self.shown && zone == Some(Zone::Edge))
            }
        };
        if keep {
            self.shown = true;
            self.kept_at = now;
        } else if self.shown && now.saturating_sub(self.kept_at) >= delay.unwrap_or(0) {
            self.shown = false;
        }
        (self.shown != before).then_some(self.shown)
    }
}

/// Poll helper shared by the two window kinds: step `reveal` and tell
/// the renderer of `win` the state when it changed or `resend` asks for
/// it (a renderer that loaded late learns it this way). Returns whether
/// the controls are shown.
pub fn poll(
    app: &AppHandle,
    win: &WebviewWindow,
    reveal: &mut Reveal,
    now: u64,
    zone: Option<Zone>,
    hold: bool,
    resend: bool,
) -> bool {
    let delay = app.try_state::<Arc<Mode>>().and_then(|m| m.delay());
    let changed = reveal.step(now, delay, zone, hold);
    if changed.is_some() || resend {
        let _ = win.emit_to(
            tauri::EventTarget::WebviewWindow {
                label: win.label().to_string(),
            },
            CHROME_EVENT,
            reveal.shown(),
        );
    }
    reveal.shown()
}

/// Shortcut and tray action: switch the mode on or off for every
/// window (saved in the settings). Returns the new mode.
pub fn toggle(settings: &SettingsStore) -> anyhow::Result<bool> {
    let mut next = (*settings.snapshot()).clone();
    next.appearance.auto_hide_title_bar = !next.appearance.auto_hide_title_bar;
    let on = next.appearance.auto_hide_title_bar;
    settings.save(next)?;
    Ok(on)
}

/// Title bar button of a translation window: the same switch as the
/// shortcut and the tray. Returns the new mode.
#[tauri::command]
pub fn toggle_auto_hide_title_bar(app: AppHandle) -> Result<bool, String> {
    toggle(&app.state::<crate::app::AppState>().settings).map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DELAY: Option<u64> = Some(3000);

    #[test]
    fn off_keeps_everything_shown() {
        let mut r = Reveal::new(0);
        assert_eq!(r.step(10_000, None, Some(Zone::Outside), false), None);
        assert!(r.shown());
    }

    #[test]
    fn hides_after_the_delay_and_comes_back_on_the_bar() {
        let mut r = Reveal::new(0);
        assert_eq!(r.step(2_999, DELAY, Some(Zone::Body), false), None);
        assert_eq!(r.step(3_000, DELAY, Some(Zone::Body), false), Some(false));
        assert_eq!(r.step(3_040, DELAY, Some(Zone::Outside), false), None);
        assert_eq!(r.step(5_000, DELAY, Some(Zone::Bar), false), Some(true));
        // Counted again from when the pointer left the bar.
        assert_eq!(r.step(7_000, DELAY, Some(Zone::Body), false), None);
        assert_eq!(r.step(7_999, DELAY, Some(Zone::Body), false), None);
        assert_eq!(r.step(8_000, DELAY, Some(Zone::Body), false), Some(false));
    }

    #[test]
    fn the_frame_keeps_a_shown_window_but_does_not_reveal_a_hidden_one() {
        let mut r = Reveal::new(0);
        // Resizing from an edge for longer than the delay.
        assert_eq!(r.step(10_000, DELAY, Some(Zone::Edge), false), None);
        assert!(r.shown());
        assert_eq!(r.step(13_000, DELAY, Some(Zone::Body), false), Some(false));
        assert_eq!(r.step(13_040, DELAY, Some(Zone::Edge), false), None);
        assert!(!r.shown());
    }

    #[test]
    fn hold_and_unknown_pointer_keep_it_shown() {
        let mut r = Reveal::new(0);
        assert_eq!(r.step(3_000, DELAY, Some(Zone::Body), false), Some(false));
        // Operate mode switched on while hidden: shown at once.
        assert_eq!(r.step(3_040, DELAY, Some(Zone::Body), true), Some(true));
        assert_eq!(r.step(20_000, DELAY, Some(Zone::Body), true), None);
        assert_eq!(r.step(23_000, DELAY, Some(Zone::Body), false), Some(false));
        assert_eq!(r.step(23_040, DELAY, None, false), Some(true));
    }

    #[test]
    fn switching_the_mode_on_hides_after_the_delay() {
        let mut r = Reveal::new(0);
        r.step(60_000, None, Some(Zone::Body), false);
        assert_eq!(r.step(62_000, DELAY, Some(Zone::Body), false), None);
        assert_eq!(r.step(63_000, DELAY, Some(Zone::Body), false), Some(false));
        // And off again: shown at once.
        assert_eq!(r.step(63_040, None, Some(Zone::Body), false), Some(true));
    }

    #[test]
    fn mode_follows_the_settings() {
        let mut a = Appearance::default();
        let mode = Mode::new(&a);
        assert!(!mode.on());
        a.auto_hide_title_bar = true;
        a.auto_hide_delay_s = 3.0;
        assert!(mode.apply(&a));
        assert_eq!(mode.delay(), Some(3000));
        a.auto_hide_delay_s = 0.0;
        assert!(!mode.apply(&a), "still on: not a switch");
        assert_eq!(mode.delay(), Some(MIN_DELAY_MS));
        a.auto_hide_title_bar = false;
        assert!(mode.apply(&a));
        assert_eq!(mode.delay(), None);
    }

    #[test]
    fn a_pinned_window_offers_no_edges() {
        assert_eq!(Zone::Edge.pinned(true), Zone::Body);
        assert_eq!(Zone::Edge.pinned(false), Zone::Edge);
        assert_eq!(Zone::Bar.pinned(true), Zone::Bar);
    }
}
