//! Run the calling thread at idle priority, for background work that must leave the CPU to the
//! player (the runtime warm-up). Only the calling thread changes: on Windows through
//! `SetThreadPriority`, and on Linux through `setpriority(PRIO_PROCESS, 0)`, which there sets
//! the calling thread's nice value (the nice value is per thread on Linux). Elsewhere it does
//! nothing. A failure leaves the thread at its normal priority: the work still runs, only less
//! politely.

/// Lower the calling thread to idle priority. Returns whether it was lowered.
pub fn lower_current_thread() -> bool {
    imp::lower_current_thread()
}

// The one Windows call needs `unsafe`; nothing else here does.
#[cfg(windows)]
#[expect(unsafe_code, reason = "the platform calls this code makes through FFI")]
mod imp {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_IDLE};

    pub(crate) fn lower_current_thread() -> bool {
        // SAFETY: GetCurrentThread returns a pseudo-handle for this thread, valid for the call.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_IDLE) != 0 }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    /// The lowest priority a nice value gives.
    const IDLE_NICE: i32 = 19;

    pub(crate) fn lower_current_thread() -> bool {
        rustix::process::setpriority_process(None, IDLE_NICE).is_ok()
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    pub(crate) fn lower_current_thread() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    #[test]
    fn only_the_calling_thread_is_lowered() {
        let before = rustix::process::getpriority_process(None).unwrap();
        let inside = std::thread::spawn(|| {
            assert!(super::lower_current_thread());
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
            assert!(super::lower_current_thread());
            unsafe { GetThreadPriority(GetCurrentThread()) }
        })
        .join()
        .unwrap();
        assert_eq!(inside, THREAD_PRIORITY_IDLE);
        assert_eq!(unsafe { GetThreadPriority(GetCurrentThread()) }, before);
    }
}
