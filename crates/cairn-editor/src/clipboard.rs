//! Text exchange with the clipboard of the operating system.

#[cfg(windows)]
mod system {
    use std::ffi::c_void;

    #[link(name = "user32")]
    unsafe extern "system" {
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
    fn open() -> bool {
        (0..5).any(|_| {
            // SAFETY: a null window is allowed. Every success is paired with CloseClipboard.
            let opened = unsafe { OpenClipboard(std::ptr::null_mut()) } != 0;
            if !opened {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            opened
        })
    }

    pub fn read() -> Option<String> {
        if !open() {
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

    pub fn write(text: &str) {
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        if !open() {
            return;
        }
        // SAFETY: the new memory is large enough for the copy. The system owns it once it was
        // accepted; otherwise it is freed here.
        unsafe {
            EmptyClipboard();
            let memory = GlobalAlloc(MOVEABLE, units.len() * 2);
            let data = if memory.is_null() {
                std::ptr::null_mut()
            } else {
                GlobalLock(memory)
            };
            if !data.is_null() {
                std::ptr::copy_nonoverlapping(units.as_ptr(), data.cast::<u16>(), units.len());
                GlobalUnlock(memory);
                if SetClipboardData(UTF16, memory).is_null() {
                    GlobalFree(memory);
                }
            }
            CloseClipboard();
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
