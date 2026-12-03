//! Windows shown once their page is drawn.
//!
//! A WebView window shown right after it was created is an empty
//! rectangle until its page has loaded, built and styled itself (the
//! translation windows are transparent: nothing, then the frame pops in).
//! Each window is therefore created hidden and registered here with the
//! way it is to be shown; its page reports in through the `window_ready`
//! command ([`ready`]) once it is built, and only then is the window
//! shown. A page that never reports in still shows after [`SHOW_ANYWAY`].
//! The main window has its own start-up path ([`crate::startup`]).
//!
//! The log records how long each window took from creation to ready.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tauri::{AppHandle, Manager, WebviewWindow};

/// Show a window after this long even when its page has not reported in.
pub const SHOW_ANYWAY: Duration = Duration::from_secs(3);

type Show = Box<dyn FnOnce(&WebviewWindow) + Send>;

struct Pending {
    since: Instant,
    show: Show,
}

#[derive(Default)]
struct State {
    /// Windows waiting for their page.
    pending: HashMap<String, Pending>,
    /// Pages that reported in before their window was registered (a
    /// window taken from a set of prepared ones), with the time they did.
    early: HashMap<String, Instant>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Default::default)
}

/// Show `win` with `show` once its page is ready (at once when it
/// already is), or after [`SHOW_ANYWAY`].
pub fn show_when_ready(
    app: &AppHandle,
    win: &WebviewWindow,
    show: impl FnOnce(&WebviewWindow) + Send + 'static,
) {
    let label = win.label().to_string();
    let already = {
        let mut st = state().lock();
        st.pending.insert(
            label.clone(),
            Pending {
                since: Instant::now(),
                show: Box::new(show),
            },
        );
        st.early.remove(&label).is_some()
    };
    if already {
        run(app, &label, "ready before requested");
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SHOW_ANYWAY).await;
        if run(&app, &label, "shown without a ready page") {
            tracing::warn!("window {label}: page did not report in");
        }
    });
}

/// The page of window `label` is built and styled.
pub fn ready(app: &AppHandle, label: &str) {
    let waiting = {
        let mut st = state().lock();
        let waiting = st.pending.contains_key(label);
        if !waiting {
            // Not waiting to be shown (yet): remember for [`show_when_ready`].
            // Reports nobody took up (a page reloaded) expire.
            st.early
                .retain(|_, at| at.elapsed() < Duration::from_secs(600));
            st.early.insert(label.to_string(), Instant::now());
        }
        waiting
    };
    if waiting {
        run(app, label, "ready");
    }
}

/// Window `label` waits for its page to be shown (other code that
/// shows or hides it leaves it alone until then).
pub fn waiting(label: &str) -> bool {
    state().lock().pending.contains_key(label)
}

/// Show window `label` if it waits to be shown. Returns whether it did.
fn run(app: &AppHandle, label: &str, what: &str) -> bool {
    let Some(p) = state().lock().pending.remove(label) else {
        return false;
    };
    tracing::info!(
        "window {label}: {what} {} ms after it was requested",
        p.since.elapsed().as_millis()
    );
    if let Some(win) = app.get_webview_window(label) {
        (p.show)(&win);
    }
    true
}
