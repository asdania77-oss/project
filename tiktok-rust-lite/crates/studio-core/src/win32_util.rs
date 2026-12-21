//! Small RAII and UTF-16 helpers for Win32 FFI calls shared across `studio-core`.

#[cfg(target_os = "windows")]
use std::ffi::c_void;
#[cfg(target_os = "windows")]
use std::os::windows::ffi::OsStrExt;
#[cfg(target_os = "windows")]
use std::path::Path;

/// Encodes a Rust string slice as a null-terminated UTF-16 buffer suitable for Win32 `*W` APIs.
#[cfg(target_os = "windows")]
pub fn wide_null_str(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Encodes an OS path as a null-terminated UTF-16 buffer suitable for Win32 `*W` APIs.
#[cfg(target_os = "windows")]
pub fn wide_null_path(p: &Path) -> Vec<u16> {
    p.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(h_object: *mut c_void) -> i32;
}

/// RAII wrapper around a Win32 kernel `HANDLE` closed via `CloseHandle` on drop.
#[cfg(target_os = "windows")]
pub struct OwnedKernelHandle(*mut c_void);

#[cfg(target_os = "windows")]
impl OwnedKernelHandle {
    /// Wraps a raw Win32 handle, returning `None` for null or `INVALID_HANDLE_VALUE` (`-1`).
    ///
    /// # Safety
    /// Caller must transfer sole ownership of a valid Win32 kernel handle that is safe to close
    /// with `CloseHandle` exactly once.
    pub unsafe fn from_raw(raw: *mut c_void) -> Option<Self> {
        let invalid = (-1isize) as *mut c_void;
        if raw.is_null() || raw == invalid {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub fn as_raw(&self) -> *mut c_void {
        self.0
    }
}

#[cfg(target_os = "windows")]
impl Drop for OwnedKernelHandle {
    fn drop(&mut self) {
        // SAFETY: `OwnedKernelHandle::from_raw` guarantees `self.0` is a valid owned Win32 kernel
        // handle (neither null nor `INVALID_HANDLE_VALUE`), and `Drop` runs at most once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
