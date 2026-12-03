//! What the user sees between the click on the exe and the main window.
//!
//! The main window is transparent and has no frame of its own, so shown
//! before its page is built it is an invisible rectangle. It is shown
//! once the page reports it is built and styled ([`main_ready`]; a
//! hidden window draws no frames, so that is the last signal it can
//! give), or after [`SHOW_ANYWAY`] when that report never comes. Until then a native
//! splash ([`crate::splash`], Windows) holds the place. The log records
//! how long each stage took.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use tauri::AppHandle;

/// Show the main window after this long even when its page has not
/// reported in (a page that failed to load still shows).
pub const SHOW_ANYWAY: Duration = Duration::from_secs(15);

/// Build the spare window translation window this long after set-up
/// (see [`crate::lens::prepare_spare`]).
const SPARE_DELAY: Duration = Duration::from_secs(5);

static STARTED: OnceLock<Instant> = OnceLock::new();
/// The main window was shown on this start-up (by its page or by the
/// timeout); later calls do nothing.
static SHOWN: AtomicBool = AtomicBool::new(false);

/// First thing of `run()`: start the clock and, unless the app starts
/// hidden in the tray, put up the splash.
pub fn begin() {
    STARTED.get_or_init(Instant::now);
    #[cfg(windows)]
    if !hidden_start() {
        crate::splash::show();
    }
}

fn hidden_start() -> bool {
    std::env::args().any(|a| a == crate::app::START_HIDDEN_FLAG)
}

/// Milliseconds since [`begin`].
pub fn elapsed_ms() -> u128 {
    STARTED.get().map_or(0, |t| t.elapsed().as_millis())
}

/// Take the splash down (also when the app fails to start).
pub fn shown() {
    #[cfg(windows)]
    crate::splash::close();
}

/// End of the app's setup: show the main window once its page is
/// ready, or after [`SHOW_ANYWAY`]. A start in the tray shows nothing.
pub fn setup_done(app: &AppHandle) {
    tracing::info!("startup: set up {} ms after start", elapsed_ms());
    // The first window translation opens as fast as the later ones.
    // Built after the main window had its turn (a WebView start competes
    // for the same CPU).
    let spare_app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SPARE_DELAY).await;
        crate::lens::prepare_spare(&spare_app);
    });
    if hidden_start() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(SHOW_ANYWAY);
        if show_main_once(&app) {
            tracing::warn!(
                "startup: main window shown after {} ms without a ready page",
                elapsed_ms()
            );
        }
    });
}

/// The main window's page is built and styled.
pub fn main_ready(app: &AppHandle) {
    if show_main_once(app) {
        tracing::info!("startup: main window ready {} ms after start", elapsed_ms());
    }
}

/// Show the main window (unless started in the tray) and take the
/// splash down, once per start-up.
/// Returns whether this call did it.
fn show_main_once(app: &AppHandle) -> bool {
    if SHOWN.swap(true, Ordering::SeqCst) {
        return false;
    }
    // Started in the tray: the page loads all the same, the window
    // stays hidden until it is opened.
    if !hidden_start() {
        crate::app::show_main_window(app);
    }
    shown();
    true
}
