//! Cooperative debugging at visual node and native callback boundaries.
//! One debugger belongs to one script. A session owns one suspended invocation.
#![forbid(unsafe_code)]

mod native;
mod visual;

use crate::script_host::ScriptHostError;
use crate::visual_script::{ScriptNodeId, ScriptPort, VisualScriptError};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

/// Locations are scoped to the script, never global node numbers.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Site {
    /// Break on the first boundary of each invocation.
    Entry,
    Node(ScriptNodeId),
    OnStart,
    OnUpdate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Continue,
    StepInto,
    StepOver,
    StepOut,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    Breakpoint,
    Step,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Source {
    pub file: String,
    pub line: NonZeroU32,
    pub column: NonZeroU32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Frame {
    pub site: Site,
    pub operation: &'static str,
    /// Input being evaluated, just returned, or at fault.
    pub port: Option<ScriptPort>,
    /// Only present when supplied by the host.
    pub source: Option<Source>,
}

pub const MAX_FRAMES: usize = 32;
pub const MAX_LOCALS: usize = 12;
pub const MAX_TEXT_BYTES: usize = 96;

/// A closed set of passive copies. No getters, opaque objects or user formatters.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Float(f32),
    Unsigned(u64),
    Vector([f32; 3]),
    Text(String),
    Redacted,
    Pending,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub script: String,
    /// Innermost frame first. A failed validation includes the path to its socket.
    pub stack: Vec<Frame>,
    pub omitted_frames: usize,
    pub locals: Vec<(&'static str, Value)>,
}

impl Snapshot {
    fn local(&mut self, name: &'static str, value: Value) {
        if self.locals.len() < MAX_LOCALS {
            self.locals.push((name, value));
        }
    }
}

// Bound both inspection work and output. Keep escape sequences and UTF-8 intact.
fn text_preview(input: &str) -> String {
    let mut text = String::new();
    for ch in input.chars() {
        let escaped = ch.escape_debug();
        let bytes: usize = escaped.clone().map(char::len_utf8).sum();
        if text.len() + bytes > MAX_TEXT_BYTES - '…'.len_utf8() {
            text.push('…');
            break;
        }
        text.extend(escaped);
    }
    text
}

#[derive(Debug, PartialEq, Eq)]
pub enum RuntimeError {
    Visual(VisualScriptError),
    Host(ScriptHostError),
    TickAbi {
        expected: u32,
        actual: u32,
    },
    NonFiniteDelta {
        field: &'static str,
        component: usize,
    },
}

#[derive(Debug, PartialEq)]
pub struct Failure {
    pub error: RuntimeError,
    pub snapshot: Box<Snapshot>,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.snapshot.script)?;
        if let Some(frame) = self.snapshot.stack.first() {
            write!(f, "::{:?}", frame.site)?;
            if let Some(port) = frame.port {
                write!(f, ".{port:?}")?;
            }
            if let Some(src) = &frame.source {
                write!(f, " ({}:{}:{})", src.file, src.line, src.column)?;
            }
        }
        write!(f, " - ")?;
        match &self.error {
            RuntimeError::Visual(error) => write!(f, "{error}"),
            RuntimeError::Host(ScriptHostError::CallbackFailed { status, .. }) => {
                write!(f, "callback failed with {status:?}")
            }
            RuntimeError::Host(ScriptHostError::ModuleNotFound { .. }) => {
                write!(f, "script module not found")
            }
            RuntimeError::Host(error) => write!(f, "{error}"),
            RuntimeError::TickAbi { expected, actual } => {
                write!(f, "expected script ABI {expected}, got {actual}")
            }
            RuntimeError::NonFiniteDelta { field, component } => {
                write!(f, "non-finite {field}[{component}]")
            }
        }
    }
}

impl std::error::Error for Failure {}

#[derive(Debug, PartialEq)]
#[must_use]
pub enum Progress<T> {
    Paused(Reason, Snapshot),
    /// The only event that delivers effects to the caller.
    Complete(T),
    /// A previous resume already delivered the result or failure.
    Ended,
}

pub struct Debugger {
    script: String,
    breakpoints: BTreeSet<Site>,
    sources: BTreeMap<Site, Source>,
    /// Log contents are hidden by default, even at a breakpoint on Log.
    pub preview_log_text: bool,
}

impl Debugger {
    pub fn new(script: impl Into<String>) -> Self {
        Self {
            script: script.into(),
            breakpoints: BTreeSet::new(),
            sources: BTreeMap::new(),
            preview_log_text: false,
        }
    }

