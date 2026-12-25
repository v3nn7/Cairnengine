//! Thin binding to the official installed hostfxr ABI. No third-party loader dependency.
use super::{Delta, Frame, Result, err};
#[cfg(not(windows))]
use std::ffi::c_char;
use std::ffi::{CString, c_void};
use std::path::{Path, PathBuf};
use std::ptr;

#[cfg(windows)]
type Char = u16;
#[cfg(not(windows))]
type Char = c_char;
type Init = unsafe extern "C" fn(*const Char, *const c_void, *mut *mut c_void) -> i32;
type Delegate = unsafe extern "C" fn(*mut c_void, i32, *mut *mut c_void) -> i32;
type CloseHost = unsafe extern "C" fn(*mut c_void) -> i32;
type GetPointer = unsafe extern "system" fn(
    *const Char,
    *const Char,
    *const Char,
    *const Char,
    *mut c_void,
    *mut *mut c_void,
) -> i32;
type Open =
    unsafe extern "C" fn(*const u8, i32, *const u8, i32, *const Frame, i32, *mut u64) -> i32;
type Tick = unsafe extern "C" fn(u64, *const Frame, i32, *mut Delta, i32) -> i32;
type Trigger = unsafe extern "C" fn(u64, i32, u64) -> i32;
type Bind = unsafe extern "C" fn(*const super::api::HostApi, i32) -> i32;
type DropInstance = unsafe extern "C" fn(u64) -> i32;
type ErrorText = unsafe extern "C" fn(*mut u8, i32) -> i32;
type Abi = unsafe extern "C" fn() -> i32;

