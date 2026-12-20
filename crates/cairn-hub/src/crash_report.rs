//! Structured crash report bundle builder with secret/path redaction and
//! markdown summary export.
//!
//! This module is self-contained and only depends on `std`, `serde`, and
//! `serde_json`. It constructs schema-versioned [`CrashReport`] payloads,
//! scrubs secrets, user paths, emails, optional IPv4 addresses, and custom
//! sensitive literals before serialization, packages everything into an
//! on-disk-ready [`CrashReportBundle`], and renders a readable Markdown summary.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Current schema version for serialized [`CrashReport`] and [`BundleManifest`].
pub const CRASH_REPORT_SCHEMA_VERSION: u32 = 1;

const REDACTED_SECRET: &str = "[REDACTED_SECRET]";
const REDACTED_EMAIL: &str = "[REDACTED_EMAIL]";
const REDACTED_IP: &str = "[REDACTED_IP]";
const REDACTED_LITERAL: &str = "[REDACTED_LITERAL]";
const REDACTED_WORKSPACE: &str = "<workspace>";
const REDACTED_HOME: &str = "<home>";
const REDACTED_USER: &str = "<user>";

const DEFAULT_MAX_BREADCRUMBS: usize = 100;
const DEFAULT_MAX_LOGS: usize = 250;

const SENSITIVE_KEY_MARKERS: &[&str] = &[
    "secret",
    "token",
    "password",
    "passwd",
    "api_key",
    "apikey",
    "api-key",
    "private_key",
    "private-key",
    "client_secret",
    "client-secret",
    "access_key",
    "access-key",
    "credential",
    "auth_header",
    "authorization",
    "cookie",
    "session_id",
    "bearer",
    "x-api-key",
];

const INLINE_KV_KEYS: &[&str] = &[
    "authorization",
    "x-api-key",
    "client_secret",
    "client-secret",
    "refresh_token",
    "refresh-token",
    "access_token",
    "access-token",
    "private_key",
    "private-key",
    "api_key",
    "api-key",
    "apikey",
    "password",
    "passwd",
    "secret",
    "token",
];

const TOKEN_PREFIXES: &[&str] = &[
    "github_pat_",
    "sk_live_",
    "sk_test_",
    "pk_live_",
    "pk_test_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xoxr-",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "sk-",
    "AIza",
];

/// Severity level associated with a crash report or breadcrumb.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CrashSeverity {
    /// Unrecoverable fatal error or process abort.
    Fatal,
    /// Rust panic or uncaught exception.
    #[default]
    Panic,
    /// Recoverable or non-fatal error captured in a report.
    Error,
    /// Diagnostic warning attached to a breadcrumb or report.
    Warning,
}

impl CrashSeverity {
    /// Returns a stable lowercase string representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fatal => "fatal",
            Self::Panic => "panic",
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

impl fmt::Display for CrashSeverity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Host, runtime, and GPU metadata recorded alongside a crash report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SystemInfo {
    /// Operating system identifier (e.g. `"windows"`, `"linux"`, `"macos"`).
    pub os: String,
    /// CPU architecture identifier (e.g. `"x86_64"`, `"aarch64"`).
    pub arch: String,
    /// Application or hub version.
    pub app_version: String,
    /// Engine version string.
    pub engine_version: String,
    /// Optional Rust toolchain version string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rust_version: Option<String>,
    /// Optional GPU adapter display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_adapter: Option<String>,
    /// Optional graphics backend name (e.g. `"vulkan"`, `"dx12"`, `"metal"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_backend: Option<String>,
    /// Optional logical CPU count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_count: Option<usize>,
    /// Optional total system memory in MiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u64>,
    /// Arbitrary additional system key-value pairs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, String>,
}

impl SystemInfo {
    /// Captures basic host information from `std::env::consts` and `CARGO_PKG_VERSION`.
    pub fn current() -> Self {
        Self {
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            engine_version: env!("CARGO_PKG_VERSION").to_owned(),
            rust_version: None,
            gpu_adapter: None,
            gpu_backend: None,
            cpu_count: std::thread::available_parallelism().ok().map(|n| n.get()),
            memory_mb: None,
            extra: BTreeMap::new(),
        }
    }
}

/// Structured panic details extracted from a panic hook or crash capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanicInfo {
    /// Panic payload message.
    pub message: String,
    /// Optional source location (`file:line:column`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// Optional thread name where the panic occurred.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_name: Option<String>,
    /// Optional formatted backtrace text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backtrace: Option<String>,
}

/// Chronological event recorded leading up to a crash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Breadcrumb {
    /// Unix timestamp in milliseconds.
    pub timestamp_ms: u64,
    /// Subsystem or event category (e.g. `"ui"`, `"render"`, `"io"`).
    pub category: String,
    /// Human-readable event description.
    pub message: String,
    /// Severity level for this event.
    pub level: CrashSeverity,
    /// Structured metadata attached to the event.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub data: BTreeMap<String, String>,
}

/// Captured log line attached to a crash report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    /// Unix timestamp in milliseconds.
    pub timestamp_ms: u64,
    /// Log level label (e.g. `"ERROR"`, `"WARN"`, `"INFO"`).
    pub level: String,
    /// Module or subsystem target name.
    pub target: String,
    /// Log message text.
    pub message: String,
}

/// Text attachment packaged with a crash report bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    /// Preferred filename for the attachment.
    pub name: String,
    /// MIME media type (e.g. `"text/plain"`, `"application/json"`).
    pub media_type: String,
    /// Attachment body content.
    pub content: String,
    /// Whether this attachment's content was passed through the redactor.
    pub redacted: bool,
}

impl Attachment {
    /// Creates a new attachment whose content will be redacted during build.
    pub fn new(
        name: impl Into<String>,
        media_type: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            media_type: media_type.into(),
            content: content.into(),
            redacted: false,
        }
    }
}

/// Configuration controlling what the redactor scrubs from crash reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedactionConfig {
    /// Redact the configured `home_dir_override` (or detected home env var).
    pub redact_home_dirs: bool,
    /// Redact heuristic user directory segments (`/home/<user>`, `/Users/<user>`, `C:\Users\<user>`).
    pub redact_user_paths: bool,
    /// Redact API keys, tokens, credentials, and sensitive key-value pairs.
    pub redact_secrets: bool,
    /// Redact email addresses.
    pub redact_emails: bool,
    /// Redact IPv4 addresses. Disabled by default to preserve version/numeric context.
    pub redact_ip_addresses: bool,
    /// Explicit home directory prefix to replace with `<home>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_dir_override: Option<String>,
    /// Explicit workspace root prefix to replace with `<workspace>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_root: Option<String>,
    /// Additional case-insensitive key names treated as secrets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_secret_keys: Vec<String>,
    /// Exact sensitive literal substrings to replace with `[REDACTED_LITERAL]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_literals: Vec<String>,
}

