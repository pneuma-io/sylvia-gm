// Global focus is safe only when every launch selects the default installed dataset.
// Portable and explicit datasets use the owner's existing per-database writer lock.
pub(crate) fn use_installed_focus(portable: bool, explicit_database: bool) -> bool {
    !portable && !explicit_database
}

/// A second start of a portable copy: bring forward a window of the same program (the same
/// executable file) that is already running, as the installed copy's single-instance plugin does.
/// `true` when a window was brought forward.
#[cfg(windows)]
pub(crate) fn focus_running_copy() -> bool {
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    struct Search {
        program: String,
        own: u32,
        found: HWND,
    }

    fn same_program(path: &std::path::Path, program: &str) -> bool {
        std::fs::canonicalize(path)
            .map(|path| path.to_string_lossy().to_lowercase() == program)
            .unwrap_or(false)
    }

    unsafe extern "system" fn each(window: HWND, search: LPARAM) -> BOOL {
        let search = &mut *(search as *mut Search);
        if IsWindowVisible(window) == 0 {
            return 1;
        }
        let mut process = 0;
        GetWindowThreadProcessId(window, &mut process);
        if process == 0 || process == search.own {
            return 1;
        }
        let mut title = [0_u16; 64];
        let length = GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32).max(0) as usize;
        if !String::from_utf16_lossy(&title[..length]).starts_with("Sylvia GM") {
            return 1;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if handle.is_null() {
            return 1;
        }
        let mut path = [0_u16; 32_768];
        let mut size = path.len() as u32;
        let named = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut size) != 0;
        CloseHandle(handle);
        if named {
            use std::os::windows::ffi::OsStringExt;
            let path = std::path::PathBuf::from(std::ffi::OsString::from_wide(&path[..size as usize]));
            if same_program(&path, &search.program) {
                search.found = window;
                return 0;
            }
        }
        1
    }

    let Some(program) = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .ok()
        .map(|path| path.to_string_lossy().to_lowercase())
    else {
        return false;
    };
    let mut search = Search { program, own: std::process::id(), found: std::ptr::null_mut() };
    unsafe {
        EnumWindows(Some(each), &mut search as *mut Search as LPARAM);
        if search.found.is_null() {
            return false;
        }
        if IsIconic(search.found) != 0 {
            ShowWindow(search.found, SW_RESTORE);
        }
        SetForegroundWindow(search.found) != 0
    }
}

/// On Linux the player is told instead.
#[cfg(not(windows))]
pub(crate) fn focus_running_copy() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::use_installed_focus;

    #[test]
    fn ordinary_installed_relaunch_keeps_focus_behavior() {
        assert!(use_installed_focus(false, false));
    }

    #[test]
    fn portable_and_explicit_launches_cannot_redirect_to_installed_dataset() {
        assert!(!use_installed_focus(true, false));
        assert!(!use_installed_focus(false, true));
        assert!(!use_installed_focus(true, true));
    }
}
