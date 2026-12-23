//! Resumable counterpart of VisualScript::execute, using the public validator.
//! Dependencies push frames. A flow edge replaces its completed frame.

use super::{
    Debugger, Failure, Runtime, RuntimeError, Session, Site, Snapshot, Value, text_preview,
};
use crate::visual_script::{
    EntityYUpdate, ScriptNode, ScriptNodeId as Id, ScriptPort, ScriptPortType, VisualScript,
    VisualScriptDiagnostic, VisualScriptError, VisualScriptOutput,
};
use std::collections::{BTreeMap, btree_map::Entry};

// The corresponding constant in visual_script.rs is private. See the parity test.
const STEP_LIMIT: usize = 4096;

impl Debugger {
    /// Validate reachable sockets before any effects, including untaken branches.
    pub fn visual<'a>(
        &'a mut self,
        graph: &'a VisualScript,
    ) -> Result<Session<'a, VisualScriptOutput>, Failure> {
        let Some(entry) = graph.entry() else {
            return Err(Failure {
                error: RuntimeError::Visual(VisualScriptError::MissingEntry),
                snapshot: Box::new(self.snapshot([(Site::Entry, "Entry", None)].into_iter())),
            });
        };
        let report = graph.validate();
        if !report.diagnostics.is_empty()
            && let Some(failure) = self.reachable_error(graph, entry, report.diagnostics)
        {
            return Err(failure);
        }
        Ok(self.session(Graph {
            graph,
            types: report.node_types,
            stack: vec![Cursor::enter(entry)],
            values: BTreeMap::new(),
            output: VisualScriptOutput::default(),
            steps: 0,
        }))
    }

    // validate() also checks disconnected drafts. Build a parent index only on
    // its error path, to filter those drafts and retain the failing socket.
    fn reachable_error(
        &self,
        graph: &VisualScript,
        entry: Id,
        diagnostics: Vec<VisualScriptDiagnostic>,
    ) -> Option<Failure> {
        let mut parents = BTreeMap::new();
        let mut pending = vec![entry];
        while let Some(id) = pending.pop() {
            let Some(node) = graph.get_node(id) else {
                continue;
            };
            for (port, child) in node.ports() {
                if let Some(child) = child
                    && child != entry
                    && let Entry::Vacant(slot) = parents.entry(child)
                {
                    slot.insert((id, port));
                    pending.push(child);
                }
            }
        }
        let diagnostic = diagnostics.into_iter().find(|d| {
            d.socket
                .is_none_or(|(id, _)| id == entry || parents.contains_key(&id))
        })?;
        let mut path = match diagnostic.socket {
            Some((id, port)) => vec![Cursor {
                id,
                port: Some(port),
            }],
            None => vec![Cursor::enter(entry)],
        };
        while let Some(&(id, port)) = parents.get(&path.last()?.id) {
            path.push(Cursor {
                id,
                port: Some(port),
            });
        }
        Some(Failure {
            error: RuntimeError::Visual(diagnostic.error),
            snapshot: Box::new(self.snapshot(path.iter().map(|c| c.frame(graph)))),
        })
    }
}

#[derive(Clone, Copy)]
struct Cursor {
    id: Id,
    port: Option<ScriptPort>,
}

impl Cursor {
    fn enter(id: Id) -> Self {
        Self { id, port: None }
    }

    fn frame(&self, graph: &VisualScript) -> (Site, &'static str, Option<ScriptPort>) {
        let label = match graph.get_node(self.id) {
            Some(ScriptNode::ConstFloat { .. }) => "ConstFloat",
            Some(ScriptNode::Add { .. }) => "Add",
            Some(ScriptNode::Multiply { .. }) => "Multiply",
            Some(ScriptNode::Branch { .. }) => "Branch",
            Some(ScriptNode::Log { .. }) => "Log",
            Some(ScriptNode::SetEntityY { .. }) => "SetEntityY",
            None => "MissingNode",
        };
        (Site::Node(self.id), label, self.port)
    }
}

struct Graph<'a> {
    graph: &'a VisualScript,
    types: BTreeMap<Id, ScriptPortType>,
    stack: Vec<Cursor>,
    values: BTreeMap<Id, f32>,
    output: VisualScriptOutput,
    steps: usize,
}

