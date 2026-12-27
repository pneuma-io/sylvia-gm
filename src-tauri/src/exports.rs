//! Exports being saved to a file the player chose, so that closing Sylvia during one can wait
//! for it instead of reporting an owner that "has not acknowledged shutdown".
//!
//! An export holds an [`ExportGuard`] from the owner's export until the chosen file is checked.
//! Closing the main window meanwhile asks whether to close once the export is saved; if the
//! player agrees, the last export to finish closes the window. A failed export cancels that
//! close, so its error stays on screen.

use std::sync::Mutex;
use tauri::{AppHandle, Manager};

pub(crate) const MAIN_TITLE: &str = "Sylvia GM";
/// While Sylvia saves the last of its work after the player closed it.
pub(crate) const FINISHING_TITLE: &str = "Sylvia GM: finishing up";
pub(crate) const WAITING_TITLE: &str = "Sylvia GM - closing when the export is saved";

#[derive(Default)]
pub(crate) struct Exports {
    state: Mutex<State>,
}

#[derive(Default, Debug)]
struct State {
    running: Vec<(u64, String)>,
    next: u64,
    close_when_saved: bool,
    failed_while_waiting: bool,
}

/// What the end of an export asks of the main window.
#[derive(Debug, PartialEq, Eq)]
enum AfterExport {
    Nothing,
    Close,
    StayOpen,
}

impl State {
    fn begin(&mut self, file_name: String) -> u64 {
        self.next += 1;
        self.running.push((self.next, file_name));
        self.next
    }

    fn finish(&mut self, id: u64, saved: bool) -> AfterExport {
        self.running.retain(|(running, _)| *running != id);
        if !self.close_when_saved {
            return AfterExport::Nothing;
        }
        self.failed_while_waiting |= !saved;
        if !self.running.is_empty() {
            return AfterExport::Nothing;
        }
        self.close_when_saved = false;
        if std::mem::take(&mut self.failed_while_waiting) {
            AfterExport::StayOpen
        } else {
            AfterExport::Close
        }
    }

    /// The player chose to close once saved: `true` when nothing is running any more.
    fn close_when_saved(&mut self) -> bool {
        if self.running.is_empty() {
            return true;
        }
        self.close_when_saved = true;
        false
    }

    fn keep_open(&mut self) {
        self.close_when_saved = false;
        self.failed_while_waiting = false;
    }
}

impl Exports {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// An export to `file_name` has started; it lasts until the guard is dropped.
    pub(crate) fn begin(&self, app: &AppHandle, file_name: String) -> ExportGuard {
        let id = self.state().begin(file_name);
        ExportGuard { app: app.clone(), id, saved: false }
    }

    /// The file name of an export still being saved, if any.
    pub(crate) fn running(&self) -> Option<String> {
        self.state().running.first().map(|(_, name)| name.clone())
    }

    /// The player chose to close once the export is saved. `true` when it already has been, so
    /// the window can close now.
    pub(crate) fn close_when_saved(&self) -> bool {
        self.state().close_when_saved()
    }

    /// The player chose to keep Sylvia open.
    pub(crate) fn keep_open(&self) {
        self.state().keep_open();
    }
}

pub(crate) struct ExportGuard {
    app: AppHandle,
    id: u64,
    saved: bool,
}

impl ExportGuard {
    /// The chosen file was saved and checked.
    pub(crate) fn saved(&mut self) {
        self.saved = true;
    }
}

impl Drop for ExportGuard {
    fn drop(&mut self) {
        let Some(exports) = self.app.try_state::<Exports>() else { return };
        let after = exports.state().finish(self.id, self.saved);
        let Some(window) = self.app.get_webview_window("main") else { return };
        match after {
            AfterExport::Nothing => {}
            AfterExport::Close => {
                let _ = window.close();
            }
            AfterExport::StayOpen => {
                let _ = window.set_title(MAIN_TITLE);
            }
        }
    }
}

/// The question a close during an export asks.
pub(crate) fn close_question(file_name: &str) -> String {
    format!(
        "Sylvia is still saving the campaign export \u{201c}{file_name}\u{201d}. Closing now would stop it before the file is complete.\n\nClose Sylvia as soon as the export is saved? Choose No to keep Sylvia open."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_close_request_exports_change_nothing() {
        let mut state = State::default();
        let id = state.begin("a.sylvia-gm-campaign".into());
        assert_eq!(state.running.len(), 1);
        assert_eq!(state.finish(id, true), AfterExport::Nothing);
        assert!(state.running.is_empty());
    }

    #[test]
    fn closing_waits_for_every_running_export_then_closes() {
        let mut state = State::default();
        let first = state.begin("first".into());
        let second = state.begin("second".into());
        assert!(!state.close_when_saved(), "exports are running");
        assert_eq!(state.finish(first, true), AfterExport::Nothing);
        assert_eq!(state.finish(second, true), AfterExport::Close);
        assert!(!state.close_when_saved, "the request is used up");
        assert!(state.close_when_saved(), "nothing running: close now");
    }

    #[test]
    fn a_failed_export_keeps_sylvia_open_with_its_error() {
        let mut state = State::default();
        let first = state.begin("first".into());
        let second = state.begin("second".into());
        assert!(!state.close_when_saved());
        assert_eq!(state.finish(first, false), AfterExport::Nothing);
        assert_eq!(state.finish(second, true), AfterExport::StayOpen);
        // The next close request starts afresh.
        let third = state.begin("third".into());
        assert!(!state.close_when_saved());
        assert_eq!(state.finish(third, true), AfterExport::Close);
    }

    #[test]
    fn keeping_sylvia_open_cancels_the_close() {
        let mut state = State::default();
        let id = state.begin("only".into());
        assert!(!state.close_when_saved());
        state.keep_open();
        assert_eq!(state.finish(id, true), AfterExport::Nothing);
    }

    #[test]
    fn the_question_names_the_file_and_offers_to_wait() {
        let question = close_question("A Debt in Iron.sylvia-gm-campaign");
        assert!(question.contains("\u{201c}A Debt in Iron.sylvia-gm-campaign\u{201d}"));
        assert!(question.contains("as soon as the export is saved"));
    }
}
