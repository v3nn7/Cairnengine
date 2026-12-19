//! Silent Git helpers for Cairn Hub project repositories.
//!
//! All `git` subprocesses run with standard input disconnected and, on Windows,
//! `CREATE_NO_WINDOW` (`0x0800_0000`) so no console window flashes in the Hub UI.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const DEFAULT_GITIGNORE: &str = "\
# Cairn Engine generated artifacts
target/
export/
exports/
build/
scripts/out/
.cairn/
*.dll
*.so
*.dylib
*.pdb
*.tmp

# IDE & Editors
.idea/
.vscode/
*.swp
*.swo
*~

# OS
.DS_Store
Thumbs.db
";

/// Summary of a Cairn project's Git repository state.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GitRepoInfo {
    /// Whether `dir` contains an initialized Git repository.
    pub initialized: bool,
    /// Current branch name (or `"HEAD"` when detached), empty if uninitialized.
    pub branch: String,
    /// Configured `origin` remote URL, if present.
    pub origin_url: Option<String>,
    /// Number of modified, staged, or untracked entries reported by `git status --porcelain`.
    pub dirty_files: usize,
}

fn git_command(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .args(args)
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0");

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd
}

fn run_git_raw(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = git_command(dir, args)
        .output()
        .map_err(|err| format!("Failed to execute `git {}`: {err}", args.join(" ")))?;

    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let detail = if !stderr.is_empty() {
        stderr
    } else if !stdout.is_empty() {
        stdout
    } else {
        format!("exit status {}", output.status)
    };

    Err(format!("`git {}` failed: {detail}", args.join(" ")))
}

fn run_git(dir: &Path, args: &[&str]) -> Result<String, String> {
    run_git_raw(dir, args).map(|out| out.trim().to_owned())
}

fn detect_branch(dir: &Path) -> String {
    if let Ok(branch) = run_git(dir, &["symbolic-ref", "--short", "HEAD"]) {
        if !branch.is_empty() {
            return branch;
        }
    }
    if let Ok(branch) = run_git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]) {
        if !branch.is_empty() {
            return branch;
        }
    }
    String::new()
}

/// Inspects the Git repository state of `dir` without spawning any visible terminal.
///
/// Returns [`GitRepoInfo::default()`] if `dir` does not exist or has no `.git` entry.
#[must_use]
pub fn inspect_repo(dir: &Path) -> GitRepoInfo {
    if !dir.is_dir() || !dir.join(".git").exists() {
        return GitRepoInfo::default();
    }

    let inside_work_tree = run_git(dir, &["rev-parse", "--is-inside-work-tree"])
        .is_ok_and(|out| out == "true");
    if !inside_work_tree {
        return GitRepoInfo::default();
    }

    let branch = detect_branch(dir);
    let origin_url = run_git(dir, &["remote", "get-url", "origin"])
        .ok()
        .filter(|url| !url.is_empty());
    let dirty_files = run_git_raw(dir, &["status", "--porcelain"])
        .map(|out| out.lines().filter(|line| !line.trim().is_empty()).count())
        .unwrap_or(0);

    GitRepoInfo {
        initialized: true,
        branch,
        origin_url,
        dirty_files,
    }
}

/// Initializes a Git repository in `dir` and optionally configures its `origin` remote.
pub fn init_repo(dir: &Path, origin_url: Option<&str>) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!(
            "Project directory does not exist: {}",
            dir.display()
        ));
    }

    run_git(dir, &["init"])?;

    if let Some(url) = origin_url {
        let trimmed = url.trim();
        if !trimmed.is_empty() {
            set_origin(dir, trimmed)?;
        }
    }

    Ok(())
}

/// Adds or updates the `origin` remote URL for the Git repository in `dir`.
pub fn set_origin(dir: &Path, url: &str) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!(
            "Project directory does not exist: {}",
            dir.display()
        ));
    }

    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Origin remote URL cannot be empty".to_owned());
    }

    if run_git(dir, &["remote", "get-url", "origin"]).is_ok() {
        run_git(dir, &["remote", "set-url", "origin", trimmed])?;
    } else {
        run_git(dir, &["remote", "add", "origin", trimmed])?;
    }

    Ok(())
}

/// Writes a default Cairn Engine `.gitignore` file into `dir`.
pub fn write_default_gitignore(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::write(dir.join(".gitignore"), DEFAULT_GITIGNORE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "cairn_hub_git_test_{prefix}_{}_{seq}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create temp test dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn inspect_repo_without_git_returns_uninitialized() {
        let temp = TempDirGuard::new("no_git");
        let info = inspect_repo(temp.path());

        assert_eq!(
            info,
            GitRepoInfo {
                initialized: false,
                branch: String::new(),
                origin_url: None,
                dirty_files: 0,
            }
        );
    }

    #[test]
    fn write_default_gitignore_writes_expected_entries() {
        let temp = TempDirGuard::new("gitignore");
        write_default_gitignore(temp.path()).expect("write .gitignore");

        let gitignore_path = temp.path().join(".gitignore");
        assert!(gitignore_path.is_file());

        let contents = fs::read_to_string(&gitignore_path).expect("read .gitignore");
        assert!(contents.contains("target/"));
        assert!(contents.contains("export/"));
        assert!(contents.contains("scripts/out/"));
        assert!(contents.contains("*.pdb"));
        assert!(contents.contains(".DS_Store"));
        assert!(contents.contains("Thumbs.db"));
    }

    #[test]
    fn init_repo_and_set_origin_update_repo_info() {
        let temp = TempDirGuard::new("init_origin");
        let initial_url = "https://example.com/cairn/project.git";
        init_repo(temp.path(), Some(initial_url)).expect("init repo");

        let info = inspect_repo(temp.path());
        assert!(info.initialized);
        assert!(!info.branch.is_empty());
        assert_eq!(info.origin_url.as_deref(), Some(initial_url));
        assert_eq!(info.dirty_files, 0);

        let updated_url = "https://example.com/cairn/project-renamed.git";
        set_origin(temp.path(), updated_url).expect("update origin");

        let updated = inspect_repo(temp.path());
        assert_eq!(updated.origin_url.as_deref(), Some(updated_url));
    }
}
