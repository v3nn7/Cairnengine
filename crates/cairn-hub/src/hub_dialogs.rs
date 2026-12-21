//! Zero-dependency native folder picker dialogs and user directory helpers.
//!
//! Avoids pulling in external GUI dialog crates by delegating to each
//! platform's built-in system dialog facility:
//! - **Windows**: `powershell.exe` invoking `System.Windows.Forms.FolderBrowserDialog`
//!   with `CREATE_NO_WINDOW` (`0x0800_0000`) so no console window flashes.
//! - **Linux**: `zenity --file-selection --directory`.
//! - **macOS**: `osascript` invoking `choose folder`.

use std::path::{Path, PathBuf};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::process::Command;

const DEFAULT_PROJECTS_FOLDER_NAME: &str = "CairnProjects";
const FALLBACK_PROJECTS_DIR: &str = "./projects";

/// Opens a native OS folder selection dialog and returns the chosen path, if any.
///
/// Returns `None` if the user cancels the dialog, the platform has no supported
/// dialog provider available, or the underlying command fails.
#[must_use]
pub fn pick_folder(title: &str, initial_dir: Option<&Path>) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        pick_folder_windows(title, initial_dir)
    }

    #[cfg(target_os = "linux")]
    {
        pick_folder_linux(title, initial_dir)
    }

    #[cfg(target_os = "macos")]
    {
        pick_folder_macos(title, initial_dir)
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        let _ = (title, initial_dir);
        None
    }
}

/// Returns the default directory where Cairn Hub stores user projects.
///
/// Checks `USERPROFILE` on Windows and `HOME` on Unix-like platforms, appending
/// `"CairnProjects"`. Falls back to `"./projects"` if the environment variable
/// is unset or empty.
#[must_use]
pub fn default_user_projects_dir() -> PathBuf {
    let userprofile = std::env::var("USERPROFILE").ok();
    let home = std::env::var("HOME").ok();
    resolve_user_projects_dir_from_env(cfg!(windows), userprofile.as_deref(), home.as_deref())
}

fn resolve_user_projects_dir_from_env(
    is_windows: bool,
    userprofile: Option<&str>,
    home: Option<&str>,
) -> PathBuf {
    let candidate = if is_windows {
        userprofile.filter(|s| !s.trim().is_empty())
    } else {
        home.filter(|s| !s.trim().is_empty())
    };

    match candidate {
        Some(base) => PathBuf::from(base).join(DEFAULT_PROJECTS_FOLDER_NAME),
        None => PathBuf::from(FALLBACK_PROJECTS_DIR),
    }
}

#[cfg(any(windows, target_os = "macos", test))]
fn escape_single_line(value: &str, mut escape_char: impl FnMut(&mut String, char)) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\0' => {}
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(' ');
            }
            '\n' => out.push(' '),
            other => escape_char(&mut out, other),
        }
    }
    out
}

/// Escapes a string for embedding inside a PowerShell single-quoted literal (`'...'`).
///
/// In PowerShell single-quoted strings, variables and backticks are not expanded;
/// only single quotes are special and must be doubled (`''`). Control characters
/// (`\r`, `\n`, `\0`) are normalized or stripped to keep the script single-line.
#[cfg(any(windows, test))]
pub(crate) fn escape_powershell_single_quoted(value: &str) -> String {
    escape_single_line(value, |out, ch| {
        if ch == '\'' {
            out.push_str("''");
        } else {
            out.push(ch);
        }
    })
}

/// Builds the PowerShell script that displays `System.Windows.Forms.FolderBrowserDialog`.
#[cfg(any(windows, test))]
pub(crate) fn build_powershell_folder_script(title: &str, initial_dir: Option<&Path>) -> String {
    let escaped_title = escape_powershell_single_quoted(title);
    let initial_clause = initial_dir
        .map(|p| p.to_string_lossy())
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            let escaped_dir = escape_powershell_single_quoted(&s);
            format!(
                "if (Test-Path -LiteralPath '{escaped_dir}') {{ $dialog.SelectedPath = '{escaped_dir}'; }} "
            )
        })
        .unwrap_or_default();

    format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
         [System.Windows.Forms.Application]::EnableVisualStyles(); \
         $dialog = New-Object System.Windows.Forms.FolderBrowserDialog; \
         $dialog.Description = '{escaped_title}'; \
         $dialog.ShowNewFolderButton = $true; \
         {initial_clause}\
         $owner = New-Object System.Windows.Forms.Form; \
         $owner.TopMost = $true; \
         try {{ \
             if ($dialog.ShowDialog($owner) -eq [System.Windows.Forms.DialogResult]::OK) {{ \
                 [Console]::Out.WriteLine($dialog.SelectedPath); \
             }} \
         }} finally {{ \
             $dialog.Dispose(); \
             $owner.Dispose(); \
         }}"
    )
}

