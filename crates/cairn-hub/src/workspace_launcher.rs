//! Editor launch command builder for the Cairnengine hub.
//!
//! Provides a validated, serializable configuration ([`EditorLaunchConfig`])
//! that compiles into a [`LaunchCommand`] with GPU backend selection,
//! viewport resolution, headless/MCP flags, environment variables, and
//! shell-aware argument quoting.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::str::FromStr;

/// GPU rendering backend passed to the editor process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuBackend {
    /// Let the editor choose the best backend for the current platform.
    #[default]
    Auto,
    /// Vulkan backend.
    Vulkan,
    /// Direct3D 12 backend.
    D3D12,
    /// WebGPU backend.
    WebGpu,
}

impl GpuBackend {
    /// Returns the CLI flag value used for `--gpu-backend`.
    #[must_use]
    pub const fn as_cli_value(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Vulkan => "vulkan",
            Self::D3D12 => "d3d12",
            Self::WebGpu => "webgpu",
        }
    }

    /// Returns all supported backend variants.
    #[must_use]
    pub const fn all() -> [Self; 4] {
        [Self::Auto, Self::Vulkan, Self::D3D12, Self::WebGpu]
    }
}

impl fmt::Display for GpuBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_cli_value())
    }
}

impl FromStr for GpuBackend {
    type Err = LaunchConfigError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "vulkan" | "vk" => Ok(Self::Vulkan),
            "d3d12" | "dx12" => Ok(Self::D3D12),
            "webgpu" | "wgpu" => Ok(Self::WebGpu),
            _ => Err(LaunchConfigError::InvalidGpuBackend(s.to_owned())),
        }
    }
}

/// Viewport or offscreen render-target resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LaunchResolution {
    /// Width in pixels (must be greater than zero).
    pub width: u32,
    /// Height in pixels (must be greater than zero).
    pub height: u32,
}

impl LaunchResolution {
    /// 1280×720 preset.
    pub const HD_720P: Self = Self::new(1280, 720);
    /// 1920×1080 preset.
    pub const FHD_1080P: Self = Self::new(1920, 1080);
    /// 2560×1440 preset.
    pub const QHD_1440P: Self = Self::new(2560, 1440);
    /// 3840×2160 preset.
    pub const UHD_4K: Self = Self::new(3840, 2160);

    /// Creates a new resolution.
    #[must_use]
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    /// Validates that both dimensions are non-zero.
    pub fn validate(&self) -> Result<(), LaunchConfigError> {
        if self.width == 0 || self.height == 0 {
            return Err(LaunchConfigError::InvalidResolution {
                width: self.width,
                height: self.height,
            });
        }
        Ok(())
    }

    /// Formats the resolution as `WIDTHxHEIGHT` for CLI arguments.
    #[must_use]
    pub fn format_arg(&self) -> String {
        format!("{}x{}", self.width, self.height)
    }
}

impl Default for LaunchResolution {
    fn default() -> Self {
        Self::HD_720P
    }
}

impl fmt::Display for LaunchResolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

/// Optional Model Context Protocol (MCP) server flags for the launched editor.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct McpLaunchOptions {
    /// Whether to start the editor with its MCP endpoint enabled.
    pub enabled: bool,
    /// Optional bind address (for example `127.0.0.1:7777`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind_addr: Option<String>,
    /// Optional TCP port override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Optional environment variable name holding an authentication token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_token_env: Option<String>,
}

impl McpLaunchOptions {
    /// Returns options with MCP enabled and default networking settings.
    #[must_use]
    pub fn enabled() -> Self {
        Self {
            enabled: true,
            ..Self::default()
        }
    }

    /// Sets the bind address (for example `127.0.0.1:7777`).
    #[must_use]
    pub fn with_bind_addr(mut self, addr: impl Into<String>) -> Self {
        self.bind_addr = Some(addr.into());
        self
    }

    /// Sets the MCP port.
    #[must_use]
    pub fn with_port(mut self, port: u16) -> Self {
        self.port = Some(port);
        self
    }

