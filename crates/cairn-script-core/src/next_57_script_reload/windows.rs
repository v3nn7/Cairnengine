//! Windows adapter for trusted, locally built Cairn SDK cdylibs.
//! Each generation and entity gets a distinct sibling file, as in Play Mode.

use super::{Commit, Module, ReloadError, ScriptSlot, StateLayout, StatePolicy};
use crate::scripting::{ScriptTickContext, ScriptTransformDelta, ScriptVTable};
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicU64, Ordering};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(handle: *mut c_void, name: *const u8) -> *mut c_void;
    fn FreeLibrary(handle: *mut c_void) -> i32;
}

struct CopyPath(PathBuf);

impl CopyPath {
    fn write(path: &Path, image: &[u8]) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::path::absolute(path)?;
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = path.with_file_name(format!(".cairn57_{}_{n}.dll", std::process::id()));
            let mut file = match File::create_new(&name) {
                Ok(file) => file,
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            };
            let owned = Self(name);
            let result = file.write_all(image);
            drop(file);
            result?;
            return Ok(owned);
        }
    }
}

impl Drop for CopyPath {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

struct Library {
    handle: NonNull<c_void>,
    _copy: CopyPath,
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: the sole LoadLibraryExW reference is held until after destroy.
        unsafe { FreeLibrary(self.handle.as_ptr()) };
        // The sibling can now be removed by CopyPath::drop.
    }
}

type Save = unsafe extern "C" fn(u64, *mut u8, usize) -> usize;
type Restore = unsafe extern "C" fn(u64, *const u8, usize) -> i32;

struct Hooks {
    layout: StateLayout,
    save: Save,
    restore: Restore,
}

/// Owned SDK image. The private constructor prevents detaching callbacks
/// from the corresponding loaded library.
pub struct NativeDll {
    table: ScriptVTable,
    hooks: Option<Hooks>,
    _library: Library,
}

impl ScriptSlot<NativeDll> {
    /// Poll a compiled Cairn script at a frame boundary on the main thread.
    ///
    /// # Safety
    /// Only load trusted images and dependencies from a trusted directory.
    /// Every present export must implement its documented C signature and
    /// obey the isolation, buffer and teardown contracts in INTEGRATION.md.
    /// In particular DllMain and callbacks must not unwind or retain pointers.
    pub unsafe fn try_reload_dll(
        &mut self,
        frame: &[ScriptTickContext],
        policy: StatePolicy,
    ) -> Result<Option<Commit>, ReloadError> {
        let path = self.path.clone();
        self.try_reload(frame, policy, |_, image| {
            // SAFETY: caller guarantees trusted SDK code for all staged copies.
            unsafe { NativeDll::load(&path, image) }
        })
    }
}

impl NativeDll {
    unsafe fn load(path: &Path, image: &[u8]) -> Result<Self, String> {
        let copy = CopyPath::write(path, image).map_err(|e| format!("stage DLL: {e}"))?;
        let wide: Vec<u16> = copy.0.as_os_str().encode_wide().chain([0]).collect();
        const SEARCH_DLL_LOAD_DIR: u32 = 0x100;
        const SEARCH_DEFAULT_DIRS: u32 = 0x1000;
        // SAFETY: absolute, NUL-terminated path to a fresh trusted sibling.
        let handle = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                ptr::null_mut(),
                SEARCH_DLL_LOAD_DIR | SEARCH_DEFAULT_DIRS,
            )
        };
        let handle = NonNull::new(handle)
            .ok_or_else(|| format!("LoadLibraryExW: {}", io::Error::last_os_error()))?;
        let library = Library {
            handle,
            _copy: copy,
        };

        macro_rules! symbol {
            ($name:expr, $ty:ty) => {{
                // SAFETY: a live module and a static NUL-terminated C name.
                let addr = unsafe { GetProcAddress(handle.as_ptr(), $name.as_ptr().cast()) };
                // SAFETY: the trusted module must use the specified export type.
                // None of these pointers outlive the Library retained below.
                NonNull::new(addr)
                    .map(|p| unsafe { std::mem::transmute::<*mut c_void, $ty>(p.as_ptr()) })
            }};
        }

        // The SDK exports individual symbols. The editor's older code-panel
        // templates instead return the SDK vtable (not ScriptHostVTable).
        let table = if let Some(version) =
            symbol!(c"cairn_script_abi_version", extern "C" fn() -> u32)
        {
            ScriptVTable {
                abi_version: version(),
                on_start: symbol!(c"cairn_on_start", extern "C" fn(u64)),
                on_update: symbol!(
                    c"cairn_on_update",
                    extern "C" fn(ScriptTickContext) -> ScriptTransformDelta
                ),
                on_destroy: symbol!(c"cairn_on_destroy", extern "C" fn(u64)),
            }
        } else if let Some(get) = symbol!(c"cairn_script_vtable", extern "C" fn() -> ScriptVTable) {
            get()
        } else {
            return Err("missing cairn_script_abi_version or cairn_script_vtable".into());
        };
        // Do not invoke state exports until the SDK contract has been checked.
        if !table.is_compatible() || table.on_update.is_none() {
            return Err(format!(
                "invalid SDK ABI {} or missing cairn_on_update",
                table.abi_version
            ));
        }

        let hooks = match (
            symbol!(c"cairn_reload_layout_v1", extern "C" fn() -> StateLayout),
            symbol!(c"cairn_reload_save_v1", Save),
            symbol!(c"cairn_reload_restore_v1", Restore),
        ) {
            (None, None, None) => None,
            (Some(layout), Some(save), Some(restore)) => Some(Hooks {
                layout: layout(),
                save,
                restore,
            }),
            _ => return Err("incomplete cairn_reload_*_v1 state exports".into()),
        };
        Ok(Self {
            table,
            hooks,
            _library: library,
        })
    }
}

impl Module for NativeDll {
    fn vtable(&self) -> &ScriptVTable {
        &self.table
    }

    fn layout(&self) -> Option<StateLayout> {
        self.hooks.as_ref().map(|h| h.layout)
    }

    fn save(&self, id: u64, out: &mut [u8]) -> Result<(), String> {
        let hooks = self.hooks.as_ref().ok_or("missing state export")?;
        // SAFETY: the buffer is writable for exactly len bytes during this call.
        let written = unsafe { (hooks.save)(id, out.as_mut_ptr(), out.len()) };
        if written != out.len() {
            return Err(format!("saved {written} bytes, expected {}", out.len()));
        }
        Ok(())
    }

    fn restore(&mut self, id: u64, bytes: &[u8]) -> Result<(), String> {
        let hooks = self.hooks.as_ref().ok_or("missing state import")?;
        // SAFETY: the immutable buffer is valid for this synchronous call.
        let status = unsafe { (hooks.restore)(id, bytes.as_ptr(), bytes.len()) };
        if status != 0 {
            return Err(format!("restore status {status}"));
        }
        Ok(())
    }
}