impl Default for RedactionConfig {
    fn default() -> Self {
        Self {
            redact_home_dirs: true,
            redact_user_paths: true,
            redact_secrets: true,
            redact_emails: true,
            redact_ip_addresses: false,
            home_dir_override: None,
            workspace_root: None,
            custom_secret_keys: Vec::new(),
            custom_literals: Vec::new(),
        }
    }
}

/// Counters summarizing redactions performed while building a [`CrashReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RedactionReport {
    /// Number of secret tokens or sensitive values redacted.
    pub secrets_redacted: usize,
    /// Number of workspace, home, or user path prefixes redacted.
    pub paths_redacted: usize,
    /// Number of email addresses redacted.
    pub emails_redacted: usize,
    /// Number of IPv4 addresses redacted.
    pub ips_redacted: usize,
    /// Number of custom literal matches redacted.
    pub custom_literals_redacted: usize,
}

impl RedactionReport {
    /// Returns the total count of all redactions applied.
    pub const fn total(&self) -> usize {
        self.secrets_redacted
            + self.paths_redacted
            + self.emails_redacted
            + self.ips_redacted
            + self.custom_literals_redacted
    }
}

/// Structured, redacted crash report payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashReport {
    /// Schema version identifier.
    pub schema_version: u32,
    /// Unique identifier for this report.
    pub report_id: String,
    /// Creation timestamp in Unix seconds.
    pub created_at_unix_secs: u64,
    /// Overall severity classification.
    pub severity: CrashSeverity,
    /// Redacted single-line or short summary describing the crash.
    pub summary: String,
    /// Host and engine metadata.
    pub system: SystemInfo,
    /// Optional structured panic metadata.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panic: Option<PanicInfo>,
    /// User-supplied diagnostic tags.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tags: BTreeMap<String, String>,
    /// Environment variables with sensitive values redacted.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_vars: BTreeMap<String, String>,
    /// Ordered list of breadcrumbs leading up to the crash.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub breadcrumbs: Vec<Breadcrumb>,
    /// Ordered list of captured log entries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logs: Vec<LogEntry>,
    /// Optional text attachments bundled with the report.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// Counts of all redactions performed during report construction.
    pub redaction_report: RedactionReport,
}

impl CrashReport {
    /// Serializes this report as compact JSON.
    pub fn to_json_string(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Serializes this report as pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a report from a JSON string.
    pub fn from_json_str(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Exports a human-readable Markdown summary of the crash report.
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str("# Crash Report\n\n");
        out.push_str(&format!(
            "- **Report ID:** `{}`\n",
            escape_inline_code(&self.report_id)
        ));
        out.push_str(&format!(
            "- **Schema Version:** `{}`\n",
            self.schema_version
        ));
        out.push_str(&format!("- **Severity:** `{}`\n", self.severity));
        out.push_str(&format!(
            "- **Created (Unix s):** `{}`\n",
            self.created_at_unix_secs
        ));
        out.push_str(&format!(
            "- **Redactions:** {} total ({} secrets, {} paths, {} emails, {} ips, {} literals)\n",
            self.redaction_report.total(),
            self.redaction_report.secrets_redacted,
            self.redaction_report.paths_redacted,
            self.redaction_report.emails_redacted,
            self.redaction_report.ips_redacted,
            self.redaction_report.custom_literals_redacted,
        ));

        out.push_str("\n## Summary\n\n");
        out.push_str(&self.summary);
        out.push('\n');

        if let Some(panic) = &self.panic {
            out.push_str("\n## Panic Details\n\n");
            out.push_str(&format!(
                "- **Message:** {}\n",
                escape_table_cell(&panic.message)
            ));
            if let Some(location) = &panic.location {
                out.push_str(&format!(
                    "- **Location:** `{}`\n",
                    escape_inline_code(location)
                ));
            }
            if let Some(thread) = &panic.thread_name {
                out.push_str(&format!("- **Thread:** `{}`\n", escape_inline_code(thread)));
            }
            if let Some(bt) = &panic.backtrace {
                out.push_str("\n### Backtrace\n\n");
                push_fenced_block(&mut out, "text", bt);
            }
        }

        out.push_str("\n## System Info\n\n");
        out.push_str("| Field | Value |\n| --- | --- |\n");
        push_kv_row(&mut out, "OS", &self.system.os);
        push_kv_row(&mut out, "Arch", &self.system.arch);
        push_kv_row(&mut out, "App Version", &self.system.app_version);
        push_kv_row(&mut out, "Engine Version", &self.system.engine_version);
        if let Some(v) = &self.system.rust_version {
            push_kv_row(&mut out, "Rust Version", v);
        }
        if let Some(v) = &self.system.gpu_adapter {
            push_kv_row(&mut out, "GPU Adapter", v);
        }
        if let Some(v) = &self.system.gpu_backend {
            push_kv_row(&mut out, "GPU Backend", v);
        }
        if let Some(v) = self.system.cpu_count {
            push_kv_row(&mut out, "CPU Count", &v.to_string());
        }
        if let Some(v) = self.system.memory_mb {
            push_kv_row(&mut out, "Memory (MiB)", &v.to_string());
        }
        for (k, v) in &self.system.extra {
            push_kv_row(&mut out, k, v);
        }

        if !self.tags.is_empty() {
            out.push_str("\n## Tags\n\n");
            out.push_str("| Key | Value |\n| --- | --- |\n");
            for (k, v) in &self.tags {
                push_kv_row(&mut out, k, v);
            }
        }

        if !self.env_vars.is_empty() {
            out.push_str("\n## Environment\n\n");
            out.push_str("| Variable | Value |\n| --- | --- |\n");
            for (k, v) in &self.env_vars {
                push_kv_row(&mut out, k, v);
            }
        }

        if !self.breadcrumbs.is_empty() {
            out.push_str("\n## Breadcrumbs\n\n");
            out.push_str("| Time (ms) | Level | Category | Message |\n| --- | --- | --- | --- |\n");
            for crumb in &self.breadcrumbs {
                out.push_str(&format!(
                    "| {} | `{}` | `{}` | {} |\n",
                    crumb.timestamp_ms,
                    crumb.level,
                    escape_table_cell(&crumb.category),
                    escape_table_cell(&crumb.message),
                ));
            }
        }

        if !self.logs.is_empty() {
            out.push_str("\n## Recent Logs\n\n");
            let mut log_buf = String::new();
            for entry in &self.logs {
                log_buf.push_str(&format!(
                    "[{}] {} {}: {}\n",
                    entry.timestamp_ms, entry.level, entry.target, entry.message
                ));
            }
            push_fenced_block(&mut out, "log", log_buf.trim_end_matches('\n'));
        }

        if !self.attachments.is_empty() {
            out.push_str("\n## Attachments\n\n");
            out.push_str("| Name | Media Type | Bytes | Redacted |\n| --- | --- | --- | --- |\n");
            for att in &self.attachments {
                out.push_str(&format!(
                    "| `{}` | `{}` | {} | {} |\n",
                    escape_inline_code(&att.name),
                    escape_inline_code(&att.media_type),
                    att.content.len(),
                    if att.redacted { "yes" } else { "no" },
                ));
            }
        }

        out
    }
}

/// Fluent builder that redacts inputs and produces a [`CrashReport`].
#[derive(Debug, Clone)]
pub struct CrashReportBuilder {
    report_id: Option<String>,
    created_at_unix_secs: Option<u64>,
    severity: CrashSeverity,
    summary: String,
    system: SystemInfo,
    panic: Option<PanicInfo>,
    tags: BTreeMap<String, String>,
    env_vars: BTreeMap<String, String>,
    breadcrumbs: Vec<Breadcrumb>,
    max_breadcrumbs: usize,
    logs: Vec<LogEntry>,
    max_logs: usize,
    attachments: Vec<Attachment>,
    redaction_config: RedactionConfig,
}

impl CrashReportBuilder {
    /// Creates a new builder with the given crash summary.
    pub fn new(summary: impl Into<String>) -> Self {
        Self {
            report_id: None,
            created_at_unix_secs: None,
            severity: CrashSeverity::Panic,
            summary: summary.into(),
            system: SystemInfo::current(),
            panic: None,
            tags: BTreeMap::new(),
            env_vars: BTreeMap::new(),
            breadcrumbs: Vec::new(),
            max_breadcrumbs: DEFAULT_MAX_BREADCRUMBS,
            logs: Vec::new(),
            max_logs: DEFAULT_MAX_LOGS,
            attachments: Vec::new(),
            redaction_config: RedactionConfig::default(),
        }
    }

