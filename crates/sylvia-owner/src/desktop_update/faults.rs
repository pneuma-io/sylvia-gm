//! A test-only fault plan for the desktop update's file operations (the `fault-plan` feature).
//!
//! Python's tests reach their failure cases by monkeypatching a handful of primitives: a module's
//! `os.replace`, `_copy`, `Path.unlink`, `shutil.disk_usage` and `atomic_receipt`. Each of those
//! primitives has one named check at its Rust call site (`installed.replace`, `replacement.copy`,
//! ...). Without the feature every check is an inline no-op and nothing else here exists, so the
//! shipped owner is unchanged; `docs/rust-port/check.sh` refuses the feature in the shipped graph.
//!
//! With the feature, a vector test arms a plan (`arm`). Each entry names a point and a path
//! filter inside that test's own folder, lets a number of matching calls through, then fails the
//! next ones (once, or until the plan is dropped), as the Python generator's wrappers do. An entry
//! may also leave a partial file before failing, write a file just after a matching call succeeds,
//! or report a volume's free space. The plan is process-global, because the helper and preparation
//! code may run on another thread; arming holds a lock until the plan is dropped, so plans never
//! overlap, and dropping clears it even when a test panics.

use std::path::Path;

/// Before a primitive runs: the planned failure, if one matches.
#[inline]
#[allow(unused_variables)]
pub fn before(point: &str, source: Option<&Path>, target: &Path) -> std::io::Result<()> {
    #[cfg(feature = "fault-plan")]
    return plan::fail(point, source, target, false);
    #[cfg(not(feature = "fault-plan"))]
    Ok(())
}

/// After a primitive succeeded: a planned late failure (a lost acknowledgement), or a planned
/// change to another file, if one matches.
#[inline]
#[allow(unused_variables)]
pub fn after(point: &str, source: Option<&Path>, target: &Path) -> std::io::Result<()> {
    #[cfg(feature = "fault-plan")]
    {
        plan::fail(point, source, target, true)?;
        plan::after(point, source, target);
    }
    Ok(())
}

/// A volume's free space as the plan reports it (the actual value when nothing matches).
#[inline]
#[allow(unused_variables)]
pub fn free_space(point: &str, path: &Path, actual: u64) -> u64 {
    #[cfg(feature = "fault-plan")]
    return plan::free_space(point, path, actual);
    #[cfg(not(feature = "fault-plan"))]
    actual
}

/// `atomic_receipt(path, value)` behind the named check.
pub fn receipt(point: &str, path: &Path, value: &sylvia_base::Json) -> sylvia_base::CodedResult<()> {
    // A fault may name the phase of the receipt being written (the journal's `phase`).
    #[cfg(feature = "fault-plan")]
    let _phase = plan::Phase::set(value.get("phase").and_then(sylvia_base::Json::as_str));
    before(point, None, path).map_err(|error| super::storage::os_error(&error))?;
    super::storage::atomic_receipt(path, value)?;
    after(point, None, path).map_err(|error| super::storage::os_error(&error))
}

/// `os.replace(source, target)` behind the named check.
pub fn rename(point: &str, source: &Path, target: &Path) -> sylvia_base::CodedResult<()> {
    before(point, Some(source), target).map_err(|error| super::storage::os_error(&error))?;
    std::fs::rename(source, target).map_err(|error| super::storage::os_error(&error))?;
    after(point, Some(source), target).map_err(|error| super::storage::os_error(&error))
}

/// `_copy(source, destination, row)` behind the named check.
pub fn copy(
    point: &str,
    source: &Path,
    destination: &Path,
    row: &super::manifest::PayloadFile,
) -> sylvia_base::CodedResult<()> {
    before(point, Some(source), destination).map_err(|error| super::storage::os_error(&error))?;
    super::replacement::copy_file(source, destination, row)?;
    after(point, Some(source), destination).map_err(|error| super::storage::os_error(&error))
}

/// `path.unlink()` behind the named check.
pub fn remove(point: &str, path: &Path) -> sylvia_base::CodedResult<()> {
    before(point, None, path).map_err(|error| super::storage::os_error(&error))?;
    std::fs::remove_file(path).map_err(|error| super::storage::os_error(&error))
}

#[cfg(feature = "fault-plan")]
pub use plan::{arm, Armed, Fault};

