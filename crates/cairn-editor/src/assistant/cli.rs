//! Runs an assistant that the user has installed: Claude Code, Codex or OpenCode.
//!
//! The program signs in with the user's own account. It starts in a private folder, and the model
//! gets no shell, no files and no web access, only the tools of the editor. OpenCode still loads the
//! plugins that its user configured, as some sign-ins depend on them.
use super::server::{PATIENCE, Server};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, Sender, channel},
};

const TOKEN: &str = "CAIRN_ASSISTANT_TOKEN";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Program {
    #[default]
    Claude,
    Codex,
    OpenCode,
}

impl Program {
    pub const ALL: [Self; 3] = [Self::Claude, Self::Codex, Self::OpenCode];

    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
        }
    }

    fn file(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
        }
    }

    pub fn find(self) -> Option<PathBuf> {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        let extra = home.map(|h| Path::new(&h).join(".local").join("bin"));
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path)
            .chain(extra)
            .find_map(|dir| self.in_dir(&dir))
    }

    fn in_dir(self, dir: &Path) -> Option<PathBuf> {
        if !dir.is_absolute() {
            return None;
        }
        if !cfg!(windows) {
            return Some(dir.join(self.file())).filter(|p| p.is_file());
        }
        // npm puts a script beside the real program. Only the program can be stopped cleanly.
        let packaged = match self {
            Self::Claude => "@anthropic-ai/claude-code/bin/claude.exe",
            Self::Codex => "@openai/codex/bin/codex.exe",
            Self::OpenCode => "@opencode/cli/bin/opencode.exe",
        };
        [
            dir.join(format!("{}.exe", self.file())),
            dir.join("node_modules").join(packaged),
            dir.join(format!("{}.cmd", self.file())),
        ]
        .into_iter()
        .find(|p| p.is_file())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Identifier that continues the conversation with the next message.
    Session(String),
    /// A new message begins.
    Paragraph,
    /// More text of the current message.
    Text(String),
    /// The assistant writes a tool call. Large ones take a while, so their text is passed on.
    Draft {
        tool: String,
    },
    DraftText(String),
    Failed(String),
    /// The program ended.
    Ended,
}

pub struct Run {
    child: Child,
    events: Receiver<Event>,
}

pub struct Request<'a> {
    pub program: Program,
    pub prompt: &'a str,
    pub instructions: &'a str,
    pub session: Option<&'a str>,
    /// Without one the program uses its own default.
    pub model: Option<&'a str>,
    pub folder: &'a Path,
}

/// Creates the folder for the programs, which only this user can enter.
fn private_folder(folder: &Path) -> Result<()> {
    if let Some(parent) = folder.parent() {
        std::fs::create_dir_all(parent)?;
    }
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        builder
    };
    #[cfg(not(unix))]
    let builder = std::fs::DirBuilder::new();
    match builder.create(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
        _ => {}
    }
    let kind = std::fs::symlink_metadata(folder)?.file_type();
    ensure!(kind.is_dir(), "{} is not a folder", folder.display());
    Ok(())
}

/// Writes a new file in place of an old one, without following a link to somewhere else.
fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    std::fs::File::create_new(path)?.write_all(bytes)?;
    Ok(())
}