    /// Sets an explicit report identifier.
    pub fn report_id(mut self, id: impl Into<String>) -> Self {
        self.report_id = Some(id.into());
        self
    }

    /// Sets an explicit creation timestamp in Unix seconds.
    pub fn created_at_unix_secs(mut self, secs: u64) -> Self {
        self.created_at_unix_secs = Some(secs);
        self
    }

    /// Sets the report severity level.
    pub fn severity(mut self, severity: CrashSeverity) -> Self {
        self.severity = severity;
        self
    }

    /// Replaces the system info metadata.
    pub fn system(mut self, system: SystemInfo) -> Self {
        self.system = system;
        self
    }

    /// Attaches structured panic information.
    pub fn panic(mut self, panic: PanicInfo) -> Self {
        self.panic = Some(panic);
        self
    }

    /// Inserts or replaces a diagnostic tag.
    pub fn tag(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.tags.insert(key.into(), value.into());
        self
    }

    /// Inserts or replaces an environment variable entry.
    pub fn env_var(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env_vars.insert(key.into(), value.into());
        self
    }

    /// Inserts multiple environment variable entries.
    pub fn env_vars<I, K, V>(mut self, vars: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        for (k, v) in vars {
            self.env_vars.insert(k.into(), v.into());
        }
        self
    }

    /// Appends a breadcrumb event.
    pub fn breadcrumb(mut self, crumb: Breadcrumb) -> Self {
        self.breadcrumbs.push(crumb);
        self
    }

    /// Caps the number of retained most-recent breadcrumbs.
    pub fn max_breadcrumbs(mut self, limit: usize) -> Self {
        self.max_breadcrumbs = limit;
        self
    }

    /// Appends a log entry.
    pub fn log_entry(mut self, entry: LogEntry) -> Self {
        self.logs.push(entry);
        self
    }

    /// Caps the number of retained most-recent log entries.
    pub fn max_logs(mut self, limit: usize) -> Self {
        self.max_logs = limit;
        self
    }

    /// Adds a text attachment to the bundle.
    pub fn attachment(mut self, attachment: Attachment) -> Self {
        self.attachments.push(attachment);
        self
    }

    /// Overrides the redaction configuration used when building the report.
    pub fn redaction_config(mut self, config: RedactionConfig) -> Self {
        self.redaction_config = config;
        self
    }

