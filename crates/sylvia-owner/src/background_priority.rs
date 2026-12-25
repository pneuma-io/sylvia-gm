//! Run the calling thread at idle priority, for background work that must leave the CPU to the
//! player (the runtime warm-up), and raise it back when the player comes to need that work.
//!
//! Only the calling thread changes: on Windows through `SetThreadPriority`, and on Linux through
//! `setpriority(PRIO_PROCESS, tid)`, which there sets one thread's nice value (the nice value is
//! per thread on Linux). Elsewhere nothing changes. A failure leaves the thread at its normal
//! priority: the work still runs, only less politely.
//!
//! Raising works on Windows. On Linux an ordinary user can't lower a nice value again (that needs
//! `CAP_SYS_NICE` or a raised `RLIMIT_NICE`), so a raise there usually fails, and says so.

/// Lower the calling thread to idle priority. Returns what raises it back and lowers it again,
/// or `None` when it was not lowered.
pub fn lower_current_thread() -> Option<Lowered> {
    imp::lower_current_thread().map(Lowered)
}

/// One lowered thread, which any thread can raise back to the priority it had and lower again.
/// Use it only while that thread runs: on Linux the thread is named by its id, which a later
/// thread can reuse.
pub struct Lowered(imp::Lowered);

impl Lowered {
    /// Put the thread back to the priority it had before it was lowered. Returns whether it is
    /// there now.
    pub fn raise(&self) -> bool {
        self.0.raise()
    }

    /// Put the thread at idle priority again. Returns whether it is there now.
    pub fn lower(&self) -> bool {
        self.0.lower()
    }
}

// The Windows calls need `unsafe`; nothing else here does.
#[cfg(windows)]
#[expect(unsafe_code, reason = "the platform calls this code makes through FFI")]
mod imp {
    use windows_sys::Win32::Foundation::{CloseHandle, DuplicateHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_IDLE,
        THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_LIMITED_INFORMATION,
    };

    /// What GetThreadPriority returns when it fails (`THREAD_PRIORITY_ERROR_RETURN`, MAXLONG).
    const PRIORITY_UNKNOWN: i32 = i32::MAX;

    /// A real handle to the lowered thread (the pseudo-handle names only the calling thread), and
    /// the priority it had. The handle keeps the thread object, so a raise after the thread ended
    /// changes nothing else.
    pub(crate) struct Lowered {
        thread: HANDLE,
        before: i32,
    }

    // SAFETY: a thread handle may be used and closed from any thread.
    unsafe impl Send for Lowered {}
    // SAFETY: `raise` only reads the handle; SetThreadPriority may be called concurrently.
    unsafe impl Sync for Lowered {}