struct Library(*mut c_void);
#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(path: *const u16) -> *mut c_void;
    fn GetProcAddress(h: *mut c_void, name: *const u8) -> *mut c_void;
    fn FreeLibrary(h: *mut c_void) -> i32;
}
#[cfg(target_os = "linux")]
#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(path: *const c_char, flags: i32) -> *mut c_void;
    fn dlsym(h: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlclose(h: *mut c_void) -> i32;
}
fn chars(path: &Path) -> Result<Vec<Char>> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let mut v = path.as_os_str().encode_wide().collect::<Vec<_>>();
        if v.contains(&0) {
            return Err(err("embedded NUL in path"));
        }
        v.push(0);
        Ok(v)
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStrExt;
        let mut v = path
            .as_os_str()
            .as_bytes()
            .iter()
            .map(|b| *b as Char)
            .collect::<Vec<_>>();
        if v.contains(&0) {
            return Err(err("embedded NUL in path"));
        }
        v.push(0);
        Ok(v)
    }
}
impl Library {
    fn load(p: &Path) -> Result<Self> {
        let pstr = chars(p)?;
        #[cfg(windows)]
        let handle = unsafe { LoadLibraryW(pstr.as_ptr()) };
        #[cfg(target_os = "linux")]
        let handle = unsafe { dlopen(pstr.as_ptr(), 2) };
        #[cfg(not(any(windows, target_os = "linux")))]
        let handle = ptr::null_mut();
        if handle.is_null() {
            return Err(err(format!("cannot load .NET hostfxr: {}", p.display())));
        }
        Ok(Self(handle))
    }
    fn symbol(&self, name: &str) -> Result<*mut c_void> {
        let n = CString::new(name).map_err(|_| err("invalid export name"))?;
        #[cfg(windows)]
        let p = unsafe { GetProcAddress(self.0, n.as_ptr().cast()) };
        #[cfg(target_os = "linux")]
        let p = unsafe { dlsym(self.0, n.as_ptr()) };
        #[cfg(not(any(windows, target_os = "linux")))]
        let p = ptr::null_mut();
        if p.is_null() {
            Err(err(format!("missing .NET hostfxr symbol {name}")))
        } else {
            Ok(p)
        }
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            FreeLibrary(self.0);
        }
        #[cfg(target_os = "linux")]
        unsafe {
            dlclose(self.0);
        }
    }
}
fn locate() -> Result<PathBuf> {
    let mut roots = Vec::new();
    if let Some(r) = std::env::var_os("DOTNET_ROOT") {
        roots.push(PathBuf::from(r));
    }
    #[cfg(windows)]
    {
        if let Some(r) = std::env::var_os("ProgramFiles") {
            roots.push(PathBuf::from(r).join("dotnet"));
        }
        roots.push(PathBuf::from(r"C:\Program Files\dotnet"));
    }
    #[cfg(target_os = "linux")]
    {
        roots.extend(
            [
                "/usr/share/dotnet",
                "/usr/local/share/dotnet",
                "/opt/dotnet",
            ]
            .map(PathBuf::from),
        );
        if let Some(h) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(h).join(".dotnet"));
        }
    }
    let file = if cfg!(windows) {
        "hostfxr.dll"
    } else {
        "libhostfxr.so"
    };
    for root in roots {
        let dir = root.join("host/fxr");
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut versions = entries
            .flatten()
            .filter_map(|e| {
                let version = e
                    .file_name()
                    .to_str()?
                    .split('.')
                    .map(str::parse::<u32>)
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .ok()?;
                let path = e.path().join(file);
                path.is_file().then_some((version, path))
            })
            .collect::<Vec<_>>();
        versions.sort_by(|a, b| b.0.cmp(&a.0));
        if let Some((_, p)) = versions.into_iter().next() {
            return p.canonicalize();
        }
    }
    Err(err(
        "installed .NET hostfxr not found (install a matching .NET 8 runtime or set DOTNET_ROOT)",
    ))
}
pub(super) struct Host {
    _library: Library,
    open: Open,
    tick: Tick,
    trigger: Trigger,
    close: DropInstance,
    error: ErrorText,
}
impl Host {
    pub(super) fn load(assembly: &Path) -> Result<Self> {
        let assembly = assembly.canonicalize()?;
        let config = assembly.with_extension("runtimeconfig.json");
        if !config.is_file() {
            return Err(err(format!(
                "missing .NET runtime config {}",
                config.display()
            )));
        }
        let library = Library::load(&locate()?)?;
        let init: Init = unsafe {
            std::mem::transmute(library.symbol("hostfxr_initialize_for_runtime_config")?)
        };
        let delegate: Delegate =
            unsafe { std::mem::transmute(library.symbol("hostfxr_get_runtime_delegate")?) };
        let close_host: CloseHost =
            unsafe { std::mem::transmute(library.symbol("hostfxr_close")?) };
        let config = chars(&config)?;
        let mut handle = ptr::null_mut();
        let rc = unsafe { init(config.as_ptr(), ptr::null(), &mut handle) };
        if rc < 0 || handle.is_null() {
            if !handle.is_null() {
                unsafe {
                    close_host(handle);
                }
            }
            return Err(err(format!("hostfxr initialization failed: {rc:#x}")));
        }
        let mut ptr = ptr::null_mut();
        let rc = unsafe { delegate(handle, 5, &mut ptr) };
        unsafe {
            close_host(handle);
        }
        if rc != 0 || ptr.is_null() {
            return Err(err(format!("hostfxr delegate failed: {rc:#x}")));
        }
        let get: GetPointer = unsafe { std::mem::transmute(ptr) };
        let path = chars(&assembly)?;
        let ty = chars(Path::new("Cairn.Managed.Exports, Cairn.Managed.Host"))?;
        let resolve = |method: &str| -> Result<*mut c_void> {
            let method_c = chars(Path::new(method))?;
            let mut ptr = ptr::null_mut();
            // The official UNMANAGEDCALLERSONLY_METHOD sentinel is (const char_t*)-1.
            let rc = unsafe {
                get(
                    path.as_ptr(),
                    ty.as_ptr(),
                    method_c.as_ptr(),
                    (-1isize) as *const Char,
                    ptr::null_mut(),
                    &mut ptr,
                )
            };
            if rc != 0 || ptr.is_null() {
                Err(err(format!("cannot resolve managed {method}: {rc:#x}")))
            } else {
                Ok(ptr)
            }
        };
        let abi: Abi = unsafe { std::mem::transmute(resolve("AbiVersion")?) };
        let found = unsafe { abi() };
        if found != super::ABI_VERSION as i32 {
            return Err(err(format!(
                "managed bridge ABI mismatch: found {found}, need {}; rebuild managed/Cairn.Managed.Host",
                super::ABI_VERSION
            )));
        }
        let bind: Bind = unsafe { std::mem::transmute(resolve("Bind")?) };
        let host = Self {
            open: unsafe { std::mem::transmute::<*mut c_void, Open>(resolve("Open")?) },
            tick: unsafe { std::mem::transmute::<*mut c_void, Tick>(resolve("Tick")?) },
            trigger: unsafe { std::mem::transmute::<*mut c_void, Trigger>(resolve("Trigger")?) },
            close: unsafe { std::mem::transmute::<*mut c_void, DropInstance>(resolve("Close")?) },
            error: unsafe { std::mem::transmute::<*mut c_void, ErrorText>(resolve("LastError")?) },
            _library: library,
        };
        let api = &super::api::HOST_API;
        let rc = unsafe { bind(api, std::mem::size_of_val(api) as i32) };
        if rc != 0 {
            return Err(host.failed("Bind", rc));
        }
        Ok(host)
    }
    fn failed(&self, action: &str, rc: i32) -> std::io::Error {
        let mut buf = [0u8; 4096];
        let n = unsafe { (self.error)(buf.as_mut_ptr(), buf.len() as i32) };
        let msg = if n >= 0 && (n as usize) <= buf.len() {
            String::from_utf8_lossy(&buf[..n as usize]).into_owned()
        } else {
            "unknown managed error".into()
        };
        err(format!("{action}: {msg} [{rc}]"))
    }
    pub(super) fn open(&self, bytes: &[u8], name: &str, frame: &Frame) -> Result<u64> {
        if name.is_empty() || name.len() > 256 {
            return Err(err("invalid managed type name"));
        }
        let mut handle = 0;
        let rc = unsafe {
            (self.open)(
                bytes.as_ptr(),
                bytes.len() as i32,
                name.as_ptr(),
                name.len() as i32,
                frame,
                std::mem::size_of::<Frame>() as i32,
                &mut handle,
            )
        };
        if rc != 0 || handle == 0 {
            Err(self.failed("Start", rc))
        } else {
            Ok(handle)
        }
    }
    pub(super) fn tick(&self, handle: u64, frame: &Frame) -> Result<Delta> {
        let mut d = Delta::default();
        let rc = unsafe {
            (self.tick)(
                handle,
                frame,
                std::mem::size_of::<Frame>() as i32,
                &mut d,
                std::mem::size_of::<Delta>() as i32,
            )
        };
        if rc != 0 {
            Err(self.failed("Update", rc))
        } else {
            Ok(d)
        }
    }
    pub(super) fn trigger(&self, handle: u64, kind: i32, other: u64) -> Result<()> {
        let rc = unsafe { (self.trigger)(handle, kind, other) };
        if rc != 0 {
            Err(self.failed("Trigger", rc))
        } else {
            Ok(())
        }
    }
    pub(super) fn close(&self, handle: u64) -> Result<()> {
        let rc = unsafe { (self.close)(handle) };
        if rc != 0 {
            Err(self.failed("Destroy", rc))
        } else {
            Ok(())
        }
    }
}