    /// Redacts all fields, trims bounded collections, and returns a [`CrashReport`].
    pub fn build(self) -> CrashReport {
        let created_at_unix_secs = self.created_at_unix_secs.unwrap_or_else(current_unix_secs);
        let report_id = self
            .report_id
            .unwrap_or_else(|| format!("crash-{created_at_unix_secs}"));

        let redactor = Redactor::new(self.redaction_config);
        let mut stats = RedactionReport::default();

        let summary = redactor.redact_text(&self.summary, &mut stats);

        let system = SystemInfo {
            os: redactor.redact_text(&self.system.os, &mut stats),
            arch: redactor.redact_text(&self.system.arch, &mut stats),
            app_version: redactor.redact_text(&self.system.app_version, &mut stats),
            engine_version: redactor.redact_text(&self.system.engine_version, &mut stats),
            rust_version: self
                .system
                .rust_version
                .as_deref()
                .map(|s| redactor.redact_text(s, &mut stats)),
            gpu_adapter: self
                .system
                .gpu_adapter
                .as_deref()
                .map(|s| redactor.redact_text(s, &mut stats)),
            gpu_backend: self
                .system
                .gpu_backend
                .as_deref()
                .map(|s| redactor.redact_text(s, &mut stats)),
            cpu_count: self.system.cpu_count,
            memory_mb: self.system.memory_mb,
            extra: self
                .system
                .extra
                .into_iter()
                .map(|(k, v)| {
                    let rv = redactor.redact_env_value(&k, &v, &mut stats);
                    (k, rv)
                })
                .collect(),
        };

        let panic = self.panic.map(|p| PanicInfo {
            message: redactor.redact_text(&p.message, &mut stats),
            location: p
                .location
                .as_deref()
                .map(|s| redactor.redact_text(s, &mut stats)),
            thread_name: p
                .thread_name
                .as_deref()
                .map(|s| redactor.redact_text(s, &mut stats)),
            backtrace: p
                .backtrace
                .as_deref()
                .map(|s| redactor.redact_text(s, &mut stats)),
        });

        let tags = self
            .tags
            .into_iter()
            .map(|(k, v)| {
                let rv = redactor.redact_env_value(&k, &v, &mut stats);
                (k, rv)
            })
            .collect();

        let env_vars = self
            .env_vars
            .into_iter()
            .map(|(k, v)| {
                let rv = redactor.redact_env_value(&k, &v, &mut stats);
                (k, rv)
            })
            .collect();

        let breadcrumbs = keep_tail(self.breadcrumbs, self.max_breadcrumbs)
            .into_iter()
            .map(|b| Breadcrumb {
                timestamp_ms: b.timestamp_ms,
                category: redactor.redact_text(&b.category, &mut stats),
                message: redactor.redact_text(&b.message, &mut stats),
                level: b.level,
                data: b
                    .data
                    .into_iter()
                    .map(|(k, v)| {
                        let rv = redactor.redact_env_value(&k, &v, &mut stats);
                        (k, rv)
                    })
                    .collect(),
            })
            .collect();

        let logs = keep_tail(self.logs, self.max_logs)
            .into_iter()
            .map(|l| LogEntry {
                timestamp_ms: l.timestamp_ms,
                level: l.level,
                target: redactor.redact_text(&l.target, &mut stats),
                message: redactor.redact_text(&l.message, &mut stats),
            })
            .collect();

        let attachments = self
            .attachments
            .into_iter()
            .map(|a| Attachment {
                name: a.name,
                media_type: a.media_type,
                content: redactor.redact_text(&a.content, &mut stats),
                redacted: true,
            })
            .collect();

        CrashReport {
            schema_version: CRASH_REPORT_SCHEMA_VERSION,
            report_id,
            created_at_unix_secs,
            severity: self.severity,
            summary,
            system,
            panic,
            tags,
            env_vars,
            breadcrumbs,
            logs,
            attachments,
            redaction_report: stats,
        }
    }
}

/// Entry in a [`BundleManifest`] describing one file inside a crash bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleFileEntry {
    /// Relative filename within the bundle directory.
    pub path: String,
    /// MIME media type of the file contents.
    pub media_type: String,
    /// Size of the UTF-8 content in bytes.
    pub byte_len: usize,
}

/// Manifest listing every artifact contained in a [`CrashReportBundle`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleManifest {
    /// Schema version matching [`CrashReport::schema_version`].
    pub schema_version: u32,
    /// Report identifier.
    pub report_id: String,
    /// Creation timestamp in Unix seconds.
    pub created_at_unix_secs: u64,
    /// Files included in the bundle.
    pub files: Vec<BundleFileEntry>,
}

/// Complete crash report bundle ready for inspection or writing to disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashReportBundle {
    /// Structured, redacted crash report.
    pub report: CrashReport,
    /// Bundle manifest metadata.
    pub manifest: BundleManifest,
    /// Serialized `report.json` contents.
    pub report_json: String,
    /// Exported `summary.md` contents.
    pub summary_markdown: String,
    /// Sanitized attachment filename to content map.
    pub attachments: BTreeMap<String, String>,
}

impl CrashReportBundle {
    /// Packages a [`CrashReport`] into a bundle containing `manifest.json`,
    /// `report.json`, `summary.md`, and sanitized attachments.
    pub fn from_report(report: CrashReport) -> Result<Self, serde_json::Error> {
        let report_json = report.to_json_pretty()?;
        let summary_markdown = report.to_markdown();

        let mut used_names: BTreeSet<String> = BTreeSet::from([
            "manifest.json".to_owned(),
            "report.json".to_owned(),
            "summary.md".to_owned(),
        ]);
        let mut attachments = BTreeMap::new();
        let mut files = vec![
            BundleFileEntry {
                path: "report.json".to_owned(),
                media_type: "application/json".to_owned(),
                byte_len: report_json.len(),
            },
            BundleFileEntry {
                path: "summary.md".to_owned(),
                media_type: "text/markdown".to_owned(),
                byte_len: summary_markdown.len(),
            },
        ];

        for att in &report.attachments {
            let safe_name = uniquify_filename(&sanitize_filename(&att.name), &mut used_names);
            files.push(BundleFileEntry {
                path: format!("attachments/{safe_name}"),
                media_type: att.media_type.clone(),
                byte_len: att.content.len(),
            });
            attachments.insert(safe_name, att.content.clone());
        }

        let manifest = BundleManifest {
            schema_version: report.schema_version,
            report_id: report.report_id.clone(),
            created_at_unix_secs: report.created_at_unix_secs,
            files,
        };

        Ok(Self {
            report,
            manifest,
            report_json,
            summary_markdown,
            attachments,
        })
    }

    /// Returns the total byte size of `report.json`, `summary.md`, and all attachments.
    pub fn total_bytes(&self) -> usize {
        self.report_json.len()
            + self.summary_markdown.len()
            + self.attachments.values().map(String::len).sum::<usize>()
    }

    /// Returns the relative paths listed in the manifest.
    pub fn file_names(&self) -> Vec<&str> {
        self.manifest
            .files
            .iter()
            .map(|f| f.path.as_str())
            .collect()
    }

    /// Writes `manifest.json`, `report.json`, `summary.md`, and `attachments/*`
    /// into `dir`, creating directories as needed.
    pub fn write_to_dir(&self, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        let manifest_json = serde_json::to_string_pretty(&self.manifest)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;

        fs::write(dir.join("manifest.json"), manifest_json)?;
        fs::write(dir.join("report.json"), &self.report_json)?;
        fs::write(dir.join("summary.md"), &self.summary_markdown)?;

        if !self.attachments.is_empty() {
            let att_dir = dir.join("attachments");
            fs::create_dir_all(&att_dir)?;
            for (name, content) in &self.attachments {
                fs::write(att_dir.join(name), content)?;
            }
        }
        Ok(())
    }
}

/// Pure-Rust redactor applying literal, path, secret, email, and IPv4 rules.
#[derive(Debug, Clone)]
pub struct Redactor {
    config: RedactionConfig,
    sorted_literals: Vec<String>,
    custom_secret_keys_lower: Vec<String>,
}

impl Redactor {
    /// Creates a new redactor from the provided configuration.
    pub fn new(config: RedactionConfig) -> Self {
        let mut sorted_literals: Vec<String> = config
            .custom_literals
            .iter()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect();
        sorted_literals.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        sorted_literals.dedup();

        let custom_secret_keys_lower = config
            .custom_secret_keys
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase())
            .collect();

