//! The models that each program offers, and the choice of the user.
use super::cli::Program;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{Receiver, channel},
};

/// A model as the program knows it and as the user reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub id: String,
    pub name: String,
}

/// What the user chose last. Without a model the program uses its own default.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub program: Program,
    models: HashMap<Program, String>,
}

impl Choice {
    fn path() -> PathBuf {
        crate::prefs_store::PreferencesIndex::default_path().with_file_name("assistant.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::path())
    }

    fn load_from(path: &Path) -> Self {
        let text = std::fs::read(path).unwrap_or_default();
        let mut choice: Self = serde_json::from_slice(&text).unwrap_or_default();
        choice.models.retain(|_, id| usable(id));
        choice
    }

    fn save_to(&self, path: &Path) -> Result<()> {
        cairn_base::atomic_write(path, &serde_json::to_vec_pretty(self)?)
    }

    pub fn model(&self) -> Option<&str> {
        self.models.get(&self.program).map(String::as_str)
    }

    pub fn set_model(&mut self, id: Option<String>) {
        match id {
            Some(id) => self.models.insert(self.program, id),
            None => self.models.remove(&self.program),
        };
    }
}

/// The id becomes an argument of a program, so it must not read as an option.
fn usable(id: &str) -> bool {
    (1..=120).contains(&id.len())
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./:#@[]".contains(&b))
}

/// Asks a program for its models on a thread of its own.
pub fn list(program: Program) -> Receiver<Vec<Model>> {
    let (send, answer) = channel();
    std::thread::spawn(move || {
        let _ = send.send(ask(program).unwrap_or_default());
    });
    answer
}

fn ask(program: Program) -> Option<Vec<Model>> {
    let arguments: &[&str] = match program {
        // Claude Code has no list, but names that always mean the newest version.
        Program::Claude => {
            let known = ["fable", "opus", "sonnet", "haiku"];
            return Some(known.map(|id| named(id, &capital(id))).into());
        }
        Program::Codex => &["debug", "models"],
        Program::OpenCode => &["models"],
    };
    let mut command = Command::new(program.find()?);
    command
        .args(arguments)
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // no console window
    }
    let output = command.output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    Some(match program {
        Program::Codex => codex(&text),
        _ => opencode(&text),
    })
}

fn named(id: &str, name: &str) -> Model {
    Model {
        id: id.to_owned(),
        name: name.to_owned(),
    }
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().map(|c| c.to_ascii_uppercase());
    first.into_iter().chain(letters).collect()
}

fn codex(text: &str) -> Vec<Model> {
    let catalog: Value = serde_json::from_str(text).unwrap_or_default();
    let models = catalog["models"].as_array().cloned().unwrap_or_default();
    models
        .iter()
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| {
            let id = m["slug"].as_str().filter(|id| usable(id))?;
            Some(named(id, m["display_name"].as_str().unwrap_or(id)))
        })
        .collect()
}

fn opencode(text: &str) -> Vec<Model> {
    text.lines()
        .map(str::trim)
        .filter(|id| id.contains('/') && usable(id))
        .map(|id| named(id, id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lists_of_the_programs_are_understood() {
        let text = r#"{"models": [
            {"slug": "gpt-a", "display_name": "GPT A", "visibility": "list"},
            {"slug": "secret", "display_name": "Secret", "visibility": "hide"},
            {"slug": "--config", "display_name": "Trick", "visibility": "list"}]}"#;
        assert_eq!(codex(text), [named("gpt-a", "GPT A")]);
        assert_eq!(codex("not json"), []);
        let text = "Updating...\nopencode/big-pickle\r\nclaude-agent/opus\n--x/y\n";
        let ids: Vec<_> = opencode(text).into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["opencode/big-pickle", "claude-agent/opus"]);
    }

    #[test]
    fn each_program_remembers_its_own_model() {
        let file = std::env::temp_dir().join(format!("cairn-choice-{}.json", std::process::id()));
        let mut choice = Choice::default();
        choice.set_model(Some("opus".into()));
        choice.program = Program::Codex;
        assert_eq!(choice.model(), None);
        choice.set_model(Some("gpt-a".into()));
        choice.save_to(&file).unwrap();
        let mut read = Choice::load_from(&file);
        assert_eq!(read, choice);
        read.program = Program::Claude;
        assert_eq!(read.model(), Some("opus"));
        read.set_model(None);
        assert_eq!(read.model(), None);
        // A damaged or hostile file falls back to the defaults.
        std::fs::write(&file, r#"{"models": {"Claude": "--dangerous"}}"#).unwrap();
        assert_eq!(Choice::load_from(&file), Choice::default());
        std::fs::remove_file(&file).unwrap();
        assert_eq!(Choice::load_from(&file), Choice::default());
    }
}
