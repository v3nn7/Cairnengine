//! Zero-dependency hot-reloadable native script DLL loader for Play Mode.
//!
//! Copies each compiled `.dll` to a unique temp sibling before loading so
//! Windows never locks the output file in `scripts/out/` when recompiling.

#[cfg(windows)]
use cairn_script_core::scripting::CAIRN_SCRIPT_ABI_VERSION;
use cairn_script_core::scripting::{ScriptTickContext, ScriptTransformDelta};
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(windows)]
static DLL_LOAD_SEQ: AtomicU64 = AtomicU64::new(0);

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn FreeLibrary(h_lib_module: *mut std::ffi::c_void) -> i32;
}

/// Function signatures resolved from a compiled `cairn-sdk` script DLL.
#[cfg(windows)]
type AbiVersionFn = unsafe extern "C" fn() -> u32;
type OnStartFn = unsafe extern "C" fn(entity_id: u64);
type OnUpdateFn = unsafe extern "C" fn(ctx: ScriptTickContext) -> ScriptTransformDelta;
type OnDestroyFn = unsafe extern "C" fn(entity_id: u64);

/// A loaded native script instance bound to one scene entity during Play Mode.
#[expect(
    dead_code,
    reason = "Native DLL lifecycle is staged; editor runtime uses script workbench"
)]
pub struct LoadedScriptInstance {
    pub entity_id: u64,
    #[allow(dead_code)]
    pub script_name: String,
    #[cfg(windows)]
    handle: *mut std::ffi::c_void,
    #[cfg(windows)]
    temp_copy: PathBuf,
    on_start: Option<OnStartFn>,
    on_update: Option<OnUpdateFn>,
    on_destroy: Option<OnDestroyFn>,
}

// Script handles are created, ticked, and dropped exclusively on the main editor thread.
unsafe impl Send for LoadedScriptInstance {}

impl LoadedScriptInstance {
    /// Copies `dll_path` to a temporary file and resolves `cairn-sdk` C-ABI symbols.
    #[cfg(windows)]
    #[expect(
        dead_code,
        reason = "Native DLL loading awaits editor play lifecycle integration"
    )]
    pub fn load(entity_id: u64, script_name: String, dll_path: &Path) -> Result<Self, String> {
        use std::ffi::CString;
        use std::os::windows::ffi::OsStrExt;

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut std::ffi::c_void;
            fn GetProcAddress(
                h_module: *mut std::ffi::c_void,
                lp_proc_name: *const u8,
            ) -> *mut std::ffi::c_void;
        }

        if !dll_path.is_file() {
            return Err(format!("Script DLL not found: {}", dll_path.display()));
        }

        let seq = DLL_LOAD_SEQ.fetch_add(1, Ordering::Relaxed);
        let temp_copy = dll_path.with_file_name(format!(
            ".{}.play_{}_{}.dll",
            script_name,
            std::process::id(),
            seq
        ));
        std::fs::copy(dll_path, &temp_copy)
            .map_err(|e| format!("Failed to stage script DLL: {e}"))?;

        let wide: Vec<u16> = temp_copy
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let handle = unsafe { LoadLibraryW(wide.as_ptr()) };
        if handle.is_null() {
            let _ = std::fs::remove_file(&temp_copy);
            return Err(format!("LoadLibraryW failed for {}", dll_path.display()));
        }

        unsafe {
            let get_sym = |name: &str| -> *mut std::ffi::c_void {
                let c = CString::new(name).unwrap();
                GetProcAddress(handle, c.as_ptr() as *const u8)
            };

            let abi_ptr = get_sym("cairn_script_abi_version");
            if !abi_ptr.is_null() {
                let abi_fn: AbiVersionFn = std::mem::transmute(abi_ptr);
                let abi = abi_fn();
                if abi != CAIRN_SCRIPT_ABI_VERSION {
                    FreeLibrary(handle);
                    let _ = std::fs::remove_file(&temp_copy);
                    return Err(format!(
                        "Script '{script_name}' ABI mismatch: got {abi}, expected {CAIRN_SCRIPT_ABI_VERSION}"
                    ));
                }
            }

            let start_ptr = get_sym("cairn_on_start");
            let update_ptr = get_sym("cairn_on_update");
            let destroy_ptr = get_sym("cairn_on_destroy");

            let on_start = if start_ptr.is_null() {
                None
            } else {
                Some(std::mem::transmute::<*mut std::ffi::c_void, OnStartFn>(
                    start_ptr,
                ))
            };
            let on_update = if update_ptr.is_null() {
                None
            } else {
                Some(std::mem::transmute::<*mut std::ffi::c_void, OnUpdateFn>(
                    update_ptr,
                ))
            };
            let on_destroy = if destroy_ptr.is_null() {
                None
            } else {
                Some(std::mem::transmute::<*mut std::ffi::c_void, OnDestroyFn>(
                    destroy_ptr,
                ))
            };

            Ok(Self {
                entity_id,
                script_name,
                handle,
                temp_copy,
                on_start,
                on_update,
                on_destroy,
            })
        }
    }

    #[cfg(not(windows))]
    #[expect(
        dead_code,
        reason = "Native DLL loading awaits editor play lifecycle integration"
    )]
    pub fn load(_entity_id: u64, script_name: String, _dll_path: &Path) -> Result<Self, String> {
        Err(format!(
            "Dynamic script loading for '{script_name}' is currently implemented on Windows."
        ))
    }

    #[expect(
        dead_code,
        reason = "Native DLL startup awaits editor play lifecycle integration"
    )]
    pub fn call_start(&self) {
        if let Some(f) = self.on_start {
            unsafe { f(self.entity_id) };
        }
    }

    #[expect(
        dead_code,
        reason = "Native DLL updates await editor play lifecycle integration"
    )]
    pub fn call_update(&self, ctx: ScriptTickContext) -> ScriptTransformDelta {
        if let Some(f) = self.on_update {
            unsafe { f(ctx) }
        } else {
            ScriptTransformDelta::default()
        }
    }

    #[expect(
        dead_code,
        reason = "Native DLL cleanup awaits editor play lifecycle integration"
    )]
    pub fn call_destroy(&self) {
        if let Some(f) = self.on_destroy {
            unsafe { f(self.entity_id) };
        }
    }
}