        Self {
            config,
            sorted_literals,
            custom_secret_keys_lower,
        }
    }

    /// Returns `true` if `key` matches built-in or custom sensitive key names.
    pub fn is_sensitive_key(&self, key: &str) -> bool {
        let lower = key.to_ascii_lowercase();
        SENSITIVE_KEY_MARKERS.iter().any(|m| lower.contains(m))
            || self
                .custom_secret_keys_lower
                .iter()
                .any(|m| lower.contains(m))
    }

    /// Redacts a key-value entry, masking the entire value when the key is sensitive.
    pub fn redact_env_value(&self, key: &str, value: &str, stats: &mut RedactionReport) -> String {
        if self.config.redact_secrets && self.is_sensitive_key(key) && !value.is_empty() {
            if value != REDACTED_SECRET {
                stats.secrets_redacted += 1;
            }
            return REDACTED_SECRET.to_owned();
        }
        self.redact_text(value, stats)
    }

    /// Applies all configured redaction rules to `input` and updates `stats`.
    pub fn redact_text(&self, input: &str, stats: &mut RedactionReport) -> String {
        let mut current = input.to_owned();

        // 1. Custom exact literals (longest first).
        for literal in &self.sorted_literals {
            let (next, count) = replace_all_counted(&current, literal, REDACTED_LITERAL);
            if count > 0 {
                stats.custom_literals_redacted += count;
                current = next;
            }
        }

        // 2. Explicit workspace root prefix (both slash styles).
        if let Some(root) = &self.config.workspace_root {
            let trimmed = root.trim_end_matches(['/', '\\']);
            if !trimmed.is_empty() {
                let (next, count) = replace_path_prefix(&current, trimmed, REDACTED_WORKSPACE);
                if count > 0 {
                    stats.paths_redacted += count;
                    current = next;
                }
            }
        }

        // 3. Explicit home directory override (both slash styles).
        if self.config.redact_home_dirs {
            if let Some(home) = &self.config.home_dir_override {
                let trimmed = home.trim_end_matches(['/', '\\']);
                if !trimmed.is_empty() {
                    let (next, count) = replace_path_prefix(&current, trimmed, REDACTED_HOME);
                    if count > 0 {
                        stats.paths_redacted += count;
                        current = next;
                    }
                }
            }
        }

        // 4. Heuristic user paths.
        if self.config.redact_user_paths {
            let (next, count) = redact_user_paths(&current);
            if count > 0 {
                stats.paths_redacted += count;
                current = next;
            }
        }

        // 5. Secrets: inline key-value pairs and recognizable token prefixes.
        if self.config.redact_secrets {
            let (next, kv_count) = redact_inline_kv_secrets(&current);
            stats.secrets_redacted += kv_count;
            current = next;

            let (next, tok_count) = redact_token_prefixes(&current);
            stats.secrets_redacted += tok_count;
            current = next;

            let (next, aws_count) = redact_aws_access_keys(&current);
            stats.secrets_redacted += aws_count;
            current = next;
        }

        // 6. Email addresses.
        if self.config.redact_emails {
            let (next, count) = redact_emails(&current);
            stats.emails_redacted += count;
            current = next;
        }

        // 7. Optional IPv4 addresses.
        if self.config.redact_ip_addresses {
            let (next, count) = redact_ipv4(&current);
            stats.ips_redacted += count;
            current = next;
        }

        current
    }
}

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn keep_tail<T>(mut items: Vec<T>, limit: usize) -> Vec<T> {
    if limit == 0 {
        items.clear();
        return items;
    }
    if items.len() > limit {
        let drop_count = items.len() - limit;
        items.drain(0..drop_count);
    }
    items
}

fn replace_all_counted(input: &str, needle: &str, replacement: &str) -> (String, usize) {
    if needle.is_empty() {
        return (input.to_owned(), 0);
    }
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut rest = input;
    while let Some(idx) = rest.find(needle) {
        out.push_str(&rest[..idx]);
        out.push_str(replacement);
        rest = &rest[idx + needle.len()..];
        count += 1;
    }
    if count == 0 {
        return (input.to_owned(), 0);
    }
    out.push_str(rest);
    (out, count)
}

fn replace_path_prefix(input: &str, prefix: &str, replacement: &str) -> (String, usize) {
    let mut current = input.to_owned();
    let mut total = 0;

    let forward = prefix.replace('\\', "/");
    let backward = prefix.replace('/', "\\");

    let (next, c1) = replace_all_counted(&current, &forward, replacement);
    current = next;
    total += c1;

    if backward != forward {
        let (next, c2) = replace_all_counted(&current, &backward, replacement);
        current = next;
        total += c2;
    }

    (current, total)
}

fn redact_user_paths(input: &str) -> (String, usize) {
    let (s1, c1) = redact_segment_after_marker(input, "/home/", '/');
    let (s2, c2) = redact_segment_after_marker(&s1, "/Users/", '/');
    let (s3, c3) = redact_windows_user_paths(&s2);
    (s3, c1 + c2 + c3)
}

fn redact_windows_user_paths(input: &str) -> (String, usize) {
    let (s1, c1) = redact_segment_after_marker_ci(input, ":\\Users\\", '\\');
    let (s2, c2) = redact_segment_after_marker_ci(&s1, ":/Users/", '/');
    (s2, c1 + c2)
}

fn redact_segment_after_marker(input: &str, marker: &str, sep: char) -> (String, usize) {
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut cursor = 0;

    while let Some(rel) = input[cursor..].find(marker) {
        let marker_start = cursor + rel;
        let seg_start = marker_start + marker.len();
        out.push_str(&input[cursor..seg_start]);

        let seg_end = find_path_segment_end(&input[seg_start..], sep) + seg_start;
        let segment = &input[seg_start..seg_end];

        if !segment.is_empty() && segment != REDACTED_USER {
            out.push_str(REDACTED_USER);
            count += 1;
        } else {
            out.push_str(segment);
        }
        cursor = seg_end;
    }

    if count == 0 {
        return (input.to_owned(), 0);
    }
    out.push_str(&input[cursor..]);
    (out, count)
}

