//! The starting window, shown from the first moment until the main window's page has loaded: chibi
//! Sylvia reading her notes beside a little battle map where parties of miniatures from all kinds of
//! games hop on, meet their boss and throw dice, with joke messages underneath.
//!
//! It is a native window, not a web view: on a slow first start the web view itself can take
//! minutes to set up, and this window has to appear before that. It draws its own pixels (scene.rs)
//! and never waits on the owner, the web view or the network. On Windows it runs on a thread of its
//! own with its own message loop; on Linux it is a GTK window on the main thread. The player can't
//! close it: it closes when the main window opens, or when start-up fails and Sylvia says why.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::AppHandle;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(windows, target_os = "linux"))]
mod paint;
#[cfg(any(windows, target_os = "linux"))]
mod scene;
#[cfg(any(windows, target_os = "linux"))]
mod things;
#[cfg(windows)]
mod win32;

// Not "Sylvia GM": that title is the main window's, which tools and checks look for.
const TITLE: &str = "Sylvia GM - starting";
/// Under the messages on a computer's first start, when the database doesn't exist yet.
const FIRST_START_NOTE: &str = "The first start on a computer can take a few minutes.";

/// Shows the window. Call once, from the main thread. `first_start` adds a note that the first
/// start can take a few minutes.
pub(crate) fn show(app: &AppHandle, first_start: bool) {
    let _ = (app, first_start);
    #[cfg(windows)]
    win32::show(first_start);
    #[cfg(target_os = "linux")]
    linux::show(first_start);
}

/// Closes the window if it is open, ending any hand-over. Any thread; repeated calls do nothing.
pub(crate) fn close(app: &AppHandle) {
    let _ = app;
    handover().closed();
    #[cfg(windows)]
    win32::close();
    #[cfg(target_os = "linux")]
    let _ = app.run_on_main_thread(linux::close);
}

/// How long the window stays up after the main window's page says it has painted its first frame:
/// long enough for Windows to fade the newly shown main window in, so the desktop never shows
/// between the two windows.
pub(crate) const PAINTED_HOLD: Duration = Duration::from_millis(250);
/// The latest the window closes after the main window's page has loaded, when the page never says
/// it has painted (a page without the signal, or a script that failed).
pub(crate) const LOADED_FALLBACK: Duration = Duration::from_secs(2);

/// The hand-over from this window to the main window. The main window is shown when its page has
/// loaded, but loaded is not painted: its first frame comes later (much later on a first start,
/// while the web view sets up), and Windows fades it in. So this window stays up until the page
/// has painted and the fade is done, or until `LOADED_FALLBACK` after the load, whichever is first.
#[derive(Debug, Default)]
pub(crate) struct Handover {
    loaded: Option<Instant>,
    painted: Option<Instant>,
    closed: bool,
}

impl Handover {
    /// The main window's page has loaded and the main window is shown. Returns when to close; a
    /// second load (the page reloaded) keeps the first.
    pub(crate) fn loaded(&mut self, now: Instant) -> Option<Instant> {
        if self.closed || self.loaded.is_some() {
            return None;
        }
        self.loaded = Some(now);
        self.due()
    }

    /// The page says it has painted its first frame. Returns when to close; a second signal, or one
    /// after the window has closed, changes nothing.
    pub(crate) fn painted(&mut self, now: Instant) -> Option<Instant> {
        if self.closed || self.painted.is_some() {
            return None;
        }
        self.painted = Some(now);
        self.due()
    }

    /// When the window closes: `PAINTED_HOLD` after the paint (counted from the load if the signal
    /// came first), but never later than `LOADED_FALLBACK` after the load. Nothing before the load.
    pub(crate) fn due(&self) -> Option<Instant> {
        let loaded = self.loaded?;
        let fallback = loaded + LOADED_FALLBACK;
        Some(match self.painted {
            Some(painted) => (painted.max(loaded) + PAINTED_HOLD).min(fallback),
            None => fallback,
        })
    }

    /// Whether the window should close at `now`; true once only.
    pub(crate) fn close_at(&mut self, now: Instant) -> bool {
        if self.closed || self.due().is_none_or(|due| now < due) {
            return false;
        }
        self.closed = true;
        true
    }

    /// The window closed (the hand-over, the main window's 30 s fallback, or a start-up failure).
    pub(crate) fn closed(&mut self) {
        self.closed = true;
    }
}