impl Graph<'_> {
    fn current(&self) -> &Cursor {
        self.stack.last().expect("active visual frame")
    }

    fn descend(&mut self, port: ScriptPort, id: Id) -> bool {
        if self.values.contains_key(&id) {
            return false;
        }
        self.stack.last_mut().expect("active visual frame").port = Some(port);
        self.stack.push(Cursor::enter(id));
        true
    }

    fn read(&self, id: Id) -> Value {
        self.values
            .get(&id)
            .copied()
            .map_or(Value::Pending, Value::Float)
    }
}

impl Runtime for Graph<'_> {
    type Output = VisualScriptOutput;

    fn site(&self) -> Site {
        Site::Node(self.current().id)
    }

    fn depth(&self) -> usize {
        self.stack.len()
    }
    fn entering(&self) -> bool {
        self.current().port.is_none()
    }

    fn snapshot(&self, debugger: &Debugger) -> Snapshot {
        let mut view = debugger.snapshot(self.stack.iter().rev().map(|c| c.frame(self.graph)));
        view.local("steps", Value::Unsigned(self.steps as u64));
        match self
            .graph
            .get_node(self.current().id)
            .expect("validated graph")
        {
            ScriptNode::ConstFloat { value } => view.local("value", Value::Float(*value)),
            ScriptNode::Add { a, b } | ScriptNode::Multiply { a, b } => {
                view.local("a", self.read(*a));
                view.local("b", self.read(*b));
            }
            ScriptNode::Branch {
                condition,
                when_true,
                when_false,
            } => {
                view.local("condition", self.read(*condition));
                view.local("when_true", self.read(*when_true));
                view.local("when_false", self.read(*when_false));
            }
            ScriptNode::Log { message, value, .. } => {
                view.local(
                    "message",
                    if debugger.preview_log_text {
                        Value::Text(text_preview(message))
                    } else {
                        Value::Redacted
                    },
                );
                if let Some(id) = value {
                    view.local("value", self.read(*id));
                }
            }
            ScriptNode::SetEntityY { entity_id, y, .. } => {
                view.local("entity_id", Value::Unsigned(*entity_id));
                view.local("y", self.read(*y));
            }
        }
        view
    }

    fn advance(&mut self, _: &str) -> Result<Option<Self::Output>, RuntimeError> {
        use ScriptNode::*;
        let id = self.current().id;
        if self.entering() {
            if self.steps == STEP_LIMIT {
                return Err(RuntimeError::Visual(VisualScriptError::StepLimitExceeded(
                    STEP_LIMIT,
                )));
            }
            self.steps += 1;
        }
        // The graph is immutably borrowed for the entire run. The validator
        // checked all dependencies and their types before we entered this loop.
        let node = self.graph.get_node(id).expect("validated graph");
        let mut next = None;
        match *node {
            ConstFloat { value } => {
                self.values.insert(id, value);
            }
            Add { a, b } | Multiply { a, b } => {
                if self.descend(ScriptPort::A, a) || self.descend(ScriptPort::B, b) {
                    return Ok(None);
                }
                let (a, b) = (self.values[&a], self.values[&b]);
                self.values.insert(
                    id,
                    if matches!(node, Add { .. }) {
                        a + b
                    } else {
                        a * b
                    },
                );
            }
            Branch {
                condition,
                when_true,
                when_false,
            } => {
                if self.descend(ScriptPort::Condition, condition) {
                    return Ok(None);
                }
                let value = self.values[&condition];
                let (port, target) = if value != 0.0 && !value.is_nan() {
                    (ScriptPort::WhenTrue, when_true)
                } else {
                    (ScriptPort::WhenFalse, when_false)
                };
                if self.types[&id] == ScriptPortType::Flow {
                    next = Some(target);
                } else {
                    if self.descend(port, target) {
                        return Ok(None);
                    }
                    self.values.insert(id, self.values[&target]);
                }
            }
            Log {
                ref message,
                value,
                next: tail,
            } => {
                let line = if let Some(input) = value {
                    if self.descend(ScriptPort::Value, input) {
                        return Ok(None);
                    }
                    format!("{message}: {}", self.values[&input])
                } else {
                    message.clone()
                };
                self.output.logs.push(line);
                next = tail;
            }
            SetEntityY {
                entity_id,
                y,
                next: tail,
            } => {
                if self.descend(ScriptPort::Y, y) {
                    return Ok(None);
                }
                self.output.position_updates.push(EntityYUpdate {
                    entity_id,
                    y: self.values[&y],
                });
                next = tail;
            }
        }
        self.stack.pop();
        if let Some(tail) = next {
            self.stack.push(Cursor::enter(tail));
        }
        Ok(self
            .stack
            .is_empty()
            .then(|| std::mem::take(&mut self.output)))
    }
}
