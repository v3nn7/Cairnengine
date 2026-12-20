//! Runtime DLL health checker for Cairn Hub.
//!
//! Scans an installation or runtime directory for the expected Cairn engine
//! shared libraries and Rust `std` runtime library (`std-*.dll` / `libstd-*.so`).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Expected Cairn engine runtime DLLs checked in a target directory.
pub const EXPECTED_RUNTIME_DLLS: &[&str] = &[
    "cairn_base.dll",
    "cairn_components.dll",
    "cairn_scene.dll",
    "cairn_dynamics.dll",
    "cairn_sound.dll",
    "cairn_gameplay.dll",
    "cairn_procedural.dll",
    "cairn_collab.dll",
    "cairn_script_core.dll",
    "cairn_tools.dll",
    "cairn_ui.dll",
    "cairn_render.dll",
    "cairn_crypto.dll",
    "cairn_physics.dll",
    "cairn_audio.dll",
    "cairn_scripting.dll",
];

/// Presence and file size status for a single runtime library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DllStatus {
    /// File name of the checked library (e.g. `"cairn_base.dll"`).
    pub name: String,
    /// Whether the library exists as a regular file in `base_dir`.
    pub present: bool,
    /// File size in bytes when present, or `0` when missing.
    pub size_bytes: u64,
}

/// Aggregated DLL health check result for a directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DllHealthReport {
    /// Directory that was scanned.
    pub base_dir: PathBuf,
    /// Status entries for expected runtime DLLs and any discovered `std` runtime libraries.
    pub items: Vec<DllStatus>,
    /// Whether at least one `std-*.dll` or `libstd-*.so` runtime library was found.
    pub has_std_runtime: bool,
}

impl DllHealthReport {
    /// Returns the number of expected runtime DLLs that are missing.
    #[must_use]
    pub fn missing_count(&self) -> usize {
        self.items.iter().filter(|item| !item.present).count()
    }

    /// Returns `true` if all expected runtime DLLs are present.
    ///
    /// A `std` runtime library is no longer required: engine crates link the Rust
    /// `std` statically (no `-C prefer-dynamic`), so `std-*.dll` / `libstd-*.so`
    /// files are not emitted.
    #[must_use]
    pub fn is_healthy(&self) -> bool {
        self.missing_count() == 0
    }

    /// Formats a concise single-line summary of the DLL health report.
    #[must_use]
    pub fn summary_line(&self) -> String {
        let total = self.items.len();
        let missing = self.missing_count();
        let present = total.saturating_sub(missing);
        let std_note = if self.has_std_runtime {
            ", std runtime present"
        } else {
            ""
        };

        if self.is_healthy() {
            format!(
                "DLL health OK: {present}/{total} DLLs present{std_note} ({})",
                self.base_dir.display()
            )
        } else {
            format!(
                "DLL health WARNING: {present}/{total} DLLs present ({missing} missing){std_note} ({})",
                self.base_dir.display()
            )
        }
    }
}

/// Scans `dir` for the expected Cairn runtime DLLs and any `std-*.dll` or
/// `libstd-*.so` runtime library.
#[must_use]
pub fn scan_dlls(dir: &Path) -> DllHealthReport {
    let mut items = Vec::with_capacity(EXPECTED_RUNTIME_DLLS.len() + 1);

    for &dll_name in EXPECTED_RUNTIME_DLLS {
        let candidate = dir.join(dll_name);
        let (present, size_bytes) = match fs::metadata(&candidate) {
            Ok(meta) if meta.is_file() => (true, meta.len()),
            _ => (false, 0),
        };
        items.push(DllStatus {
            name: dll_name.to_string(),
            present,
            size_bytes,
        });
    }

    let mut std_runtimes = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                continue;
            };
            if is_std_runtime_filename(name) {
                if let Ok(meta) = fs::metadata(entry.path()) {
                    if meta.is_file() {
                        std_runtimes.push(DllStatus {
                            name: name.to_string(),
                            present: true,
                            size_bytes: meta.len(),
                        });
                    }
                }
            }
        }
    }

    std_runtimes.sort_by(|a, b| a.name.cmp(&b.name));
    let has_std_runtime = !std_runtimes.is_empty();
    items.extend(std_runtimes);

    DllHealthReport {
        base_dir: dir.to_path_buf(),
        items,
        has_std_runtime,
    }
}