static HANDOVER: Mutex<Handover> = Mutex::new(Handover { loaded: None, painted: None, closed: false });

fn handover() -> std::sync::MutexGuard<'static, Handover> {
    HANDOVER.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Closes the window at `due`, unless it has closed by then or is due later.
fn close_when_due(app: &AppHandle, due: Option<Instant>) {
    let Some(due) = due else { return };
    let app = app.clone();
    let _ = std::thread::Builder::new().name("sylvia-gm-starting-window-handover".into()).spawn(move || {
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        let now_due = handover().close_at(Instant::now());
        if now_due {
            close(&app);
        }
    });
}

/// The main window's page has loaded and the main window is shown: start the hand-over.
pub(crate) fn main_window_loaded(app: &AppHandle) {
    let due = handover().loaded(Instant::now());
    close_when_due(app, due);
}

/// The main window's page has painted its first frame.
pub(crate) fn main_window_painted(app: &AppHandle) {
    let due = handover().painted(Instant::now());
    close_when_due(app, due);
}

/// Brings the window forward if it is open (a second start of an installed copy). Any thread.
pub(crate) fn focus(app: &AppHandle) {
    let _ = app;
    #[cfg(windows)]
    win32::focus();
    #[cfg(target_os = "linux")]
    let _ = app.run_on_main_thread(linux::focus);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn the_window_waits_for_the_paint_and_the_hold_never_closing_on_load_alone() {
        let start = Instant::now();
        let mut handover = Handover::default();
        assert_eq!(handover.due(), None, "nothing is due before the main window's page loads");
        assert!(!handover.close_at(start + ms(60_000)));
        assert_eq!(handover.loaded(start), Some(start + LOADED_FALLBACK));
        assert!(!handover.close_at(start), "loaded is not painted");
        assert_eq!(handover.painted(start + ms(400)), Some(start + ms(400) + PAINTED_HOLD));
        assert!(!handover.close_at(start + ms(400)), "the hold covers the main window's fade-in");
        assert!(!handover.close_at(start + ms(400) + PAINTED_HOLD - ms(1)));
        assert!(handover.close_at(start + ms(400) + PAINTED_HOLD));
        assert!(!handover.close_at(start + LOADED_FALLBACK), "it closes once");
    }

    #[test]
    fn a_page_that_never_says_it_painted_closes_the_window_at_the_fallback() {
        let start = Instant::now();
        let mut handover = Handover::default();
        handover.loaded(start);
        assert!(!handover.close_at(start + LOADED_FALLBACK - ms(1)));
        assert!(handover.close_at(start + LOADED_FALLBACK));
        // A paint that comes after that changes nothing.
        assert_eq!(handover.painted(start + LOADED_FALLBACK + ms(10)), None);
        assert!(!handover.close_at(start + ms(60_000)));
    }

    #[test]
    fn a_late_paint_never_holds_the_window_past_the_fallback() {
        let start = Instant::now();
        let mut handover = Handover::default();
        handover.loaded(start);
        let late = start + LOADED_FALLBACK - ms(100);
        assert_eq!(handover.painted(late), Some(start + LOADED_FALLBACK));
    }

    #[test]
    fn a_paint_before_the_load_reaches_the_host_counts_from_the_load() {
        let start = Instant::now();
        let mut handover = Handover::default();
        assert_eq!(handover.painted(start), None, "nothing is due before the load");
        assert_eq!(handover.loaded(start + ms(50)), Some(start + ms(50) + PAINTED_HOLD));
    }

    #[test]
    fn a_second_signal_or_load_changes_nothing() {
        let start = Instant::now();
        let mut handover = Handover::default();
        handover.loaded(start);
        handover.painted(start + ms(100));
        let due = handover.due();
        assert_eq!(handover.painted(start + ms(900)), None);
        assert_eq!(handover.loaded(start + ms(900)), None);
        assert_eq!(handover.due(), due);
    }

    #[test]
    fn once_the_window_has_closed_another_way_nothing_reopens_the_hand_over() {
        let start = Instant::now();
        let mut handover = Handover::default();
        handover.closed();
        assert_eq!(handover.loaded(start), None);
        assert_eq!(handover.painted(start), None);
        assert!(!handover.close_at(start + ms(60_000)));
    }
}