#[cfg(feature = "fault-plan")]
mod plan {
    use serde::Deserialize;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, MutexGuard};

    /// One planned fault. Paths are absolute, inside the arming test's folder.
    #[derive(Clone, Debug, Default, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Fault {
        /// The named check, such as `replacement.replace`.
        pub point: String,
        /// Match calls whose source is this path, or under it.
        #[serde(default)]
        pub source: Option<PathBuf>,
        /// Match calls whose target is this path, or under it.
        #[serde(default)]
        pub target: Option<PathBuf>,
        /// The filters match the path exactly, not as a folder.
        #[serde(default)]
        pub exact: bool,
        /// Matching calls let through before the first failure.
        #[serde(default)]
        pub pass: u64,
        /// Failures, after which calls pass again; none fails until the plan is dropped.
        #[serde(default)]
        pub times: Option<u64>,
        /// `os` (a plain OSError), `permission` (PermissionError) or `exdev` (another volume).
        #[serde(default)]
        pub error: Option<String>,
        /// Bytes written to the target before failing (an interrupted copy).
        #[serde(default)]
        pub partial: Option<String>,
        /// After a matching call succeeds, write `[path, text]` (a change made right after it).
        #[serde(default)]
        pub after_write: Option<(PathBuf, String)>,
        /// For a free-space point: the free bytes to report.
        #[serde(default)]
        pub free: Option<u64>,
        /// Fail after the primitive has done its work (a lost acknowledgement).
        #[serde(default)]
        pub late: bool,
        /// For a receipt point: match only a receipt whose `phase` is this.
        #[serde(default)]
        pub phase: Option<String>,
    }

    struct Entry {
        fault: Fault,
        seen: u64,
        fired: u64,
    }

    static PLAN: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
    /// The phase of the receipt being written, while its checks run.
    static PHASE: Mutex<Option<String>> = Mutex::new(None);

    /// Sets the receipt phase for its checks; dropping it clears the phase.
    pub struct Phase;

    impl Phase {
        pub fn set(phase: Option<&str>) -> Self {
            *PHASE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = phase.map(str::to_owned);
            Phase
        }
    }

    impl Drop for Phase {
        fn drop(&mut self) {
            *PHASE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
    }
    static ARMED: Mutex<()> = Mutex::new(());

    /// An armed plan; dropping it clears the plan and lets the next test arm one.
    pub struct Armed {
        _turn: MutexGuard<'static, ()>,
    }

    impl Drop for Armed {
        fn drop(&mut self) {
            plan().clear();
        }
    }

    fn plan() -> MutexGuard<'static, Vec<Entry>> {
        PLAN.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Arm `faults` until the returned value is dropped. Every fault needs a path filter, so it
    /// cannot touch another test's files.
    pub fn arm(faults: Vec<Fault>) -> Armed {
        let turn = ARMED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for fault in &faults {
            assert!(
                fault.source.is_some() || fault.target.is_some(),
                "fault {} has no path filter",
                fault.point
            );
        }
        *plan() = faults.into_iter().map(|fault| Entry { fault, seen: 0, fired: 0 }).collect();
        Armed { _turn: turn }
    }

    /// A path without Windows' `\\?\` prefix, so a filter matches however the caller spelled it.
    fn plain(path: &Path) -> PathBuf {
        let text = path.to_string_lossy();
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
    }

    fn matches(fault: &Fault, point: &str, source: Option<&Path>, target: &Path) -> bool {
        let fits = |filter: &Option<PathBuf>, path: Option<&Path>| match (filter, path) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(filter), Some(path)) => {
                let (filter, path) = (plain(filter), plain(path));
                if fault.exact {
                    path == filter
                } else {
                    path.starts_with(&filter)
                }
            }
        };
        let phase = fault.phase.as_ref().is_none_or(|wanted| {
            PHASE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_deref()
                == Some(wanted.as_str())
        });
        fault.point == point && phase && fits(&fault.source, source) && fits(&fault.target, Some(target))
    }

    fn error(kind: Option<&str>, point: &str) -> std::io::Error {
        let message = format!("fault plan: {point}");
        match kind {
            Some("permission") => std::io::Error::new(std::io::ErrorKind::PermissionDenied, message),
            // EXDEV on Linux, ERROR_NOT_SAME_DEVICE on Windows: what a cross-volume rename returns.
            Some("exdev") => std::io::Error::from_raw_os_error(if cfg!(windows) { 17 } else { 18 }),
            _ => std::io::Error::other(message),
        }
    }

    pub(super) fn fail(point: &str, source: Option<&Path>, target: &Path, late: bool) -> std::io::Result<()> {
        let mut plan = plan();
        for entry in plan.iter_mut() {
            let fault = &entry.fault;
            if fault.late != late
                || fault.free.is_some()
                || fault.after_write.is_some()
                || !matches(fault, point, source, target)
            {
                continue;
            }
            if entry.seen < fault.pass {
                entry.seen += 1;
                continue;
            }
            if fault.times.is_some_and(|times| entry.fired >= times) {
                continue;
            }
            entry.fired += 1;
            if let Some(partial) = &fault.partial {
                let _ = std::fs::write(target, partial);
            }
            return Err(error(fault.error.as_deref(), point));
        }
        Ok(())
    }

    pub(super) fn after(point: &str, source: Option<&Path>, target: &Path) {
        let writes: Vec<(PathBuf, String)> = plan()
            .iter()
            .filter(|entry| matches(&entry.fault, point, source, target))
            .filter_map(|entry| entry.fault.after_write.clone())
            .collect();
        for (path, text) in writes {
            let _ = std::fs::write(path, text);
        }
    }

    pub(super) fn free_space(point: &str, path: &Path, actual: u64) -> u64 {
        plan()
            .iter()
            .find(|entry| entry.fault.free.is_some() && matches(&entry.fault, point, None, path))
            .and_then(|entry| entry.fault.free)
            .unwrap_or(actual)
    }
}