fn redact_segment_after_marker_ci(input: &str, marker: &str, sep: char) -> (String, usize) {
    let lower = input.to_ascii_lowercase();
    let marker_lower = marker.to_ascii_lowercase();

    // Only ASCII markers are used, so byte offsets align for ASCII portions.
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut cursor = 0;

    while let Some(rel) = lower[cursor..].find(&marker_lower) {
        let marker_start = cursor + rel;
        // Require a preceding ASCII drive letter (e.g. C:\Users\).
        if marker_start == 0 {
            let advance = marker_start + marker.len();
            out.push_str(&input[cursor..advance]);
            cursor = advance;
            continue;
        }
        let prev = input.as_bytes()[marker_start - 1];
        if !prev.is_ascii_alphabetic() {
            let advance = marker_start + marker.len();
            out.push_str(&input[cursor..advance]);
            cursor = advance;
            continue;
        }

        let seg_start = marker_start + marker.len();
        out.push_str(&input[cursor..seg_start]);

        let seg_end = find_path_segment_end(&input[seg_start..], sep) + seg_start;
        let segment = &input[seg_start..seg_end];

        if !segment.is_empty() && segment != REDACTED_USER {
            out.push_str(REDACTED_USER);
            count += 1;
        } else {
            out.push_str(segment);
        }
        cursor = seg_end;
    }

    if count == 0 {
        return (input.to_owned(), 0);
    }
    out.push_str(&input[cursor..]);
    (out, count)
}

fn find_path_segment_end(slice: &str, sep: char) -> usize {
    for (idx, ch) in slice.char_indices() {
        if ch == sep
            || ch == '/'
            || ch == '\\'
            || ch.is_whitespace()
            || matches!(
                ch,
                '"' | '\'' | ':' | ',' | ';' | ')' | ']' | '}' | '>' | '`'
            )
        {
            return idx;
        }
    }
    slice.len()
}

fn redact_inline_kv_secrets(input: &str) -> (String, usize) {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut i = 0;

    while i < bytes.len() {
        if is_key_boundary_before(bytes, i) {
            if let Some(matched_key) = match_inline_kv_key(bytes, i) {
                let mut j = i + matched_key.len();
                while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                    j += 1;
                }
                if j < bytes.len() && (bytes[j] == b'=' || bytes[j] == b':') {
                    j += 1;
                    while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                        j += 1;
                    }

                    // Handle "Authorization: Bearer <token>" / "Basic <token>".
                    let mut auth_scheme_end = j;
                    if matched_key.eq_ignore_ascii_case("authorization") {
                        for scheme in ["bearer ", "basic "] {
                            if bytes.len() >= j + scheme.len()
                                && input[j..j + scheme.len()].eq_ignore_ascii_case(scheme)
                            {
                                auth_scheme_end = j + scheme.len();
                                break;
                            }
                        }
                    }

                    let val_start = auth_scheme_end;
                    if input[val_start..].starts_with(REDACTED_SECRET) {
                        let end = val_start + REDACTED_SECRET.len();
                        out.push_str(&input[i..end]);
                        i = end;
                        continue;
                    }

                    let (val_end, closing_quote) = if val_start < bytes.len()
                        && (bytes[val_start] == b'"' || bytes[val_start] == b'\'')
                    {
                        let q = bytes[val_start];
                        let inner_start = val_start + 1;
                        let mut k = inner_start;
                        while k < bytes.len()
                            && bytes[k] != q
                            && bytes[k] != b'\n'
                            && bytes[k] != b'\r'
                        {
                            k += 1;
                        }
                        let end = k;
                        let quote_end = if k < bytes.len() && bytes[k] == q {
                            k + 1
                        } else {
                            k
                        };
                        (end, Some((inner_start, quote_end, q as char)))
                    } else {
                        let mut k = val_start;
                        while k < bytes.len() && !is_secret_value_terminator(bytes[k]) {
                            k += 1;
                        }
                        (k, None)
                    };

                    if let Some((inner_start, quote_end, q)) = closing_quote {
                        let val = &input[inner_start..val_end];
                        if !val.is_empty() && val != REDACTED_SECRET {
                            out.push_str(&input[i..val_start]);
                            out.push(q);
                            out.push_str(REDACTED_SECRET);
                            if quote_end > val_end {
                                out.push(q);
                            }
                            count += 1;
                            i = quote_end;
                            continue;
                        }
                    } else {
                        let val = &input[val_start..val_end];
                        if !val.is_empty() && val != REDACTED_SECRET {
                            out.push_str(&input[i..val_start]);
                            out.push_str(REDACTED_SECRET);
                            count += 1;
                            i = val_end;
                            continue;
                        }
                    }
                }
            }
        }

        let ch = input[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }

    if count == 0 {
        return (input.to_owned(), 0);
    }
    (out, count)
}

fn is_key_boundary_before(bytes: &[u8], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let prev = bytes[idx - 1];
    !(prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'-')
}

fn match_inline_kv_key(bytes: &[u8], start: usize) -> Option<&'static str> {
    for &key in INLINE_KV_KEYS {
        let kb = key.as_bytes();
        if bytes.len() >= start + kb.len()
            && bytes[start..start + kb.len()].eq_ignore_ascii_case(kb)
        {
            return Some(key);
        }
    }
    None
}

fn is_secret_value_terminator(b: u8) -> bool {
    b.is_ascii_whitespace()
        || matches!(
            b,
            b';' | b',' | b'"' | b'\'' | b')' | b']' | b'}' | b'>' | b'`'
        )
}