fn is_std_runtime_filename(name: &str) -> bool {
    (name.starts_with("std-") && name.ends_with(".dll"))
        || (name.starts_with("libstd-") && name.ends_with(".so"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let dir = std::env::temp_dir().join(format!(
                "cairn_hub_dll_doctor_{tag}_{}_{seq}_{stamp}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).expect("create temp dir");
            Self { path: dir }
        }

        fn write_file(&self, name: &str, bytes: &[u8]) {
            fs::write(self.path.join(name), bytes).expect("write test file");
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn scan_empty_dir_reports_all_expected_dlls_missing() {
        let dir = TempDirGuard::new("empty");
        let report = scan_dlls(&dir.path);

        assert_eq!(report.base_dir, dir.path);
        assert_eq!(report.items.len(), EXPECTED_RUNTIME_DLLS.len());
        assert_eq!(report.missing_count(), EXPECTED_RUNTIME_DLLS.len());
        assert!(!report.has_std_runtime);
        assert!(!report.is_healthy());
        assert!(
            report
                .items
                .iter()
                .all(|item| !item.present && item.size_bytes == 0)
        );

        let summary = report.summary_line();
        assert!(summary.contains("WARNING"));
        assert!(summary.contains(&format!("0/{} DLLs present", EXPECTED_RUNTIME_DLLS.len())));
        assert!(summary.contains(&format!("{} missing", EXPECTED_RUNTIME_DLLS.len())));
        assert!(!summary.contains("std runtime"));
    }

    #[test]
    fn scan_complete_dir_with_windows_std_dll_is_healthy() {
        let dir = TempDirGuard::new("complete_win");
        for (idx, name) in EXPECTED_RUNTIME_DLLS.iter().enumerate() {
            let payload = vec![b'x'; (idx + 1) * 16];
            dir.write_file(name, &payload);
        }
        dir.write_file("std-0123456789abcdef.dll", &[1u8; 64]);

        let report = scan_dlls(&dir.path);
        assert_eq!(report.missing_count(), 0);
        assert!(report.has_std_runtime);
        assert!(report.is_healthy());
        assert_eq!(report.items.len(), EXPECTED_RUNTIME_DLLS.len() + 1);

        for (idx, name) in EXPECTED_RUNTIME_DLLS.iter().enumerate() {
            let item = report
                .items
                .iter()
                .find(|entry| entry.name == *name)
                .expect("expected dll entry");
            assert!(item.present);
            assert_eq!(item.size_bytes, ((idx + 1) * 16) as u64);
        }

        let std_item = report
            .items
            .iter()
            .find(|entry| entry.name == "std-0123456789abcdef.dll")
            .expect("std dll entry");
        assert!(std_item.present);
        assert_eq!(std_item.size_bytes, 64);

        let summary = report.summary_line();
        assert!(summary.contains("OK"));
        assert!(summary.contains(&format!(
            "{}/{} DLLs present",
            report.items.len(),
            report.items.len()
        )));
        assert!(summary.contains("std runtime present"));
    }

    #[test]
    fn scan_partial_dir_with_unix_libstd_so() {
        let dir = TempDirGuard::new("partial_unix");
        dir.write_file("cairn_base.dll", b"core");
        dir.write_file("cairn_scripting.dll", b"scripting");
        dir.write_file("libstd-deadbeef.so", &[0x7f; 32]);

        let report = scan_dlls(&dir.path);
        assert!(report.has_std_runtime);
        assert_eq!(report.missing_count(), EXPECTED_RUNTIME_DLLS.len() - 2);
        assert!(!report.is_healthy());
        assert_eq!(report.items.len(), EXPECTED_RUNTIME_DLLS.len() + 1);

        let libstd = report
            .items
            .iter()
            .find(|entry| entry.name == "libstd-deadbeef.so")
            .expect("libstd entry");
        assert!(libstd.present);
        assert_eq!(libstd.size_bytes, 32);

        let summary = report.summary_line();
        assert!(summary.contains(&format!(
            "3/{} DLLs present",
            EXPECTED_RUNTIME_DLLS.len() + 1
        )));
        assert!(summary.contains(&format!("{} missing", EXPECTED_RUNTIME_DLLS.len() - 2)));
        assert!(summary.contains("std runtime present"));
    }

    #[test]
    fn scan_ignores_directories_and_unrelated_files() {
        let dir = TempDirGuard::new("ignore_dirs");
        fs::create_dir(dir.path.join("cairn_base.dll")).expect("create decoy dir");
        fs::create_dir(dir.path.join("std-decoy.dll")).expect("create decoy std dir");
        dir.write_file("readme.txt", b"hello");
        dir.write_file("std-not-a-dll.txt", b"nope");

        let report = scan_dlls(&dir.path);
        assert_eq!(report.missing_count(), EXPECTED_RUNTIME_DLLS.len());
        assert!(!report.has_std_runtime);
        assert_eq!(report.items.len(), EXPECTED_RUNTIME_DLLS.len());
    }

    #[test]
    fn scan_nonexistent_dir_reports_missing() {
        let parent = TempDirGuard::new("missing_dir");
        let missing = parent.path.join("does_not_exist");

        let report = scan_dlls(&missing);
        assert_eq!(report.base_dir, missing);
        assert_eq!(report.missing_count(), EXPECTED_RUNTIME_DLLS.len());
        assert!(!report.has_std_runtime);
        assert!(!report.is_healthy());
    }
}
