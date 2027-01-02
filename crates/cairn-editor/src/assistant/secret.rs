//! Keeps the key of an online service on this computer, readable only for this user.
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};

fn path() -> PathBuf {
    crate::prefs_store::PreferencesIndex::default_path().with_file_name("meshy-key.bin")
}

pub fn load() -> Option<String> {
    load_from(&path())
}

pub fn save(key: &str) -> Result<()> {
    save_to(&path(), key)
}

pub fn forget() -> Result<()> {
    match std::fs::remove_file(path()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

fn load_from(path: &Path) -> Option<String> {
    let bytes = system::open(&std::fs::read(path).ok()?)?;
    String::from_utf8(bytes).ok().filter(|k| plausible(k))
}

fn save_to(path: &Path, key: &str) -> Result<()> {
    let key = key.trim();
    ensure!(plausible(key), "This does not look like an API key.");
    let sealed = system::seal(key.as_bytes()).context("The key could not be protected.")?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    system::write(path, &sealed).context("The key could not be saved.")
}

/// Nothing that could break out of a request header.
fn plausible(key: &str) -> bool {
    (16..=256).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic())
}

#[cfg(windows)]
mod system {
    use std::{ffi::c_void, path::Path, ptr::null};

    #[repr(C)]
    struct Blob {
        size: u32,
        data: *mut u8,
    }

    type Work = unsafe extern "system" fn(
        *const Blob,
        *const c_void,
        *const c_void,
        *const c_void,
        *const c_void,
        u32,
        *mut Blob,
    ) -> i32;

    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            input: *const Blob,
            about: *const c_void,
            entropy: *const c_void,
            reserved: *const c_void,
            prompt: *const c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
        fn CryptUnprotectData(
            input: *const Blob,
            about: *const c_void,
            entropy: *const c_void,
            reserved: *const c_void,
            prompt: *const c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    const NO_WINDOW: u32 = 1;

    fn run(work: Work, input: &[u8]) -> Option<Vec<u8>> {
        let input = Blob {
            size: u32::try_from(input.len()).ok()?,
            data: input.as_ptr().cast_mut(),
        };
        let mut output = Blob {
            size: 0,
            data: std::ptr::null_mut(),
        };
        // SAFETY: the input outlives the call, which only reads it. On success the system hands
        // over `size` bytes that are copied once and freed once.
        unsafe {
            if work(
                &input,
                null(),
                null(),
                null(),
                null(),
                NO_WINDOW,
                &mut output,
            ) == 0
                || output.data.is_null()
            {
                return None;
            }
            let bytes = std::slice::from_raw_parts(output.data, output.size as usize).to_vec();
            LocalFree(output.data.cast());
            Some(bytes)
        }
    }

    pub fn seal(bytes: &[u8]) -> Option<Vec<u8>> {
        run(CryptProtectData, bytes)
    }

    pub fn open(bytes: &[u8]) -> Option<Vec<u8>> {
        run(CryptUnprotectData, bytes)
    }

    pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        std::fs::write(path, bytes)
    }
}

#[cfg(not(windows))]
mod system {
    use std::{io::Write, path::Path};

    pub fn seal(bytes: &[u8]) -> Option<Vec<u8>> {
        Some(bytes.to_vec())
    }

    pub fn open(bytes: &[u8]) -> Option<Vec<u8>> {
        Some(bytes.to_vec())
    }

    /// The rights of the file are the protection here.
    pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::remove_file(path);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        options.open(path)?.write_all(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_survives_and_is_not_stored_in_the_clear() {
        let file = std::env::temp_dir().join(format!("cairn-key-{}.bin", std::process::id()));
        let key = "test_key_0123456789";
        save_to(&file, &format!("  {key}\n")).unwrap();
        assert_eq!(load_from(&file).as_deref(), Some(key));
        #[cfg(windows)]
        {
            let raw = std::fs::read(&file).unwrap();
            assert!(!raw.windows(key.len()).any(|w| w == key.as_bytes()));
        }
        std::fs::write(&file, b"damaged").unwrap();
        assert_eq!(load_from(&file), None);
        std::fs::remove_file(&file).unwrap();
        for bad in [
            "",
            "short",
            "key with spaces inside",
            "line\r\nX-Evil: 1234567",
        ] {
            assert!(save_to(&file, bad).is_err() && !file.exists());
        }
    }
}