#[cfg(target_os = "windows")]
fn pick_folder_windows(title: &str, _initial_dir: Option<&Path>) -> Option<PathBuf> {
    use std::ffi::{OsString, c_void};
    use std::os::windows::ffi::OsStringExt;

    #[repr(C)]
    struct BrowseInfoW {
        hwnd_owner: *mut c_void,
        pidl_root: *const c_void,
        psz_display_name: *mut u16,
        lpsz_title: *const u16,
        ul_flags: u32,
        lpfn: Option<extern "system" fn(*mut c_void, u32, isize, isize) -> i32>,
        l_param: isize,
        i_image: i32,
    }

    const BIF_RETURNONLYFSDIRS: u32 = 0x0000_0001;
    const BIF_NEWDIALOGSTYLE: u32 = 0x0000_0040;
    const COINIT_APARTMENTTHREADED: u32 = 0x2;

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHBrowseForFolderW(lpbi: *mut BrowseInfoW) -> *mut c_void;
        fn SHGetPathFromIDListW(pidl: *const c_void, psz_path: *mut u16) -> i32;
    }
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
        fn CoTaskMemFree(pv: *mut c_void);
    }

    let mut title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let mut display_buf = [0u16; 260];
    let mut path_buf = [0u16; 260];

    unsafe {
        let hr = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
        let should_uninit = hr >= 0;

        let mut bi = BrowseInfoW {
            hwnd_owner: std::ptr::null_mut(),
            pidl_root: std::ptr::null(),
            psz_display_name: display_buf.as_mut_ptr(),
            lpsz_title: title_w.as_mut_ptr(),
            ul_flags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
            lpfn: None,
            l_param: 0,
            i_image: 0,
        };
        let pidl = SHBrowseForFolderW(&mut bi);
        let result = if !pidl.is_null() {
            let ok = SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr());
            CoTaskMemFree(pidl);
            if ok != 0 {
                let len = path_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(path_buf.len());
                if len > 0 {
                    Some(PathBuf::from(OsString::from_wide(&path_buf[..len])))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        if should_uninit {
            CoUninitialize();
        }
        result
    }
}

#[cfg(any(target_os = "linux", test))]
fn build_zenity_args(title: &str, initial_dir: Option<&Path>) -> Vec<String> {
    let mut args = vec![
        "--file-selection".to_string(),
        "--directory".to_string(),
        format!("--title={title}"),
    ];
    if let Some(dir) = initial_dir {
        let dir_str = dir.to_string_lossy();
        if !dir_str.trim().is_empty() {
            let formatted = if dir_str.ends_with('/') {
                dir_str.into_owned()
            } else {
                format!("{dir_str}/")
            };
            args.push(format!("--filename={formatted}"));
        }
    }
    args
}

#[cfg(target_os = "linux")]
fn pick_folder_linux(title: &str, initial_dir: Option<&Path>) -> Option<PathBuf> {
    let args = build_zenity_args(title, initial_dir);
    let output = Command::new("zenity").args(&args).output();
    parse_dialog_output(output)
}

#[cfg(any(target_os = "macos", test))]
fn escape_applescript_string(value: &str) -> String {
    escape_single_line(value, |out, ch| match ch {
        '\\' => out.push_str("\\\\"),
        '"' => out.push_str("\\\""),
        _ => out.push(ch),
    })
}

#[cfg(any(target_os = "macos", test))]
fn build_osascript_folder_script(title: &str, initial_dir: Option<&Path>) -> String {
    let escaped_title = escape_applescript_string(title);
    let default_clause = initial_dir
        .map(|p| p.to_string_lossy())
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            let escaped_dir = escape_applescript_string(&s);
            format!(" default location POSIX file \"{escaped_dir}\"")
        })
        .unwrap_or_default();

    format!("POSIX path of (choose folder with prompt \"{escaped_title}\"{default_clause})")
}

