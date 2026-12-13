//! Desktop update: the signed manifest and its checks, release discovery, the official
//! request rules and download staging over a caller's transport, payload checks, storage,
//! drafts, the launch context, the controller, startup, the service, update preparation (the
//! checkpoint, the portable replacement and the restart), recovery, the installed copy and
//! the update helper the owner executable runs. The location checks are `locations`, on
//! `sylvia_base::weburl`; `windows` holds the approved direct Windows calls.

pub mod checkpoint;
pub mod controller;
pub mod discovery;
pub mod drafts;
pub mod faults;
pub mod helper;
pub mod https;
pub mod identity;
pub mod installed;
pub mod launch;
pub mod locations;
pub mod manifest;
pub mod payload;
pub mod preparation;
pub mod processes;
pub mod progress;
pub mod recovery;
pub mod recovery_service;
pub mod replacement;
pub mod restart;
pub mod runtime;
pub mod service;
#[cfg(feature = "session-updates")]
pub mod session_releases;
pub mod startup;
pub mod storage;
pub mod transport;
#[cfg(windows)]
mod windows;

use sylvia_base::CodedError;

/// A stable updater outcome. Messages never contain submitted values or credentials. The owner
/// replies with its code and message; local diagnostics records it as `OtherError`.
pub fn update_error(code: &str, message: &str) -> CodedError {
    CodedError::new(code, message).with_error_type("UpdateError")
}
