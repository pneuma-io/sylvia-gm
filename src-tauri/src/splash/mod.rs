//! The starting window, shown from the first moment until the main window's page has loaded: chibi
//! Sylvia reading her notes beside a little battle map where parties of miniatures from all kinds of
//! games hop on, meet their boss and throw dice, with joke messages underneath.
//!
//! It is a native window, not a web view: on a slow first start the web view itself can take
//! minutes to set up, and this window has to appear before that. It draws its own pixels (scene.rs)
//! and never waits on the owner, the web view or the network. On Windows it runs on a thread of its
//! own with its own message loop; on Linux it is a GTK window on the main thread. The player can't
//! close it: it closes when the main window opens, or when start-up fails and Sylvia says why.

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

/// Closes the window if it is open. Any thread; repeated calls do nothing.
pub(crate) fn close(app: &AppHandle) {
    let _ = app;
    #[cfg(windows)]
    win32::close();
    #[cfg(target_os = "linux")]
    let _ = app.run_on_main_thread(linux::close);
}

/// Brings the window forward if it is open (a second start of an installed copy). Any thread.
pub(crate) fn focus(app: &AppHandle) {
    let _ = app;
    #[cfg(windows)]
    win32::focus();
    #[cfg(target_os = "linux")]
    let _ = app.run_on_main_thread(linux::focus);
}