    /// Sets the environment variable name supplying the MCP auth token.
    #[must_use]
    pub fn with_auth_token_env(mut self, env_key: impl Into<String>) -> Self {
        self.auth_token_env = Some(env_key.into());
        self
    }
}

/// Target shell syntax for formatting quoted command lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShellStyle {
    /// POSIX shells (`sh`, `bash`, `zsh`).
    #[default]
    Posix,
    /// Windows Command Prompt (`cmd.exe`) / CRT argument splitting.
    WindowsCmd,
    /// PowerShell (`pwsh` / Windows PowerShell).
    PowerShell,
}

impl ShellStyle {
    /// Returns the default shell style for the current compilation target.
    #[must_use]
    pub const fn native() -> Self {
        if cfg!(windows) {
            Self::PowerShell
        } else {
            Self::Posix
        }
    }
}

/// Validation errors returned when building a launch command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchConfigError {
    /// The editor executable path is empty.
    EmptyExecutablePath,
    /// The project path is empty.
    EmptyProjectPath,
    /// An unrecognised GPU backend string was supplied.
    InvalidGpuBackend(String),
    /// One or both resolution dimensions were zero.
    InvalidResolution {
        /// Requested width.
        width: u32,
        /// Requested height.
        height: u32,
    },
    /// An environment variable name is empty or contains invalid characters.
    InvalidEnvKey(String),
    /// An argument or value contains a NUL byte (`\0`).
    ContainsNulByte(String),
}

impl fmt::Display for LaunchConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyExecutablePath => f.write_str("editor executable path must not be empty"),
            Self::EmptyProjectPath => f.write_str("project path must not be empty"),
            Self::InvalidGpuBackend(value) => write!(f, "unknown GPU backend: '{value}'"),
            Self::InvalidResolution { width, height } => {
                write!(
                    f,
                    "invalid resolution {width}x{height}: dimensions must be > 0"
                )
            }
            Self::InvalidEnvKey(key) => write!(f, "invalid environment variable key: '{key}'"),
            Self::ContainsNulByte(field) => {
                write!(f, "{field} must not contain NUL bytes")
            }
        }
    }
}

impl std::error::Error for LaunchConfigError {}

/// Declarative configuration for launching the Cairnengine editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorLaunchConfig {
    /// Path to the editor executable.
    pub executable: PathBuf,
    /// Path to the project directory or project manifest.
    pub project_path: PathBuf,
    /// Requested GPU backend.
    #[serde(default)]
    pub gpu_backend: GpuBackend,
    /// Optional viewport or offscreen resolution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<LaunchResolution>,
    /// Start in fullscreen mode (ignored when `headless` is `true`).
    #[serde(default)]
    pub fullscreen: bool,
    /// Run without creating a native window.
    #[serde(default)]
    pub headless: bool,
    /// MCP server flags.
    #[serde(default)]
    pub mcp: McpLaunchOptions,
    /// Optional scene identifier or path to open immediately.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    /// Extra environment variables injected into the editor process.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// Additional raw CLI arguments appended after structured flags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_args: Vec<String>,
    /// Optional working directory override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<PathBuf>,
}

impl EditorLaunchConfig {
    /// Creates a new launch configuration with default backend and windowed mode.
    #[must_use]
    pub fn new(executable: impl Into<PathBuf>, project_path: impl Into<PathBuf>) -> Self {
        Self {
            executable: executable.into(),
            project_path: project_path.into(),
            gpu_backend: GpuBackend::Auto,
            resolution: None,
            fullscreen: false,
            headless: false,
            mcp: McpLaunchOptions::default(),
            scene: None,
            env: BTreeMap::new(),
            extra_args: Vec::new(),
            working_dir: None,
        }
    }

    /// Selects the GPU rendering backend.
    #[must_use]
    pub fn with_gpu_backend(mut self, backend: GpuBackend) -> Self {
        self.gpu_backend = backend;
        self
    }