impl Run {
    pub fn start(server: &Server, request: &Request) -> Result<Self> {
        let Request {
            program,
            prompt,
            instructions,
            session,
            model,
            folder,
        } = *request;
        let file = program.find().with_context(|| {
            format!(
                "{} is not installed, or not on PATH. Install it and sign in once in a terminal.",
                program.label()
            )
        })?;
        private_folder(folder)?;
        let patience = PATIENCE.as_secs();
        let mut command = Command::new(file);
        command.current_dir(folder).env(TOKEN, server.token());
        // Only Claude Code takes instructions apart from the message.
        let first = match (program, session) {
            (Program::Claude, _) | (_, Some(_)) => prompt.to_owned(),
            _ => format!("{instructions}\n\n---\n\nRequest of the user:\n{prompt}"),
        };
        match program {
            Program::Claude => {
                let config = json!({"mcpServers": {"cairn": {
                    "type": "http", "url": server.url(),
                    "headers": {"Authorization": format!("Bearer ${{{TOKEN}}}")},
                }}});
                let path = folder.join("tools.json");
                replace(&path, config.to_string().as_bytes())?;
                command.env("MCP_TOOL_TIMEOUT", (patience * 1000).to_string());
                command.args([
                    "-p",
                    "--output-format",
                    "stream-json",
                    "--verbose",
                    "--include-partial-messages",
                    "--strict-mcp-config",
                    "--tools",
                    "",
                    "--allowedTools",
                    "mcp__cairn__*",
                    "--setting-sources",
                    "",
                    "--system-prompt",
                    instructions,
                    "--mcp-config",
                ]);
                command.arg(path);
                if let Some(model) = model {
                    command.args(["--model", model]);
                }
                if let Some(id) = session {
                    command.args(["--resume", id]);
                }
            }
            Program::Codex => {
                command.arg("exec");
                if session.is_some() {
                    command.arg("resume");
                }
                command.args([
                    "--json",
                    "--skip-git-repo-check",
                    "--ignore-user-config",
                    "--ignore-rules",
                ]);
                for feature in [
                    "shell_tool",
                    "apps",
                    "browser_use",
                    "computer_use",
                    "plugins",
                    "image_generation",
                    "multi_agent",
                ] {
                    command.args(["--disable", feature]);
                }
                for setting in [
                    "sandbox_mode=\"read-only\"".to_owned(),
                    "approval_policy=\"never\"".to_owned(),
                    "web_search=\"disabled\"".to_owned(),
                    format!("mcp_servers.cairn.url=\"{}\"", server.url()),
                    format!("mcp_servers.cairn.bearer_token_env_var=\"{TOKEN}\""),
                    "mcp_servers.cairn.default_tools_approval_mode=\"approve\"".to_owned(),
                    format!("mcp_servers.cairn.tool_timeout_sec={patience}"),
                ] {
                    command.arg("-c").arg(setting);
                }
                if let Some(model) = model {
                    command.args(["--model", model]);
                }
                if let Some(id) = session {
                    command.arg(id);
                }
                command.arg("-");
            }
            Program::OpenCode => {
                let config = json!({
                    "mcp": {"cairn": {
                        "type": "remote", "url": server.url(), "enabled": true, "timeout": patience * 1000,
                        "headers": {"Authorization": format!("Bearer {{env:{TOKEN}}}")},
                    }},
                    "permission": {"*": "deny", "cairn_*": "allow"},
                });
                // The shared background service would ignore these permissions.
                command
                    .env("OPENCODE_CONFIG_CONTENT", config.to_string())
                    .args(["run", "--standalone", "--format", "json"]);
                if let Some(model) = model {
                    command.args(["--model", model]);
                }
                if let Some(id) = session {
                    command.args(["--session", id]);
                }
            }
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // no console window
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command
            .spawn()
            .with_context(|| format!("cannot start {}", program.label()))?;
        let mut stdin = child.stdin.take().context("no input")?;
        let stdout = child.stdout.take().context("no output")?;
        let stderr = child.stderr.take().context("no error output")?;
        std::thread::spawn(move || {
            let _ = stdin.write_all(first.as_bytes());
        });
        let (send, events) = channel();
        std::thread::spawn(move || {
            let errors = std::thread::spawn(move || {
                let mut text = String::new();
                let _ = stderr.take(64 * 1024).read_to_string(&mut text);
                text
            });
            let heard = read(program, BufReader::new(stdout), &send);
            let errors = errors.join().unwrap_or_default();
            if !heard {
                let last = errors.lines().rev().find(|l| !l.trim().is_empty());
                let _ = send.send(Event::Failed(match last {
                    Some(line) => format!("{} ended early: {line}", program.label()),
                    None => format!("{} ended without an answer.", program.label()),
                }));
            }
            let _ = send.send(Event::Ended);
        });
        Ok(Self { child, events })
    }

    pub fn next_event(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    /// Ends the program with everything that it started.
    pub fn stop(&mut self) {
        let id = self.child.id().to_string();
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = Command::new("taskkill")
                .args(["/T", "/F", "/PID", &id])
                .creation_flags(0x0800_0000)
                .output();
        }
        #[cfg(unix)]
        let _ = Command::new("kill")
            .args(["--", &format!("-{id}")])
            .output();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            self.stop();
        }
    }
}

/// Passes events on until the output ends. False if there was no answer and no error in it.
fn read(program: Program, output: impl BufRead, send: &Sender<Event>) -> bool {
    let mut heard = false;
    for line in output.lines() {
        let Ok(line) = line else { break };
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        for event in parse(program, &value) {
            heard |= matches!(
                event,
                Event::Text(_) | Event::Failed(_) | Event::Draft { .. }
            );
            if send.send(event).is_err() {
                return true;
            }
        }
    }
    heard
}

