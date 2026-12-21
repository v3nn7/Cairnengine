use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::backtrace::Backtrace;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Structured representation of a runtime crash or panic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashReport {
    pub app_name: String,
    pub version: String,
    pub message: String,
    pub location: Option<String>,
    pub thread: String,
    pub timestamp_unix_secs: u64,
    pub os: String,
    pub arch: String,
    pub backtrace: Option<String>,
}

impl CrashReport {
    /// Creates a new crash report populated with current host metadata and timestamp.
    pub fn new(
        app_name: impl Into<String>,
        version: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            app_name: app_name.into(),
            version: version.into(),
            message: message.into(),
            location: None,
            thread: current_thread_name(),
            timestamp_unix_secs: current_unix_secs(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            backtrace: None,
        }
    }

    /// Builds a crash report from a [`PanicHookInfo`] payload.
    pub fn from_panic_info(
        app_name: impl Into<String>,
        version: impl Into<String>,
        info: &PanicHookInfo<'_>,
        capture_backtrace: bool,
    ) -> Self {
        let message = extract_panic_message(info);
        let location = info
            .location()
            .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()));
        let backtrace = if capture_backtrace {
            Some(Backtrace::force_capture().to_string())
        } else {
            None
        };

        Self {
            app_name: app_name.into(),
            version: version.into(),
            message,
            location,
            thread: current_thread_name(),
            timestamp_unix_secs: current_unix_secs(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            backtrace,
        }
    }

    /// Sets the source location (`file:line:column`) where the crash occurred.
    pub fn with_location(mut self, location: impl Into<String>) -> Self {
        self.location = Some(location.into());
        self
    }

    /// Sets the name of the thread that crashed.
    pub fn with_thread(mut self, thread: impl Into<String>) -> Self {
        self.thread = thread.into();
        self
    }

    /// Overrides the UNIX timestamp in seconds.
    pub fn with_timestamp(mut self, timestamp_unix_secs: u64) -> Self {
        self.timestamp_unix_secs = timestamp_unix_secs;
        self
    }

    /// Attaches a formatted backtrace string to the report.
    pub fn with_backtrace(mut self, backtrace: impl Into<String>) -> Self {
        self.backtrace = Some(backtrace.into());
        self
    }

    /// Returns a concise single-line summary suitable for logs or toast notifications.
    pub fn summary(&self) -> String {
        let location = self.location.as_deref().unwrap_or("unknown");
        format!(
            "[{} v{}] panic on thread '{}' at {}: {}",
            self.app_name, self.version, self.thread, location, self.message
        )
    }

    /// Formats this report as a human-readable multi-line text document.
    pub fn format_report(&self) -> String {
        let location = self.location.as_deref().unwrap_or("unknown");
        let mut out = String::new();
        out.push_str("=== Cairn Engine Crash Report ===\n");
        out.push_str(&format!(
            "Application: {} v{}\n",
            self.app_name, self.version
        ));
        out.push_str(&format!("Timestamp:   {}\n", self.timestamp_unix_secs));
        out.push_str(&format!("Platform:    {} ({})\n", self.os, self.arch));
        out.push_str(&format!("Thread:      {}\n", self.thread));
        out.push_str(&format!("Location:    {}\n", location));
        out.push_str(&format!("Message:     {}\n", self.message));
        if let Some(bt) = &self.backtrace {
            out.push_str("\nBacktrace:\n");
            out.push_str(bt);
            if !bt.ends_with('\n') {
                out.push('\n');
            }
        }
        out
    }

    /// Serializes this report to pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("Failed to serialize crash report JSON")
    }

    /// Deserializes a crash report from JSON.
    pub fn from_json(json: &str) -> Result<Self> {
        serde_json::from_str(json).context("Failed to parse crash report JSON")
    }
}

/// Formats a [`CrashReport`] into a human-readable multi-line string.
pub fn format_report(report: &CrashReport) -> String {
    report.format_report()
}

/// Serializes a panic summary payload as pretty-printed JSON.
pub fn serialize_panic_summary(report: &CrashReport) -> Result<String> {
    report.to_json_pretty()
}

/// Atomically writes a formatted crash report to `path`.
pub fn write_crash_report(path: &Path, report: &CrashReport) -> Result<()> {
    let contents = report.format_report();
    cairn_base::atomic_write(path, contents.as_bytes())
        .with_context(|| format!("Failed to write crash report to {}", path.display()))
}

/// Atomically writes a JSON-serialized crash report to `path`.
pub fn write_crash_report_json(path: &Path, report: &CrashReport) -> Result<()> {
    let json = report.to_json_pretty()?;
    cairn_base::atomic_write(path, json.as_bytes())
        .with_context(|| format!("Failed to write crash report JSON to {}", path.display()))
}

/// Manages crash report formatting, serialization, atomic file output, and panic hooks.
#[derive(Debug, Clone)]
pub struct CrashHandler {
    app_name: String,
    version: String,
    report_dir: PathBuf,
    capture_backtrace: bool,
}