    /// Sets the target window or offscreen render resolution.
    #[must_use]
    pub fn with_resolution(mut self, width: u32, height: u32) -> Self {
        self.resolution = Some(LaunchResolution::new(width, height));
        self
    }

    /// Toggles fullscreen mode (ignored if `headless` is enabled).
    #[must_use]
    pub fn with_fullscreen(mut self, fullscreen: bool) -> Self {
        self.fullscreen = fullscreen;
        self
    }

    /// Toggles headless mode.
    #[must_use]
    pub fn with_headless(mut self, headless: bool) -> Self {
        self.headless = headless;
        self
    }

    /// Replaces the MCP launch options.
    #[must_use]
    pub fn with_mcp(mut self, mcp: McpLaunchOptions) -> Self {
        self.mcp = mcp;
        self
    }

    /// Enables MCP with default options.
    #[must_use]
    pub fn enable_mcp(mut self) -> Self {
        self.mcp.enabled = true;
        self
    }

    /// Sets an initial scene to open.
    #[must_use]
    pub fn with_scene(mut self, scene: impl Into<String>) -> Self {
        self.scene = Some(scene.into());
        self
    }

    /// Adds or overrides an environment variable.
    #[must_use]
    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.insert(key.into(), value.into());
        self
    }

    /// Appends a single extra CLI argument.
    #[must_use]
    pub fn with_extra_arg(mut self, arg: impl Into<String>) -> Self {
        self.extra_args.push(arg.into());
        self
    }

    /// Appends multiple extra CLI arguments.
    #[must_use]
    pub fn with_extra_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.extra_args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Sets an explicit working directory for the launched process.
    #[must_use]
    pub fn with_working_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.working_dir = Some(dir.into());
        self
    }

    /// Validates all configuration fields before building a command.
    pub fn validate(&self) -> Result<(), LaunchConfigError> {
        let exe = path_to_string(&self.executable);
        if exe.trim().is_empty() {
            return Err(LaunchConfigError::EmptyExecutablePath);
        }
        check_no_nul(&exe, "executable path")?;

        let project = path_to_string(&self.project_path);
        if project.trim().is_empty() {
            return Err(LaunchConfigError::EmptyProjectPath);
        }
        check_no_nul(&project, "project path")?;

        if let Some(resolution) = &self.resolution {
            resolution.validate()?;
        }

        if let Some(scene) = &self.scene {
            check_no_nul(scene, "scene")?;
        }

        if let Some(addr) = &self.mcp.bind_addr {
            check_no_nul(addr, "mcp.bind_addr")?;
        }

        if let Some(token_env) = &self.mcp.auth_token_env {
            validate_env_key(token_env)?;
        }

        if let Some(dir) = &self.working_dir {
            check_no_nul(&path_to_string(dir), "working_dir")?;
        }

        for (key, value) in &self.env {
            validate_env_key(key)?;
            check_no_nul(value, "environment variable value")?;
        }

        for arg in &self.extra_args {
            check_no_nul(arg, "extra_args")?;
        }

        Ok(())
    }

    /// Validates this configuration and builds an executable [`LaunchCommand`].
    ///
    /// Note: when `headless` is `true`, the `--fullscreen` flag is omitted even
    /// if `self.fullscreen` is set.
    pub fn build(&self) -> Result<LaunchCommand, LaunchConfigError> {
        self.validate()?;

        let program = path_to_string(&self.executable);
        let project = path_to_string(&self.project_path);
        let mut args = Vec::new();

        args.push("--project".to_owned());
        args.push(project);

        if self.gpu_backend != GpuBackend::Auto {
            args.push("--gpu-backend".to_owned());
            args.push(self.gpu_backend.as_cli_value().to_owned());
        }

        if let Some(resolution) = &self.resolution {
            args.push("--resolution".to_owned());
            args.push(resolution.format_arg());
        }

        if self.headless {
            args.push("--headless".to_owned());
        } else if self.fullscreen {
            args.push("--fullscreen".to_owned());
        }

        if self.mcp.enabled {
            args.push("--mcp".to_owned());
            if let Some(addr) = &self.mcp.bind_addr {
                args.push("--mcp-addr".to_owned());
                args.push(addr.clone());
            }
            if let Some(port) = self.mcp.port {
                args.push("--mcp-port".to_owned());
                args.push(port.to_string());
            }
            if let Some(token_env) = &self.mcp.auth_token_env {
                args.push("--mcp-auth-env".to_owned());
                args.push(token_env.clone());
            }
        }

        if let Some(scene) = &self.scene {
            args.push("--scene".to_owned());
            args.push(scene.clone());
        }

        args.extend(self.extra_args.iter().cloned());

        let working_dir = self.working_dir.as_deref().map(path_to_string);

        Ok(LaunchCommand {
            program,
            args,
            env: self.env.clone(),
            working_dir,
        })
    }
}