fn parse(program: Program, v: &Value) -> Vec<Event> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let message = |v: &Value| vec![Event::Paragraph, Event::Text(text(v))];
    match (program, v["type"].as_str().unwrap_or_default()) {
        (Program::Claude, "system") if v["subtype"] == "init" => {
            let failed = v["mcp_servers"][0]["status"] == "failed";
            let mut events = vec![Event::Session(text(&v["session_id"]))];
            if failed {
                events.push(Event::Failed(
                    "The tools of the editor did not connect.".into(),
                ));
            }
            events
        }
        (Program::Claude, "stream_event") => {
            let event = &v["event"];
            match event["type"].as_str().unwrap_or_default() {
                "content_block_start" => match event["content_block"]["type"].as_str() {
                    Some("text") => vec![Event::Paragraph],
                    Some("tool_use") => vec![Event::Draft {
                        tool: tool_name(&text(&event["content_block"]["name"])),
                    }],
                    _ => vec![],
                },
                "content_block_delta" => match event["delta"]["type"].as_str() {
                    Some("text_delta") => vec![Event::Text(text(&event["delta"]["text"]))],
                    Some("input_json_delta") => {
                        vec![Event::DraftText(text(&event["delta"]["partial_json"]))]
                    }
                    _ => vec![],
                },
                _ => vec![],
            }
        }
        (Program::Claude, "result") if v["is_error"] == true => {
            vec![Event::Failed(text(&v["result"]))]
        }
        (Program::Codex, "thread.started") => vec![Event::Session(text(&v["thread_id"]))],
        (Program::Codex, "item.completed") if v["item"]["type"] == "agent_message" => {
            message(&v["item"]["text"])
        }
        (Program::Codex, "turn.failed") => vec![Event::Failed(text(&v["error"]["message"]))],
        (Program::OpenCode, "step_start") => vec![Event::Session(text(&v["sessionID"]))],
        (Program::OpenCode, "text") => message(&v["part"]["text"]),
        (Program::OpenCode, "error") => {
            let e = &v["error"];
            let detail = [&e["data"]["message"], &e["message"], &e["name"]];
            let found = detail.iter().find_map(|d| d.as_str());
            vec![Event::Failed(found.unwrap_or("OpenCode failed.").into())]
        }
        _ => vec![],
    }
}

fn tool_name(name: &str) -> String {
    name.rsplit("__").next().unwrap_or(name).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(program: Program, lines: &str) -> Vec<Event> {
        let (send, receive) = channel();
        read(program, lines.as_bytes(), &send);
        drop(send);
        receive.iter().collect()
    }

    #[test]
    fn output_of_all_three_programs_is_understood() {
        let text = |t: &str| Event::Text(t.into());
        let claude = r#"{"type":"system","subtype":"init","session_id":"s1","mcp_servers":[{"name":"cairn","status":"connected"}]}
{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","name":"mcp__cairn__build_model","input":{}}}}
{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"name\""}}}
{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}}
{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Crate placed."}}}
not json
{"type":"result","is_error":false,"result":"Crate placed."}"#;
        assert_eq!(
            events(Program::Claude, claude),
            [
                Event::Session("s1".into()),
                Event::Draft {
                    tool: "build_model".into()
                },
                Event::DraftText("{\"name\"".into()),
                Event::Paragraph,
                text("Crate placed."),
            ]
        );
        let codex = r#"{"type":"thread.started","thread_id":"t1"}
{"type":"item.completed","item":{"id":"item_1","type":"error","message":"a warning"}}
{"type":"item.completed","item":{"id":"item_4","type":"agent_message","text":"Done."}}
{"type":"turn.failed","error":{"message":"limit reached"}}"#;
        assert_eq!(
            events(Program::Codex, codex),
            [
                Event::Session("t1".into()),
                Event::Paragraph,
                text("Done."),
                Event::Failed("limit reached".into()),
            ]
        );
        let opencode = r#"{"type":"step_start","sessionID":"ses_1","part":{"type":"step-start"}}
{"type":"text","sessionID":"ses_1","part":{"type":"text","text":"Done."}}
{"type":"error","error":{"name":"APIError","data":{"message":"no credit"}}}"#;
        assert_eq!(
            events(Program::OpenCode, opencode),
            [
                Event::Session("ses_1".into()),
                Event::Paragraph,
                text("Done."),
                Event::Failed("no credit".into()),
            ]
        );
    }

    #[test]
    fn silence_counts_as_a_failure() {
        let (send, _receive) = channel();
        assert!(!read(
            Program::Codex,
            &b"{\"type\":\"turn.started\"}\n"[..],
            &send
        ));
    }
}
