//! Text exchange with the clipboard of the operating system.

#[cfg(windows)]
mod system {
    use std::ffi::c_void;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetActiveWindow() -> *mut c_void;
        fn OpenClipboard(window: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
        fn SetClipboardData(format: u32, memory: *mut c_void) -> *mut c_void;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalAlloc(flags: u32, size: usize) -> *mut c_void;
        fn GlobalFree(memory: *mut c_void) -> *mut c_void;
        fn GlobalLock(memory: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(memory: *mut c_void) -> i32;
        fn GlobalSize(memory: *mut c_void) -> usize;
    }

    const UTF16: u32 = 13;
    const MOVEABLE: u32 = 2;

    /// Another program may hold the clipboard for a moment.
    fn open(owner: *mut c_void) -> bool {
        (0..5).any(|_| {
            // SAFETY: the owner is null or a window of this thread. Every success is paired with
            // CloseClipboard.
            let opened = unsafe { OpenClipboard(owner) } != 0;
            if !opened {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            opened
        })
    }

    pub fn read() -> Option<String> {
        if !open(std::ptr::null_mut()) {
            return None;
        }
        // SAFETY: the clipboard is open until the copy is done, the lock keeps the memory in
        // place, and no more than its own size is read.
        unsafe {
            let memory = GetClipboardData(UTF16);
            let data = if memory.is_null() {
                std::ptr::null_mut()
            } else {
                GlobalLock(memory)
            };
            let text = (!data.is_null()).then(|| {
                let units = std::slice::from_raw_parts(data.cast::<u16>(), GlobalSize(memory) / 2);
                let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
                let text = String::from_utf16_lossy(&units[..end]);
                GlobalUnlock(memory);
                text
            });
            CloseClipboard();
            text
        }
    }

    /// Movable memory with the text, which the caller has to pass on or free.
    fn memory(text: &str) -> Option<*mut c_void> {
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        // SAFETY: the new memory is large enough for the copy and is freed if it cannot be locked.
        unsafe {
            let memory = GlobalAlloc(MOVEABLE, units.len() * 2);
            if memory.is_null() {
                return None;
            }
            let data = GlobalLock(memory);
            if data.is_null() {
                GlobalFree(memory);
                return None;
            }
            std::ptr::copy_nonoverlapping(units.as_ptr(), data.cast::<u16>(), units.len());
            GlobalUnlock(memory);
            Some(memory)
        }
    }

    /// Replaces the clipboard. Windows only accepts new contents from a window that owns it, so
    /// nothing is cleared without one, or before the new contents are ready.
    fn write_as(owner: *mut c_void, text: &str) -> bool {
        if owner.is_null() {
            return false;
        }
        let Some(memory) = memory(text) else {
            return false;
        };
        // SAFETY: the clipboard is open for `owner` until CloseClipboard. The system owns the
        // memory once it was accepted; otherwise it is freed here.
        unsafe {
            if !open(owner) {
                GlobalFree(memory);
                return false;
            }
            let taken = EmptyClipboard() != 0 && !SetClipboardData(UTF16, memory).is_null();
            CloseClipboard();
            if !taken {
                GlobalFree(memory);
            }
            taken
        }
    }

    pub fn write(text: &str) {
        // SAFETY: has no requirements. The editor copies while one of its windows is active.
        let owner = unsafe { GetActiveWindow() };
        if !write_as(owner, text) {
            log::warn!("The text could not be copied to the clipboard.");
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[link(name = "user32")]
        unsafe extern "system" {
            fn CreateWindowStationW(
                name: *const u16,
                flags: u32,
                access: u32,
                security: *const c_void,
            ) -> *mut c_void;
            fn SetProcessWindowStation(station: *mut c_void) -> i32;
            fn CreateDesktopW(
                name: *const u16,
                device: *const u16,
                mode: *const c_void,
                flags: u32,
                access: u32,
                security: *const c_void,
            ) -> *mut c_void;
            fn SetThreadDesktop(desktop: *mut c_void) -> i32;
            fn CreateWindowExW(
                extended: u32,
                class: *const u16,
                title: *const u16,
                style: u32,
                x: i32,
                y: i32,
                width: i32,
                height: i32,
                parent: *mut c_void,
                menu: *mut c_void,
                instance: *mut c_void,
                extra: *mut c_void,
            ) -> *mut c_void;
        }

        fn wide(text: &str) -> Vec<u16> {
            text.encode_utf16().chain([0]).collect()
        }

        /// Runs alone, as it moves the whole process to a window station with a clipboard of its
        /// own. The clipboard of the user is not touched.
        #[test]
        #[ignore = "changes the window station of the process"]
        fn text_replaces_the_clipboard_only_with_an_owner() {
            use std::ptr::{null, null_mut};
            const ALL: u32 = 0x1000_0000;
            // SAFETY: all strings end with zero and outlive the calls.
            let owner = unsafe {
                let station = CreateWindowStationW(null(), 0, ALL, null());
                assert!(!station.is_null() && SetProcessWindowStation(station) != 0);
                let name = wide("cairn-test");
                let desktop = CreateDesktopW(name.as_ptr(), null(), null(), 0, ALL, null());
                assert!(!desktop.is_null() && SetThreadDesktop(desktop) != 0);
                let class = wide("STATIC");
                let none = null_mut();
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    null(),
                    0,
                    0,
                    0,
                    1,
                    1,
                    none,
                    none,
                    none,
                    none,
                )
            };
            assert!(!owner.is_null());
            assert!(write_as(owner, "first"));
            assert_eq!(read().as_deref(), Some("first"));
            assert!(!write_as(null_mut(), "lost"));
            assert_eq!(read().as_deref(), Some("first"), "the old text stays");
            assert!(write_as(owner, "Zażółć gęślą jaźń"));
            assert_eq!(read().as_deref(), Some("Zażółć gęślą jaźń"));
        }
    }
}

#[cfg(not(windows))]
mod system {
    pub fn read() -> Option<String> {
        None
    }

    pub fn write(_: &str) {}
}

pub use system::read;

pub struct Clipboard;

impl rimgui_winit::Clipboard for Clipboard {
    fn get_text(&mut self) -> Option<String> {
        // The text fields of the editor have single lines, except for the code editor.
        system::read().map(|t| t.replace("\r\n", "\n"))
    }

    fn set_text(&mut self, text: &str) {
        system::write(text);
    }
}