/// Built editor launch command ready for spawning or shell formatting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchCommand {
    /// Executable path or program name.
    pub program: String,
    /// Ordered CLI arguments (excluding `program`).
    pub args: Vec<String>,
    /// Environment variables to set for the child process.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// Optional working directory override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<String>,
}

impl LaunchCommand {
    /// Formats the program and arguments using the requested shell quoting rules.
    #[must_use]
    pub fn to_command_line(&self, style: ShellStyle) -> String {
        let mut parts = Vec::with_capacity(1 + self.args.len());
        parts.push(quote_arg(&self.program, style));
        for arg in &self.args {
            parts.push(quote_arg(arg, style));
        }
        parts.join(" ")
    }

    /// Formats environment assignments and the command line for the target shell.
    #[must_use]
    pub fn to_shell_string(&self, style: ShellStyle) -> String {
        let cmd = self.to_command_line(style);
        if self.env.is_empty() {
            return match style {
                ShellStyle::PowerShell => format!("& {cmd}"),
                ShellStyle::Posix | ShellStyle::WindowsCmd => cmd,
            };
        }

        match style {
            ShellStyle::Posix => {
                let mut parts = Vec::with_capacity(self.env.len() + 1);
                for (key, value) in &self.env {
                    parts.push(format!("{key}={}", quote_arg(value, style)));
                }
                parts.push(cmd);
                parts.join(" ")
            }
            ShellStyle::WindowsCmd => {
                let mut statements = Vec::with_capacity(self.env.len() + 1);
                for (key, value) in &self.env {
                    statements.push(format!("set \"{key}={value}\""));
                }
                statements.push(cmd);
                statements.join(" && ")
            }
            ShellStyle::PowerShell => {
                let mut statements = Vec::with_capacity(self.env.len() + 1);
                for (key, value) in &self.env {
                    statements.push(format!("$env:{key} = {}", quote_arg(value, style)));
                }
                statements.push(format!("& {cmd}"));
                statements.join("; ")
            }
        }
    }

    /// Converts this launch specification into a [`std::process::Command`].
    #[must_use]
    pub fn to_std_command(&self) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args);
        cmd.envs(&self.env);
        if let Some(dir) = &self.working_dir {
            cmd.current_dir(dir);
        }
        cmd
    }
}

/// Quotes a single CLI argument for the given [`ShellStyle`].
#[must_use]
pub fn quote_arg(arg: &str, style: ShellStyle) -> String {
    match style {
        ShellStyle::Posix => quote_posix(arg),
        ShellStyle::WindowsCmd => quote_windows_cmd(arg),
        ShellStyle::PowerShell => quote_powershell(arg),
    }
}