#[cfg(target_os = "macos")]
fn pick_folder_macos(title: &str, initial_dir: Option<&Path>) -> Option<PathBuf> {
    let script = build_osascript_folder_script(title, initial_dir);
    let output = Command::new("osascript").args(["-e", &script]).output();
    parse_dialog_output(output)
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos", test))]
fn parse_dialog_output(output: std::io::Result<std::process::Output>) -> Option<PathBuf> {
    let output = output.ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim_matches(|c| c == '\r' || c == '\n');
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn powershell_escaping_doubles_single_quotes() {
        assert_eq!(
            escape_powershell_single_quoted("Select Folder"),
            "Select Folder"
        );
        assert_eq!(
            escape_powershell_single_quoted("O'Brien's Projects"),
            "O''Brien''s Projects"
        );
        assert_eq!(escape_powershell_single_quoted("''"), "''''");
    }

    #[test]
    fn powershell_escaping_strips_control_chars_and_preserves_literal_tokens() {
        let input = "Choose\r\nFolder\0; $env:TEMP $(calc) `n 'test'";
        let escaped = escape_powershell_single_quoted(input);
        assert_eq!(escaped, "Choose Folder; $env:TEMP $(calc) `n ''test''");
        assert!(!escaped.contains('\r'));
        assert!(!escaped.contains('\n'));
        assert!(!escaped.contains('\0'));
    }

    #[test]
    fn powershell_script_builds_with_and_without_initial_dir() {
        let without_dir = build_powershell_folder_script("Pick 'Project' Root", None);
        assert!(without_dir.contains("System.Windows.Forms.FolderBrowserDialog"));
        assert!(without_dir.contains("$dialog.Description = 'Pick ''Project'' Root'"));
        assert!(!without_dir.contains("$dialog.SelectedPath ="));

        let initial = Path::new(r"C:\Users\O'Brien\CairnProjects");
        let with_dir = build_powershell_folder_script("Pick Root", Some(initial));
        assert!(with_dir.contains(
            r"if (Test-Path -LiteralPath 'C:\Users\O''Brien\CairnProjects') { $dialog.SelectedPath = 'C:\Users\O''Brien\CairnProjects'; }"
        ));
    }

    #[test]
    fn powershell_script_ignores_empty_initial_dir() {
        let script = build_powershell_folder_script("Title", Some(Path::new("   ")));
        assert!(!script.contains("Test-Path"));
        assert!(!script.contains("$dialog.SelectedPath ="));
    }

    #[test]
    fn applescript_escaping_and_builder_handle_quotes_and_backslashes() {
        let script = build_osascript_folder_script(
            r#"Pick "Project" \ Folder"#,
            Some(Path::new("/Users/alice/My \"Games\"")),
        );
        assert_eq!(
            script,
            r#"POSIX path of (choose folder with prompt "Pick \"Project\" \\ Folder" default location POSIX file "/Users/alice/My \"Games\"")"#
        );
    }

    #[test]
    fn zenity_args_include_directory_flags_and_trailing_slash() {
        let args = build_zenity_args("Select Folder", Some(Path::new("/home/alice/projects")));
        assert_eq!(
            args,
            vec![
                "--file-selection",
                "--directory",
                "--title=Select Folder",
                "--filename=/home/alice/projects/",
            ]
        );
    }

    #[test]
    fn default_user_projects_dir_resolves_platform_env_and_fallback() {
        assert_eq!(
            resolve_user_projects_dir_from_env(true, Some(r"C:\Users\Alice"), Some("/home/alice")),
            PathBuf::from(r"C:\Users\Alice").join("CairnProjects")
        );
        assert_eq!(
            resolve_user_projects_dir_from_env(false, Some(r"C:\Users\Alice"), Some("/home/alice")),
            PathBuf::from("/home/alice").join("CairnProjects")
        );

        // Windows fallback when USERPROFILE is unset or empty/whitespace, even if HOME is set.
        assert_eq!(
            resolve_user_projects_dir_from_env(true, None, Some("/home/alice")),
            PathBuf::from("./projects")
        );
        assert_eq!(
            resolve_user_projects_dir_from_env(true, Some("   "), None),
            PathBuf::from("./projects")
        );

        // Unix fallback when HOME is unset or empty/whitespace, even if USERPROFILE is set.
        assert_eq!(
            resolve_user_projects_dir_from_env(false, Some(r"C:\Users\Alice"), None),
            PathBuf::from("./projects")
        );
        assert_eq!(
            resolve_user_projects_dir_from_env(false, None, Some("")),
            PathBuf::from("./projects")
        );

        let actual = default_user_projects_dir();
        assert!(!actual.as_os_str().is_empty());
    }
}
