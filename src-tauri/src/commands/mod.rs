//! The host commands the page calls, grouped by feature. src-tauri/frontend/host-commands.js lists
//! them for the page; the host_command_contract test keeps the two in step.

pub(crate) mod builder;
pub(crate) mod campaigns;
pub(crate) mod diagnostics;
pub(crate) mod dictation;
pub(crate) mod drafts;
pub(crate) mod files;
pub(crate) mod packages;
pub(crate) mod panels;
pub(crate) mod providers;
pub(crate) mod repairs;
pub(crate) mod sessions;
pub(crate) mod updates;