impl Drop for LoadedScriptInstance {
    fn drop(&mut self) {
        self.call_destroy();
        #[cfg(windows)]
        {
            if !self.handle.is_null() {
                unsafe {
                    FreeLibrary(self.handle);
                }
                self.handle = std::ptr::null_mut();
            }
            let _ = std::fs::remove_file(&self.temp_copy);
        }
    }
}

/// Ensures `scripts/out/libcairn_sdk.rlib` exists by compiling the embedded SDK source if needed.
pub fn ensure_cairn_sdk_rlib(out_dir: &Path, sdk_source: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| format!("create scripts/out failed: {e}"))?;
    let sdk_rs = out_dir.join("cairn_sdk.rs");
    let sdk_rlib = out_dir.join("libcairn_sdk.rlib");

    let needs_write = match std::fs::read_to_string(&sdk_rs) {
        Ok(existing) => existing != sdk_source,
        Err(_) => true,
    };
    if needs_write {
        std::fs::write(&sdk_rs, sdk_source)
            .map_err(|e| format!("Failed to write embedded cairn_sdk.rs: {e}"))?;
    }
    if needs_write || !sdk_rlib.is_file() {
        let mut cmd = std::process::Command::new("rustc");
        cmd.arg("--edition=2024")
            .arg("--crate-name=cairn_sdk")
            .arg("--crate-type=rlib")
            .arg("-O")
            .arg(&sdk_rs)
            .arg("-o")
            .arg(&sdk_rlib);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let res = cmd
            .output()
            .map_err(|e| format!("Failed to invoke rustc for cairn_sdk: {e}"))?;
        if !res.status.success() {
            let stderr = String::from_utf8_lossy(&res.stderr);
            return Err(format!("cairn_sdk compile failed:\n{}", stderr.trim()));
        }
    }
    Ok(sdk_rlib)
}

#[cfg(test)]
mod tests {
    use super::ensure_cairn_sdk_rlib;

    #[test]
    fn ensure_sdk_rlib_compiles_with_rustc() {
        let dir = std::env::temp_dir().join("cairn_sdk_rlib_test");
        let _ = std::fs::remove_dir_all(&dir);
        let src = include_str!("../../cairn-sdk/src/lib.rs");
        let rlib = ensure_cairn_sdk_rlib(&dir, src).expect("compile cairn_sdk rlib");
        assert!(rlib.is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