/// Quotes an argument using POSIX single-quote semantics.
///
/// Safe ASCII tokens containing only `[A-Za-z0-9_./:=+-]` are returned unquoted.
#[must_use]
pub fn quote_posix(arg: &str) -> String {
    if arg.is_empty() {
        return "''".to_owned();
    }
    if arg.bytes().all(is_safe_unquoted_byte) {
        return arg.to_owned();
    }

    let mut out = String::with_capacity(arg.len() + 2);
    out.push('\'');
    for ch in arg.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// Quotes an argument using Windows CRT / `CommandLineToArgvW` double-quote rules.
///
/// Backslashes immediately preceding a double quote or the closing quote are
/// doubled so the target process receives the exact literal string.
#[must_use]
pub fn quote_windows_cmd(arg: &str) -> String {
    if arg.is_empty() {
        return "\"\"".to_owned();
    }
    if arg.bytes().all(is_safe_unquoted_byte) {
        return arg.to_owned();
    }

    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;

    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                for _ in 0..(backslashes * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                backslashes = 0;
            }
            _ => {
                for _ in 0..backslashes {
                    out.push('\\');
                }
                backslashes = 0;
                out.push(ch);
            }
        }
    }

    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Quotes an argument using PowerShell single-quote semantics.
///
/// Embedded single quotes are escaped by doubling them (`''`).
#[must_use]
pub fn quote_powershell(arg: &str) -> String {
    if arg.is_empty() {
        return "''".to_owned();
    }
    if arg.bytes().all(is_safe_unquoted_byte) {
        return arg.to_owned();
    }

    let mut out = String::with_capacity(arg.len() + 2);
    out.push('\'');
    for ch in arg.chars() {
        if ch == '\'' {
            out.push_str("''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

fn is_safe_unquoted_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'/' | b':' | b'=' | b'+' | b'-')
}

fn path_to_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn check_no_nul(value: &str, field: &str) -> Result<(), LaunchConfigError> {
    if value.contains('\0') {
        return Err(LaunchConfigError::ContainsNulByte(field.to_owned()));
    }
    Ok(())
}

fn validate_env_key(key: &str) -> Result<(), LaunchConfigError> {
    if key.is_empty() {
        return Err(LaunchConfigError::InvalidEnvKey(key.to_owned()));
    }
    let valid = key
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !valid || key.as_bytes()[0].is_ascii_digit() {
        return Err(LaunchConfigError::InvalidEnvKey(key.to_owned()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_backend_roundtrip_and_aliases() {
        for backend in GpuBackend::all() {
            let parsed = GpuBackend::from_str(backend.as_cli_value()).expect("valid backend");
            assert_eq!(parsed, backend);
            assert_eq!(backend.to_string(), backend.as_cli_value());
        }
        assert_eq!(GpuBackend::from_str("vk"), Ok(GpuBackend::Vulkan));
        assert_eq!(GpuBackend::from_str("DX12"), Ok(GpuBackend::D3D12));
        assert_eq!(GpuBackend::from_str("wgpu"), Ok(GpuBackend::WebGpu));
        assert_eq!(
            GpuBackend::from_str("metal"),
            Err(LaunchConfigError::InvalidGpuBackend("metal".to_owned()))
        );
    }

    #[test]
    fn build_minimal_config_omits_default_auto_backend() {
        let cfg = EditorLaunchConfig::new("cairn-editor", "/projects/demo");
        let cmd = cfg.build().expect("valid minimal config");

        assert_eq!(cmd.program, "cairn-editor");
        assert_eq!(cmd.args, vec!["--project", "/projects/demo"]);
        assert!(cmd.env.is_empty());
        assert!(cmd.working_dir.is_none());
    }

    #[test]
    fn build_full_windowed_config() {
        let cfg = EditorLaunchConfig::new("bin/cairn-editor", "C:/My Projects/Demo")
            .with_gpu_backend(GpuBackend::Vulkan)
            .with_resolution(1920, 1080)
            .with_fullscreen(true)
            .with_mcp(
                McpLaunchOptions::enabled()
                    .with_bind_addr("127.0.0.1:7777")
                    .with_port(7777)
                    .with_auth_token_env("CAIRN_MCP_TOKEN"),
            )
            .with_scene("scenes/main.cairn")
            .with_env("RUST_LOG", "info")
            .with_extra_args(["--profile", "--no-splash"])
            .with_working_dir("C:/My Projects/Demo");

        let cmd = cfg.build().expect("valid full config");

        assert_eq!(
            cmd.args,
            vec![
                "--project",
                "C:/My Projects/Demo",
                "--gpu-backend",
                "vulkan",
                "--resolution",
                "1920x1080",
                "--fullscreen",
                "--mcp",
                "--mcp-addr",
                "127.0.0.1:7777",
                "--mcp-port",
                "7777",
                "--mcp-auth-env",
                "CAIRN_MCP_TOKEN",
                "--scene",
                "scenes/main.cairn",
                "--profile",
                "--no-splash",
            ]
        );
        assert_eq!(cmd.env.get("RUST_LOG").map(String::as_str), Some("info"));
        assert_eq!(cmd.working_dir.as_deref(), Some("C:/My Projects/Demo"));
    }

    #[test]
    fn headless_mode_emits_flag_and_suppresses_fullscreen() {
        let cfg = EditorLaunchConfig::new("cairn-editor", "proj")
            .with_gpu_backend(GpuBackend::WebGpu)
            .with_resolution(800, 600)
            .with_fullscreen(true)
            .with_headless(true)
            .enable_mcp();

        let cmd = cfg.build().expect("valid headless config");

        assert!(cmd.args.contains(&"--headless".to_owned()));
        assert!(!cmd.args.contains(&"--fullscreen".to_owned()));
        assert!(cmd.args.contains(&"--mcp".to_owned()));
        assert!(cmd.args.contains(&"webgpu".to_owned()));
        assert!(cmd.args.contains(&"800x600".to_owned()));
    }

    #[test]
    fn d3d12_backend_is_emitted() {
        let cfg =
            EditorLaunchConfig::new("cairn-editor.exe", "proj").with_gpu_backend(GpuBackend::D3D12);
        let cmd = cfg.build().expect("valid d3d12 config");
        assert_eq!(
            cmd.args,
            vec!["--project", "proj", "--gpu-backend", "d3d12"]
        );
    }

    #[test]
    fn mcp_subflags_ignored_when_disabled() {
        let cfg = EditorLaunchConfig::new("cairn-editor", "proj").with_mcp(McpLaunchOptions {
            enabled: false,
            bind_addr: Some("0.0.0.0:9000".to_owned()),
            port: Some(9000),
            auth_token_env: Some("TOKEN".to_owned()),
        });
        let cmd = cfg.build().expect("valid config");
        assert_eq!(cmd.args, vec!["--project", "proj"]);
    }

    #[test]
    fn validation_rejects_invalid_inputs() {
        assert_eq!(
            EditorLaunchConfig::new("   ", "proj").build(),
            Err(LaunchConfigError::EmptyExecutablePath)
        );
        assert_eq!(
            EditorLaunchConfig::new("exe", "").build(),
            Err(LaunchConfigError::EmptyProjectPath)
        );
        assert_eq!(
            EditorLaunchConfig::new("exe", "proj")
                .with_resolution(0, 720)
                .build(),
            Err(LaunchConfigError::InvalidResolution {
                width: 0,
                height: 720
            })
        );
        assert_eq!(
            EditorLaunchConfig::new("exe", "proj")
                .with_resolution(1280, 0)
                .build(),
            Err(LaunchConfigError::InvalidResolution {
                width: 1280,
                height: 0
            })
        );
        assert_eq!(
            EditorLaunchConfig::new("exe", "proj")
                .with_env("1BAD", "val")
                .build(),
            Err(LaunchConfigError::InvalidEnvKey("1BAD".to_owned()))
        );
        assert_eq!(
            EditorLaunchConfig::new("exe", "proj")
                .with_env("GOOD", "a\0b")
                .build(),
            Err(LaunchConfigError::ContainsNulByte(
                "environment variable value".to_owned()
            ))
        );
        assert_eq!(
            EditorLaunchConfig::new("exe", "proj")
                .with_extra_arg("bad\0arg")
                .build(),
            Err(LaunchConfigError::ContainsNulByte("extra_args".to_owned()))
        );
    }

    #[test]
    fn quote_posix_handles_edge_cases() {
        assert_eq!(quote_posix(""), "''");
        assert_eq!(quote_posix("simple/path-1.0"), "simple/path-1.0");
        assert_eq!(quote_posix("hello world"), "'hello world'");
        assert_eq!(quote_posix("it's"), "'it'\\''s'");
        assert_eq!(quote_posix("a$b"), "'a$b'");
    }

    #[test]
    fn quote_windows_cmd_handles_edge_cases() {
        assert_eq!(quote_windows_cmd(""), "\"\"");
        assert_eq!(quote_windows_cmd("simple_arg"), "simple_arg");
        assert_eq!(
            quote_windows_cmd("C:\\My Projects\\"),
            "\"C:\\My Projects\\\\\""
        );
        assert_eq!(quote_windows_cmd("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(quote_windows_cmd("a\\\"b"), "\"a\\\\\\\"b\"");
    }

    #[test]
    fn quote_powershell_handles_edge_cases() {
        assert_eq!(quote_powershell(""), "''");
        assert_eq!(quote_powershell("plain:value=1"), "plain:value=1");
        assert_eq!(quote_powershell("C:\\My Projects\\"), "'C:\\My Projects\\'");
        assert_eq!(quote_powershell("it's here"), "'it''s here'");
    }

    #[test]
    fn shell_string_formatting_includes_env() {
        let cmd = EditorLaunchConfig::new("cairn editor", "/my projects/a")
            .with_env("LOG_LEVEL", "debug trace")
            .with_gpu_backend(GpuBackend::Vulkan)
            .build()
            .expect("valid config");

        assert_eq!(
            cmd.to_shell_string(ShellStyle::Posix),
            "LOG_LEVEL='debug trace' 'cairn editor' --project '/my projects/a' --gpu-backend vulkan"
        );
        assert_eq!(
            cmd.to_shell_string(ShellStyle::PowerShell),
            "$env:LOG_LEVEL = 'debug trace'; & 'cairn editor' --project '/my projects/a' --gpu-backend vulkan"
        );
        assert_eq!(
            cmd.to_shell_string(ShellStyle::WindowsCmd),
            "set \"LOG_LEVEL=debug trace\" && \"cairn editor\" --project \"/my projects/a\" --gpu-backend vulkan"
        );
    }

    #[test]
    fn to_std_command_populates_fields() {
        let cmd = EditorLaunchConfig::new("cairn-editor", "demo")
            .with_gpu_backend(GpuBackend::Vulkan)
            .with_env("CAIRN_TEST", "1")
            .with_working_dir("demo")
            .build()
            .expect("valid config");

        let std_cmd = cmd.to_std_command();
        assert_eq!(std_cmd.get_program(), "cairn-editor");
        let args: Vec<_> = std_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, vec!["--project", "demo", "--gpu-backend", "vulkan"]);
        assert_eq!(std_cmd.get_current_dir(), Some(Path::new("demo")));
        let envs: Vec<_> = std_cmd.get_envs().collect();
        assert_eq!(envs.len(), 1);
        assert_eq!(envs[0].0, "CAIRN_TEST");
        assert_eq!(envs[0].1.and_then(|v| v.to_str()), Some("1"));
    }

    #[test]
    fn serde_roundtrip_preserves_config() {
        let cfg = EditorLaunchConfig::new("cairn-editor", "/proj")
            .with_gpu_backend(GpuBackend::D3D12)
            .with_resolution(2560, 1440)
            .with_headless(true)
            .with_mcp(McpLaunchOptions::enabled().with_port(8123))
            .with_env("RUST_LOG", "warn");

        let json = serde_json::to_string_pretty(&cfg).expect("serialize");
        let decoded: EditorLaunchConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded, cfg);
    }
}
