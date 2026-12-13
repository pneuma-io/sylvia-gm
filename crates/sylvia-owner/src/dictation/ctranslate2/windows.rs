//! Loads the shipped `ctranslate2.dll` by full path before the engine's first call.
//!
//! The owner links the DLL delay-loaded (`build.rs`), and a delay-loaded import is found by name
//! on the standard search path, which never includes a packaged build's `resources\native`.
//! Loading it here first, by full path, puts the module in the process under its name, so the
//! delay-load finds it already loaded; `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR` resolves its
//! `libiomp5md.dll` beside it. No process-wide search path changes.
//!
//! Rule 9 module, Windows only, behind the `dictation` feature. One call: `LoadLibraryExW` with
//! the DLL's full path and `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32`;
//! never freed.
#![expect(unsafe_code, reason = "the platform calls this module makes through FFI")]

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::System::LibraryLoader::{
    LoadLibraryExW, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

/// The engine library's file name.
pub const LIBRARY: &str = "ctranslate2.dll";

/// Windows refused to load the library (missing, or a dependency beside it is missing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadError;

/// Load `LIBRARY` from `folder` and keep it loaded for the life of the process. Check the files
/// first (`engine::verify`); loading again only adds a reference.
pub fn load(folder: &Path) -> Result<(), LoadError> {
    // The search flags need a full path: resolve a relative folder first.
    let folder = std::path::absolute(folder).map_err(|_| LoadError)?;
    let path: Vec<u16> = OsStr::new(&folder.join(LIBRARY)).encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: `path` is a NUL-terminated UTF-16 full path that outlives the call; the flags only
    // restrict where dependencies are searched. The module is never freed.
    let module = unsafe {
        LoadLibraryExW(
            path.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return Err(LoadError);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_library_is_refused() {
        let folder = std::env::temp_dir().join("sylvia-no-ctranslate2-here");
        assert_eq!(load(&folder), Err(LoadError));
    }

    /// Needs `SYLVIA_DICTATION_NATIVE_DIR` (see the dictation check in docs/rust-port/README.md).
    /// The folder is not on `PATH`: the library and its `libiomp5md.dll` load from it by path.
    #[test]
    #[ignore = "needs SYLVIA_DICTATION_NATIVE_DIR with the shipped ctranslate2.dll"]
    fn the_shipped_library_loads_by_full_path() {
        let folder = std::env::var_os("SYLVIA_DICTATION_NATIVE_DIR").expect("SYLVIA_DICTATION_NATIVE_DIR");
        assert_eq!(load(Path::new(&folder)), Ok(()));
    }
}