impl CrashHandler {
    /// Creates a new handler that writes crash reports inside `report_dir`.
    pub fn new(
        app_name: impl Into<String>,
        version: impl Into<String>,
        report_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            app_name: app_name.into(),
            version: version.into(),
            report_dir: report_dir.into(),
            capture_backtrace: false,
        }
    }

    /// Enables or disables automatic backtrace capture on panic.
    pub fn with_backtrace_capture(mut self, enabled: bool) -> Self {
        self.capture_backtrace = enabled;
        self
    }

    pub fn app_name(&self) -> &str {
        &self.app_name
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn report_dir(&self) -> &Path {
        &self.report_dir
    }

    pub fn capture_backtrace(&self) -> bool {
        self.capture_backtrace
    }

    /// Returns the target path for a formatted text crash report.
    pub fn report_path(&self, report: &CrashReport) -> PathBuf {
        self.report_dir
            .join(format!("crash-{}.log", report.timestamp_unix_secs))
    }

    /// Returns the target path for a JSON crash report summary.
    pub fn json_report_path(&self, report: &CrashReport) -> PathBuf {
        self.report_dir
            .join(format!("crash-{}.json", report.timestamp_unix_secs))
    }

    /// Writes a formatted text crash report atomically into `report_dir`.
    pub fn write_report(&self, report: &CrashReport) -> Result<PathBuf> {
        let path = self.report_path(report);
        write_crash_report(&path, report)?;
        Ok(path)
    }

    /// Writes a JSON crash report atomically into `report_dir`.
    pub fn write_report_json(&self, report: &CrashReport) -> Result<PathBuf> {
        let path = self.json_report_path(report);
        write_crash_report_json(&path, report)?;
        Ok(path)
    }

    /// Builds a [`CrashReport`] from `info` and atomically persists it as a text report.
    pub fn record_panic(&self, info: &PanicHookInfo<'_>) -> Result<(CrashReport, PathBuf)> {
        let report = CrashReport::from_panic_info(
            &self.app_name,
            &self.version,
            info,
            self.capture_backtrace,
        );
        let path = self.write_report(&report)?;
        Ok((report, path))
    }

    /// Installs a global panic hook that writes crash reports and delegates to the previous hook.
    pub fn install_panic_hook(&self) {
        let handler = self.clone();
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = handler.record_panic(info);
            previous(info);
        }));
    }
}

fn current_thread_name() -> String {
    std::thread::current()
        .name()
        .map(str::to_owned)
        .unwrap_or_else(|| "unnamed".to_string())
}

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn extract_panic_message(info: &PanicHookInfo<'_>) -> String {
    let payload = info.payload();
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic payload".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    fn unique_test_dir(label: &str) -> PathBuf {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "cairn_crash_handler_{label}_{}_{seq}",
            std::process::id()
        ))
    }

    fn sample_report() -> CrashReport {
        CrashReport::new("cairn-editor", "0.1.0", "index out of bounds")
            .with_location("crates/cairn-scene/src/scene.rs:42:9")
            .with_thread("main")
            .with_timestamp(1_700_000_000)
            .with_backtrace("0: cairn_scene::scene::get\n1: main")
    }

    #[test]
    fn format_report_contains_all_fields() {
        let report = sample_report();
        let text = format_report(&report);
        assert!(text.contains("=== Cairn Engine Crash Report ==="));
        assert!(text.contains("Application: cairn-editor v0.1.0"));
        assert!(text.contains("Timestamp:   1700000000"));
        assert!(text.contains("Thread:      main"));
        assert!(text.contains("Location:    crates/cairn-scene/src/scene.rs:42:9"));
        assert!(text.contains("Message:     index out of bounds"));
        assert!(text.contains("Backtrace:\n0: cairn_scene::scene::get\n1: main\n"));
    }

    #[test]
    fn summary_and_json_roundtrip() {
        let report = sample_report();
        let summary = report.summary();
        assert_eq!(
            summary,
            "[cairn-editor v0.1.0] panic on thread 'main' at crates/cairn-scene/src/scene.rs:42:9: index out of bounds"
        );

        let json = serialize_panic_summary(&report).unwrap();
        let parsed = CrashReport::from_json(&json).unwrap();
        assert_eq!(parsed, report);
    }

    #[test]
    fn format_report_handles_missing_optional_fields() {
        let report = CrashReport::new("cairn-runtime", "0.2.0", "assertion failed")
            .with_thread("worker-1")
            .with_timestamp(42);
        let text = report.format_report();
        assert!(text.contains("Location:    unknown"));
        assert!(!text.contains("Backtrace:"));
        assert!(report.summary().contains("at unknown: assertion failed"));
    }

    #[test]
    fn crash_handler_writes_text_and_json_atomically() {
        let dir = unique_test_dir("writes");
        let _ = fs::remove_dir_all(&dir);

        let handler = CrashHandler::new("cairn-editor", "0.1.0", &dir);
        let report = sample_report();

        let log_path = handler.write_report(&report).unwrap();
        assert_eq!(log_path, dir.join("crash-1700000000.log"));
        let log_contents = fs::read_to_string(&log_path).unwrap();
        assert_eq!(log_contents, report.format_report());

        let json_path = handler.write_report_json(&report).unwrap();
        assert_eq!(json_path, dir.join("crash-1700000000.json"));
        let json_contents = fs::read_to_string(&json_path).unwrap();
        assert_eq!(CrashReport::from_json(&json_contents).unwrap(), report);

        let mut entries: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        entries.sort();
        assert_eq!(
            entries,
            vec!["crash-1700000000.json", "crash-1700000000.log"]
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