    /// Returns whether the set changed. Can also be used during a pause.
    pub fn set_breakpoint(&mut self, site: Site, enabled: bool) -> bool {
        if enabled {
            self.breakpoints.insert(site)
        } else {
            self.breakpoints.remove(&site)
        }
    }

    pub fn breakpoints(&self) -> impl Iterator<Item = Site> + '_ {
        self.breakpoints.iter().copied()
    }

    pub fn map_source(&mut self, site: Site, file: &str, line: NonZeroU32, column: NonZeroU32) {
        self.sources.insert(
            site,
            Source {
                file: file.to_owned(),
                line,
                column,
            },
        );
    }

    /// Resolve a source line to current sites. Compare the complete file name,
    /// even when a pair of names has the same truncated display prefix.
    /// Returns the number of mapped sites. An unmapped line never stops execution.
    pub fn set_line_breakpoint(&mut self, file: &str, line: NonZeroU32, enabled: bool) -> usize {
        let mut matched = 0;
        for (&site, source) in &self.sources {
            if source.file == file && source.line == line {
                matched += 1;
                if enabled {
                    self.breakpoints.insert(site);
                } else {
                    self.breakpoints.remove(&site);
                }
            }
        }
        matched
    }

    fn snapshot(
        &self,
        frames: impl ExactSizeIterator<Item = (Site, &'static str, Option<ScriptPort>)>,
    ) -> Snapshot {
        Snapshot {
            script: text_preview(&self.script),
            omitted_frames: frames.len().saturating_sub(MAX_FRAMES),
            stack: frames
                .take(MAX_FRAMES)
                .map(|(site, operation, port)| Frame {
                    site,
                    operation,
                    port,
                    source: self.sources.get(&site).map(|source| Source {
                        file: text_preview(&source.file),
                        line: source.line,
                        column: source.column,
                    }),
                })
                .collect(),
            locals: Vec::new(),
        }
    }

    fn session<'a, T>(&'a mut self, runtime: impl Runtime<Output = T> + 'a) -> Session<'a, T> {
        Session {
            debugger: self,
            runtime: Box::new(runtime),
            state: State::Ready,
        }
    }
}

trait Runtime {
    type Output;
    fn site(&self) -> Site;
    fn depth(&self) -> usize {
        1
    }
    fn entering(&self) -> bool {
        true
    }
    fn snapshot(&self, debugger: &Debugger) -> Snapshot;
    fn advance(&mut self, script: &str) -> Result<Option<Self::Output>, RuntimeError>;
}

#[derive(PartialEq)]
enum State {
    Ready,
    Paused,
    Ended,
}

pub struct Session<'a, T> {
    debugger: &'a mut Debugger,
    runtime: Box<dyn Runtime<Output = T> + 'a>,
    state: State,
}

impl<T> Session<'_, T> {
    pub fn set_breakpoint(&mut self, site: Site, enabled: bool) -> bool {
        self.debugger.set_breakpoint(site, enabled)
    }

    /// From Ready a step stops at the first boundary. From Paused consume the
    /// current boundary once. A nested breakpoint always beats the step filter.
    pub fn resume(&mut self, command: Command) -> Result<Progress<T>, Failure> {
        if self.state == State::Ended {
            return Ok(Progress::Ended);
        }
        let origin = self.runtime.depth();
        let mut initial = self.state == State::Ready;
        loop {
            if self.state != State::Paused {
                let depth = self.runtime.depth();
                let entering = self.runtime.entering();
                let step = match command {
                    Command::Continue => false,
                    Command::StepInto => true,
                    Command::StepOver => initial || depth < origin || (depth == origin && entering),
                    Command::StepOut => initial || depth < origin,
                };
                let hit = (initial && self.debugger.breakpoints.contains(&Site::Entry))
                    || (entering && self.debugger.breakpoints.contains(&self.runtime.site()));
                let reason = if hit {
                    Some(Reason::Breakpoint)
                } else {
                    step.then_some(Reason::Step)
                };
                if let Some(reason) = reason {
                    self.state = State::Paused;
                    return Ok(Progress::Paused(
                        reason,
                        self.runtime.snapshot(self.debugger),
                    ));
                }
            }
            initial = false;
            self.state = State::Ready;
            match self.runtime.advance(&self.debugger.script) {
                Ok(None) => continue,
                Ok(Some(output)) => {
                    self.state = State::Ended;
                    return Ok(Progress::Complete(output));
                }
                Err(error) => {
                    self.state = State::Ended;
                    return Err(Failure {
                        error,
                        snapshot: Box::new(self.runtime.snapshot(self.debugger)),
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