fn redact_token_prefixes(input: &str) -> (String, usize) {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut i = 0;

    while i < bytes.len() {
        let prev_ok = i == 0 || !is_token_char(bytes[i - 1]);
        if prev_ok {
            if let Some(prefix) = TOKEN_PREFIXES
                .iter()
                .copied()
                .find(|p| bytes.len() >= i + p.len() && &bytes[i..i + p.len()] == p.as_bytes())
            {
                let mut end = i + prefix.len();
                while end < bytes.len() && is_token_char(bytes[end]) {
                    end += 1;
                }
                if end - (i + prefix.len()) >= 8 {
                    out.push_str(REDACTED_SECRET);
                    count += 1;
                    i = end;
                    continue;
                }
            }
        }

        let ch = input[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }

    if count == 0 {
        return (input.to_owned(), 0);
    }
    (out, count)
}

fn redact_aws_access_keys(input: &str) -> (String, usize) {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut i = 0;

    while i < bytes.len() {
        if i + 20 <= bytes.len()
            && (&bytes[i..i + 4] == b"AKIA" || &bytes[i..i + 4] == b"ASIA")
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && bytes[i + 4..i + 20]
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && (i + 20 == bytes.len() || !bytes[i + 20].is_ascii_alphanumeric())
        {
            out.push_str(REDACTED_SECRET);
            count += 1;
            i += 20;
            continue;
        }

        let ch = input[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }

    if count == 0 {
        return (input.to_owned(), 0);
    }
    (out, count)
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn redact_emails(input: &str) -> (String, usize) {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut i = 0;

    while i < bytes.len() {
        if is_email_local_char(bytes[i]) {
            let start = i;
            let mut j = i;
            while j < bytes.len() && is_email_local_char(bytes[j]) {
                j += 1;
            }
            if j > start && j < bytes.len() && bytes[j] == b'@' {
                let dom_start = j + 1;
                let mut k = dom_start;
                while k < bytes.len() && is_email_domain_char(bytes[k]) {
                    k += 1;
                }
                let domain = &input[dom_start..k];
                if is_valid_email_domain(domain) {
                    out.push_str(REDACTED_EMAIL);
                    count += 1;
                    i = k;
                    continue;
                }
            }
            out.push_str(&input[start..j]);
            i = j;
            continue;
        }

        let ch = input[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }

    if count == 0 {
        return (input.to_owned(), 0);
    }
    (out, count)
}

fn is_email_local_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_email_domain_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')
}

fn is_valid_email_domain(domain: &str) -> bool {
    let parts: Vec<&str> = domain.split('.').collect();
    if parts.len() < 2 {
        return false;
    }
    let Some(tld) = parts.last() else {
        return false;
    };
    if tld.len() < 2 || !tld.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    parts
        .iter()
        .all(|p| !p.is_empty() && !p.starts_with('-') && !p.ends_with('-'))
}

fn redact_ipv4(input: &str) -> (String, usize) {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut count = 0;
    let mut i = 0;

    while i < bytes.len() {
        let prev_ok = i == 0 || (!bytes[i - 1].is_ascii_digit() && bytes[i - 1] != b'.');
        if prev_ok && bytes[i].is_ascii_digit() {
            let mut j = i;
            while j < bytes.len() && (bytes[j].is_ascii_digit() || bytes[j] == b'.') {
                j += 1;
            }
            let candidate = &input[i..j];
            let next_ok = j == bytes.len() || (!bytes[j].is_ascii_digit() && bytes[j] != b'.');
            if next_ok && is_valid_ipv4(candidate) {
                out.push_str(REDACTED_IP);
                count += 1;
                i = j;
                continue;
            }
            out.push_str(candidate);
            i = j;
            continue;
        }

        let ch = input[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }

    if count == 0 {
        return (input.to_owned(), 0);
    }
    (out, count)
}

fn is_valid_ipv4(candidate: &str) -> bool {
    let mut count = 0;
    for part in candidate.split('.') {
        count += 1;
        if part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        if part.parse::<u16>().ok().is_none_or(|n| n > 255) {
            return false;
        }
    }
    count == 4
}

fn sanitize_filename(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let mut cleaned = String::with_capacity(base.len());
    for ch in base.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
            cleaned.push(ch);
        } else {
            cleaned.push('_');
        }
    }
    let trimmed = cleaned.trim_matches(['.', '_']);
    if trimmed.is_empty() {
        "attachment.txt".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn uniquify_filename(base: &str, used: &mut BTreeSet<String>) -> String {
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    let (stem, ext) = match base.rfind('.') {
        Some(idx) if idx > 0 => (&base[..idx], &base[idx..]),
        _ => (base, ""),
    };
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{stem}-{suffix}{ext}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

fn push_kv_row(out: &mut String, key: &str, value: &str) {
    out.push_str(&format!(
        "| {} | {} |\n",
        escape_table_cell(key),
        escape_table_cell(value)
    ));
}

fn escape_table_cell(value: &str) -> String {
    value
        .replace('|', "\\|")
        .replace('\r', "")
        .replace('\n', " ")
}

fn escape_inline_code(value: &str) -> String {
    value.replace('`', "'").replace(['\r', '\n'], " ")
}

fn push_fenced_block(out: &mut String, lang: &str, content: &str) {
    let mut max_ticks = 0usize;
    let mut run = 0usize;
    for ch in content.chars() {
        if ch == '`' {
            run += 1;
            max_ticks = max_ticks.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat(max_ticks.max(2) + 1);
    out.push_str(&fence);
    out.push_str(lang);
    out.push('\n');
    out.push_str(content);
    out.push('\n');
    out.push_str(&fence);
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_system() -> SystemInfo {
        SystemInfo {
            os: "windows".to_owned(),
            arch: "x86_64".to_owned(),
            app_version: "0.1.0".to_owned(),
            engine_version: "0.1.0".to_owned(),
            rust_version: Some("1.86.0".to_owned()),
            gpu_adapter: Some("Test GPU".to_owned()),
            gpu_backend: Some("dx12".to_owned()),
            cpu_count: Some(8),
            memory_mb: Some(16384),
            extra: BTreeMap::new(),
        }
    }

    #[test]
    fn redacts_paths_secrets_emails_and_literals() {
        let config = RedactionConfig {
            workspace_root: Some(r"C:\dev\Cairnengine".to_owned()),
            home_dir_override: Some(r"C:\Users\alice".to_owned()),
            custom_literals: vec!["super-internal-codename".to_owned()],
            redact_ip_addresses: true,
            ..Default::default()
        };

        let report = CrashReportBuilder::new(
            r"panic at C:\dev\Cairnengine\src\main.rs with token=abcd1234efgh5678 and super-internal-codename",
        )
        .report_id("rpt-001")
        .created_at_unix_secs(1_700_000_000)
        .severity(CrashSeverity::Fatal)
        .system(test_system())
        .panic(PanicInfo {
            message: "contact alice@example.com from 192.168.1.42 using sk-1234567890abcdef".to_owned(),
            location: Some(r"C:\Users\alice\project\lib.rs:42:7".to_owned()),
            thread_name: Some("main".to_owned()),
            backtrace: Some("/home/bob/work/engine.rs:10\n/Users/carol/app.rs:20".to_owned()),
        })
        .env_var("MY_API_TOKEN", "very-secret-value")
        .env_var("CAIRN_LOG", "info")
        .redaction_config(config)
        .build();

        assert_eq!(report.schema_version, CRASH_REPORT_SCHEMA_VERSION);
        assert!(report.summary.contains("<workspace>"));
        assert!(!report.summary.contains(r"C:\dev\Cairnengine"));
        assert!(report.summary.contains(REDACTED_SECRET));
        assert!(!report.summary.contains("abcd1234efgh5678"));
        assert!(report.summary.contains(REDACTED_LITERAL));
        assert!(!report.summary.contains("super-internal-codename"));

        let panic = report.panic.as_ref().expect("panic present");
        assert!(panic.message.contains(REDACTED_EMAIL));
        assert!(!panic.message.contains("alice@example.com"));
        assert!(panic.message.contains(REDACTED_IP));
        assert!(!panic.message.contains("192.168.1.42"));
        assert!(!panic.message.contains("sk-1234567890abcdef"));
        assert!(
            panic
                .location
                .as_deref()
                .expect("location")
                .starts_with("<home>")
        );

        let bt = panic.backtrace.as_deref().expect("backtrace");
        assert!(bt.contains("/home/<user>/work/engine.rs:10"));
        assert!(bt.contains("/Users/<user>/app.rs:20"));
        assert_eq!(
            report.env_vars.get("MY_API_TOKEN").map(String::as_str),
            Some(REDACTED_SECRET)
        );
        assert_eq!(
            report.env_vars.get("CAIRN_LOG").map(String::as_str),
            Some("info")
        );
        assert!(report.redaction_report.total() >= 7);
    }

    #[test]
    fn redacts_bearer_aws_and_github_tokens_without_double_counting() {
        let redactor = Redactor::new(RedactionConfig::default());
        let mut stats = RedactionReport::default();

        let input =
            "Authorization: Bearer my.jwt.token123 ghp_1234567890abcdef AKIAIOSFODNN7EXAMPLE";
        let once = redactor.redact_text(input, &mut stats);
        assert!(!once.contains("my.jwt.token123"));
        assert!(!once.contains("ghp_1234567890abcdef"));
        assert!(!once.contains("AKIAIOSFODNN7EXAMPLE"));
        assert_eq!(stats.secrets_redacted, 3);

        let mut second_stats = RedactionReport::default();
        let twice = redactor.redact_text(&once, &mut second_stats);
        assert_eq!(twice, once);
        assert_eq!(second_stats.total(), 0);
    }

    #[test]
    fn does_not_redact_ipv4_by_default() {
        let redactor = Redactor::new(RedactionConfig::default());
        let mut stats = RedactionReport::default();
        let text = "bound to 127.0.0.1 version 1.2.3.4";
        assert_eq!(redactor.redact_text(text, &mut stats), text);
        assert_eq!(stats.ips_redacted, 0);
    }

    #[test]
    fn bounds_breadcrumbs_and_logs_to_most_recent_entries() {
        let mut builder = CrashReportBuilder::new("overflow test")
            .max_breadcrumbs(2)
            .max_logs(2);

        for i in 0..5u64 {
            builder = builder
                .breadcrumb(Breadcrumb {
                    timestamp_ms: i,
                    category: "ui".to_owned(),
                    message: format!("crumb-{i}"),
                    level: CrashSeverity::Warning,
                    data: BTreeMap::new(),
                })
                .log_entry(LogEntry {
                    timestamp_ms: i,
                    level: "INFO".to_owned(),
                    target: "cairn".to_owned(),
                    message: format!("log-{i}"),
                });
        }

        let report = builder.build();
        assert_eq!(report.breadcrumbs.len(), 2);
        assert_eq!(report.breadcrumbs[0].message, "crumb-3");
        assert_eq!(report.breadcrumbs[1].message, "crumb-4");
        assert_eq!(report.logs.len(), 2);
        assert_eq!(report.logs[0].message, "log-3");
        assert_eq!(report.logs[1].message, "log-4");
    }

    #[test]
    fn json_roundtrip_and_markdown_export_escape_special_syntax() {
        let report = CrashReportBuilder::new("render failure")
            .report_id("rpt-md")
            .created_at_unix_secs(1234)
            .system(test_system())
            .tag("scene", "a | b\nnext")
            .panic(PanicInfo {
                message: "boom | bang".to_owned(),
                location: Some("main.rs:1".to_owned()),
                thread_name: None,
                backtrace: Some("line with ```fence``` inside".to_owned()),
            })
            .attachment(Attachment::new(
                "../../evil/report.log",
                "text/plain",
                "secret=topsecret",
            ))
            .build();

        let json = report.to_json_pretty().expect("serialize json");
        let parsed = CrashReport::from_json_str(&json).expect("deserialize json");
        assert_eq!(parsed, report);

        let md = report.to_markdown();
        assert!(md.contains("# Crash Report"));
        assert!(md.contains("````text"));
        assert!(md.contains("a \\| b next"));
        assert!(md.contains("boom \\| bang"));
        assert!(md.contains("## Attachments"));
    }

    #[test]
    fn bundle_sanitizes_and_deduplicates_attachment_names() {
        let report = CrashReportBuilder::new("bundle test")
            .report_id("rpt-bundle")
            .created_at_unix_secs(42)
            .system(test_system())
            .attachment(Attachment::new("../../logs/debug.log", "text/plain", "one"))
            .attachment(Attachment::new("debug.log", "text/plain", "two"))
            .build();

        let bundle = CrashReportBundle::from_report(report).expect("build bundle");
        assert!(bundle.attachments.contains_key("debug.log"));
        assert!(bundle.attachments.contains_key("debug-2.log"));
        assert!(!bundle.file_names().iter().any(|p| p.contains("..")));
        assert!(bundle.total_bytes() > 0);
    }

    #[test]
    fn bundle_writes_expected_files_to_temp_dir() {
        let unique = format!(
            "cairn_crash_bundle_test_{}_{}",
            std::process::id(),
            current_unix_secs()
        );
        let dir = std::env::temp_dir().join(unique);
        let _ = fs::remove_dir_all(&dir);

        let report = CrashReportBuilder::new("disk write test")
            .report_id("rpt-disk")
            .created_at_unix_secs(99)
            .system(test_system())
            .attachment(Attachment::new("notes.txt", "text/plain", "hello"))
            .build();

        let bundle = CrashReportBundle::from_report(report).expect("build bundle");
        bundle.write_to_dir(&dir).expect("write bundle");

        assert!(dir.join("manifest.json").is_file());
        assert!(dir.join("report.json").is_file());
        assert!(dir.join("summary.md").is_file());
        assert!(dir.join("attachments").join("notes.txt").is_file());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn handles_utf8_and_empty_inputs_safely() {
        let redactor = Redactor::new(RedactionConfig {
            redact_ip_addresses: true,
            ..Default::default()
        });
        let mut stats = RedactionReport::default();
        assert_eq!(redactor.redact_text("", &mut stats), "");
        let unicode = "こんにちは 🌍 token=xyz12345678 日本語";
        let out = redactor.redact_text(unicode, &mut stats);
        assert!(out.contains("こんにちは 🌍"));
        assert!(out.contains("日本語"));
        assert!(out.contains(REDACTED_SECRET));
    }
}