    pub(crate) fn lower_current_thread() -> Option<Lowered> {
        // SAFETY: GetCurrentThread and GetCurrentProcess return pseudo-handles valid in this
        // thread; DuplicateHandle writes a new handle to `thread`, which `Lowered` closes.
        unsafe {
            let before = GetThreadPriority(GetCurrentThread());
            if before == PRIORITY_UNKNOWN {
                return None;
            }
            let mut thread: HANDLE = std::ptr::null_mut();
            let duplicated = DuplicateHandle(
                GetCurrentProcess(),
                GetCurrentThread(),
                GetCurrentProcess(),
                &mut thread,
                THREAD_SET_LIMITED_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION,
                0,
                0,
            );
            if duplicated == 0 {
                return None;
            }
            let lowered = Lowered { thread, before };
            (SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_IDLE) != 0).then_some(lowered)
        }
    }

    impl Lowered {
        pub(crate) fn raise(&self) -> bool {
            // SAFETY: `thread` is a live handle with THREAD_SET_LIMITED_INFORMATION access.
            unsafe { SetThreadPriority(self.thread, self.before) != 0 }
        }

        pub(crate) fn lower(&self) -> bool {
            // SAFETY: as in `raise`.
            unsafe { SetThreadPriority(self.thread, THREAD_PRIORITY_IDLE) != 0 }
        }
    }

    impl Drop for Lowered {
        fn drop(&mut self) {
            // SAFETY: `thread` came from DuplicateHandle and is closed only here.
            unsafe { CloseHandle(self.thread) };
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use rustix::process::{getpriority_process, setpriority_process, Pid};

    /// The lowest priority a nice value gives.
    const IDLE_NICE: i32 = 19;

    /// The lowered thread's id and the nice value it had.
    pub(crate) struct Lowered {
        thread: Pid,
        before: i32,
    }

    pub(crate) fn lower_current_thread() -> Option<Lowered> {
        let before = getpriority_process(None).ok()?;
        setpriority_process(None, IDLE_NICE).ok()?;
        Some(Lowered { thread: rustix::thread::gettid(), before })
    }

    impl Lowered {
        pub(crate) fn raise(&self) -> bool {
            setpriority_process(Some(self.thread), self.before).is_ok()
        }

        pub(crate) fn lower(&self) -> bool {
            setpriority_process(Some(self.thread), IDLE_NICE).is_ok()
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    pub(crate) struct Lowered;

    pub(crate) fn lower_current_thread() -> Option<Lowered> {
        None
    }

    impl Lowered {
        pub(crate) fn raise(&self) -> bool {
            false
        }

        pub(crate) fn lower(&self) -> bool {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    #[test]
    fn only_the_calling_thread_is_lowered() {
        let before = rustix::process::getpriority_process(None).unwrap();
        let inside = std::thread::spawn(|| {
            assert!(super::lower_current_thread().is_some());
            rustix::process::getpriority_process(None).unwrap()
        })
        .join()
        .unwrap();
        assert_eq!(inside, 19);
        assert_eq!(rustix::process::getpriority_process(None).unwrap(), before);
    }

    #[cfg(windows)]
    #[expect(unsafe_code, reason = "the platform calls this code makes through FFI")]
    #[test]
    fn only_the_calling_thread_is_lowered() {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_IDLE,
        };
        // SAFETY: pseudo-handles of the calling threads, valid for each call.
        let before = unsafe { GetThreadPriority(GetCurrentThread()) };
        let inside = std::thread::spawn(|| {
            assert!(super::lower_current_thread().is_some());
            unsafe { GetThreadPriority(GetCurrentThread()) }
        })
        .join()
        .unwrap();
        assert_eq!(inside, THREAD_PRIORITY_IDLE);
        assert_eq!(unsafe { GetThreadPriority(GetCurrentThread()) }, before);
    }

    #[cfg(windows)]
    #[expect(unsafe_code, reason = "the platform calls this code makes through FFI")]
    #[test]
    fn another_thread_raises_a_lowered_thread_back() {
        use std::sync::mpsc::channel;
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_IDLE,
        };
        let (lowered, raise) = channel();
        let (raised, check) = channel::<()>();
        let (priority, seen) = channel();
        let worker = std::thread::spawn(move || {
            // SAFETY: the pseudo-handle of this thread, valid for each call.
            let before = unsafe { GetThreadPriority(GetCurrentThread()) };
            lowered.send(super::lower_current_thread().expect("lowered")).unwrap();
            priority.send(unsafe { GetThreadPriority(GetCurrentThread()) }).unwrap();
            check.recv().unwrap();
            priority.send(unsafe { GetThreadPriority(GetCurrentThread()) }).unwrap();
            before
        });
        let handle = raise.recv().unwrap();
        assert_eq!(seen.recv().unwrap(), THREAD_PRIORITY_IDLE);
        assert!(handle.raise());
        raised.send(()).unwrap();
        let after = seen.recv().unwrap();
        assert_eq!(after, worker.join().unwrap());
    }

    /// On Linux the raise is tried; an ordinary user is refused, which the raise reports.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_raise_reports_whether_the_thread_is_back() {
        use std::sync::mpsc::channel;
        let (lowered, raise) = channel();
        let (raised, check) = channel::<()>();
        let (nice, seen) = channel();
        let worker = std::thread::spawn(move || {
            let before = rustix::process::getpriority_process(None).unwrap();
            lowered.send(super::lower_current_thread().expect("lowered")).unwrap();
            check.recv().unwrap();
            nice.send(rustix::process::getpriority_process(None).unwrap()).unwrap();
            before
        });
        let handle = raise.recv().unwrap();
        let back = handle.raise();
        raised.send(()).unwrap();
        let after = seen.recv().unwrap();
        let before = worker.join().unwrap();
        assert_eq!(after == before, back);
        assert!(after == before || after == 19);
    }
}
