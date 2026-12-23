//! Serializable node-based visual scripting graph with cycle-safe execution.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Unique identifier for a node inside a [`VisualScript`].
pub type ScriptNodeId = u32;

const MAX_EXECUTION_STEPS: usize = 4096;

/// A node in a [`VisualScript`] graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ScriptNode {
    /// Emits a constant floating-point value.
    ConstFloat { value: f32 },
    /// Sums the evaluated values of two input nodes.
    Add { a: ScriptNodeId, b: ScriptNodeId },
    /// Multiplies the evaluated values of two input nodes.
    Multiply { a: ScriptNodeId, b: ScriptNodeId },
    /// Evaluates `condition`; if non-zero and not NaN, follows `when_true`, else `when_false`.
    Branch {
        condition: ScriptNodeId,
        when_true: ScriptNodeId,
        when_false: ScriptNodeId,
    },
    /// Records a log message (optionally appending an evaluated value) and continues to `next`.
    Log {
        message: String,
        value: Option<ScriptNodeId>,
        next: Option<ScriptNodeId>,
    },
    /// Records a Y-position update for `entity_id` and continues to `next`.
    SetEntityY {
        entity_id: u64,
        y: ScriptNodeId,
        next: Option<ScriptNodeId>,
    },
}

/// Type of a value or control-flow connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptPortType {
    Float,
    Flow,
}

/// Socket names correspond to fields in the serialized node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptPort {
    A,
    B,
    Condition,
    WhenTrue,
    WhenFalse,
    Value,
    Next,
    Y,
}

impl ScriptPort {
    /// Branch arms take the type of their owner. It may be unresolved while editing.
    pub fn expected_type(self, owner_type: Option<ScriptPortType>) -> Option<ScriptPortType> {
        match self {
            Self::A | Self::B | Self::Condition | Self::Value | Self::Y => {
                Some(ScriptPortType::Float)
            }
            Self::Next => Some(ScriptPortType::Flow),
            Self::WhenTrue | Self::WhenFalse => owner_type,
        }
    }
}

impl ScriptNode {
    /// Lists reference sockets in field order, including disconnected optional sockets.
    /// Float sockets read the referenced node; flow sockets transfer control to it.
    pub fn ports(&self) -> Vec<(ScriptPort, Option<ScriptNodeId>)> {
        use ScriptPort::*;
        match *self {
            Self::ConstFloat { .. } => Vec::new(),
            Self::Add { a, b } | Self::Multiply { a, b } => vec![(A, Some(a)), (B, Some(b))],
            Self::Branch {
                condition,
                when_true,
                when_false,
            } => vec![
                (Condition, Some(condition)),
                (WhenTrue, Some(when_true)),
                (WhenFalse, Some(when_false)),
            ],
            Self::Log { value, next, .. } => vec![(Value, value), (Next, next)],
            Self::SetEntityY { y, next, .. } => vec![(Y, Some(y)), (Next, next)],
        }
    }
}

/// A position update emitted by a [`ScriptNode::SetEntityY`] node.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EntityYUpdate {
    pub entity_id: u64,
    pub y: f32,
}

/// Side effects collected from executing a [`VisualScript`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VisualScriptOutput {
    pub logs: Vec<String>,
    pub position_updates: Vec<EntityYUpdate>,
}

/// Errors produced when executing a [`VisualScript`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VisualScriptError {
    MissingEntry,
    MissingNode(ScriptNodeId),
    CycleDetected(ScriptNodeId),
    TypeMismatch {
        target: ScriptNodeId,
        expected: ScriptPortType,
        actual: ScriptPortType,
    },
    StepLimitExceeded(usize),
}

impl fmt::Display for VisualScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingEntry => write!(f, "visual script has no entry node"),
            Self::MissingNode(id) => write!(f, "visual script references missing node {id}"),
            Self::CycleDetected(id) => write!(f, "cycle detected at visual script node {id}"),
            Self::TypeMismatch {
                target,
                expected,
                actual,
            } => {
                write!(
                    f,
                    "expected {expected:?} connection, but node {target} is {actual:?}"
                )
            }
            Self::StepLimitExceeded(limit) => {
                write!(f, "visual script exceeded execution step limit ({limit})")
            }
        }
    }
}

impl std::error::Error for VisualScriptError {}

/// The owning socket is absent for an error on the entry itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualScriptDiagnostic {
    pub socket: Option<(ScriptNodeId, ScriptPort)>,
    pub error: VisualScriptError,
}

/// Editor snapshot. A branch uses its first resolved arm as the expected type
/// for both arms. A branch with no resolved arm has no entry in `node_types`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VisualScriptValidation {
    pub node_types: BTreeMap<ScriptNodeId, ScriptPortType>,
    pub diagnostics: Vec<VisualScriptDiagnostic>,
}

/// Directed node graph supporting deterministic, cycle-safe execution.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VisualScript {
    nodes: BTreeMap<ScriptNodeId, ScriptNode>,
    next_id: ScriptNodeId,
    entry: Option<ScriptNodeId>,
}

impl VisualScript {
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a node and returns its assigned [`ScriptNodeId`].
    pub fn add_node(&mut self, node: ScriptNode) -> ScriptNodeId {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.nodes.insert(id, node);
        id
    }

    /// Inserts or replaces a node at an explicit `id`.
    pub fn set_node(&mut self, id: ScriptNodeId, node: ScriptNode) {
        self.nodes.insert(id, node);
        if id >= self.next_id {
            self.next_id = id.saturating_add(1);
        }
    }

    /// Removes a node by id. Clears `entry` if the removed node was the entry point.
    pub fn remove_node(&mut self, id: ScriptNodeId) -> Option<ScriptNode> {
        if self.entry == Some(id) {
            self.entry = None;
        }
        self.nodes.remove(&id)
    }

    pub fn get_node(&self, id: ScriptNodeId) -> Option<&ScriptNode> {
        self.nodes.get(&id)
    }

    pub fn nodes(&self) -> &BTreeMap<ScriptNodeId, ScriptNode> {
        &self.nodes
    }

    pub fn set_entry(&mut self, id: Option<ScriptNodeId>) {
        self.entry = id;
    }

    pub fn entry(&self) -> Option<ScriptNodeId> {
        self.entry
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Checks every socket, including disconnected nodes and both branch arms.
    /// Visits the entry first, then remaining nodes by ID, and sockets in field order.
    pub fn validate(&self) -> VisualScriptValidation {
        let mut report = self.analyze(self.entry.into_iter().chain(self.nodes.keys().copied()));
        if self.entry.is_none() {
            report.diagnostics.insert(
                0,
                VisualScriptDiagnostic {
                    socket: None,
                    error: VisualScriptError::MissingEntry,
                },
            );
        }
        report
    }

    fn analyze(&self, roots: impl IntoIterator<Item = ScriptNodeId>) -> VisualScriptValidation {
        enum Visit {
            Enter(ScriptNodeId, Option<(ScriptNodeId, ScriptPort)>),
            Leave(ScriptNodeId),
        }

        let mut report = VisualScriptValidation::default();
        let mut active = BTreeSet::new();
        let mut finished = BTreeSet::new();
        let mut stack = Vec::new();
        for root in roots {
            stack.push(Visit::Enter(root, None));
            while let Some(visit) = stack.pop() {
                match visit {
                    Visit::Enter(id, socket) => {
                        if finished.contains(&id) {
                            continue;
                        }
                        let Some(node) = self.nodes.get(&id) else {
                            report.diagnostics.push(VisualScriptDiagnostic {
                                socket,
                                error: VisualScriptError::MissingNode(id),
                            });
                            continue;
                        };
                        if !active.insert(id) {
                            report.diagnostics.push(VisualScriptDiagnostic {
                                socket,
                                error: VisualScriptError::CycleDetected(id),
                            });
                            continue;
                        }
                        stack.push(Visit::Leave(id));
                        for (port, target) in node.ports().into_iter().rev() {
                            if let Some(target) = target {
                                stack.push(Visit::Enter(target, Some((id, port))));
                            }
                        }
                    }
                    Visit::Leave(id) => {
                        active.remove(&id);
                        finished.insert(id);
                        let node = &self.nodes[&id];
                        let node_type = match node {
                            ScriptNode::ConstFloat { .. }
                            | ScriptNode::Add { .. }
                            | ScriptNode::Multiply { .. } => Some(ScriptPortType::Float),
                            ScriptNode::Log { .. } | ScriptNode::SetEntityY { .. } => {
                                Some(ScriptPortType::Flow)
                            }
                            ScriptNode::Branch {
                                when_true,
                                when_false,
                                ..
                            } => report
                                .node_types
                                .get(when_true)
                                .or_else(|| report.node_types.get(when_false))
                                .copied(),
                        };
                        if let Some(ty) = node_type {
                            report.node_types.insert(id, ty);
                        }
                    }
                }
            }
        }
        // Resolve types before checking sockets so a cycle-closing edge can report both errors.
        for id in finished {
            let node = &self.nodes[&id];
            let node_type = report.node_types.get(&id).copied();
            for (port, target) in node.ports() {
                let Some(target) = target else { continue };
                if let Some(expected) = port.expected_type(node_type)
                    && let Some(&actual) = report.node_types.get(&target)
                    && actual != expected
                {
                    report.diagnostics.push(VisualScriptDiagnostic {
                        socket: Some((id, port)),
                        error: VisualScriptError::TypeMismatch {
                            target,
                            expected,
                            actual,
                        },
                    });
                }
            }
        }
        report
    }

    /// Executes the graph starting from [`Self::entry`].
    pub fn execute(&self) -> Result<VisualScriptOutput, VisualScriptError> {
        let entry = self.entry.ok_or(VisualScriptError::MissingEntry)?;
        self.execute_from(entry)
    }

    /// Checks all connections reachable from `entry`, then executes the selected path.
    /// Disconnected drafts are ignored. Pure results are evaluated once per run,
    /// and the step limit counts executed actions and newly evaluated values.
    pub fn execute_from(
        &self,
        entry: ScriptNodeId,
    ) -> Result<VisualScriptOutput, VisualScriptError> {
        let report = self.analyze([entry]);
        if let Some(diagnostic) = report.diagnostics.into_iter().next() {
            return Err(diagnostic.error);
        }

        // Use heap-backed frames for data dependencies as well as control flow.
        // Validation guarantees every scheduled reference exists and has the required type.
        enum Frame {
            Run(ScriptNodeId),
            Apply(ScriptNodeId),
            StoreBranch(ScriptNodeId, ScriptNodeId),
        }

        let mut output = VisualScriptOutput::default();
        let mut values = BTreeMap::new();
        let mut stack = vec![Frame::Run(entry)];
        let mut steps = 0;
        while let Some(frame) = stack.pop() {
            match frame {
                Frame::Run(id) => {
                    if values.contains_key(&id) {
                        continue;
                    }
                    if steps == MAX_EXECUTION_STEPS {
                        return Err(VisualScriptError::StepLimitExceeded(MAX_EXECUTION_STEPS));
                    }
                    steps += 1;
                    stack.push(Frame::Apply(id));
                    match self.nodes[&id] {
                        ScriptNode::ConstFloat { .. } => {}
                        ScriptNode::Add { a, b } | ScriptNode::Multiply { a, b } => {
                            stack.push(Frame::Run(b));
                            stack.push(Frame::Run(a));
                        }
                        ScriptNode::Branch { condition, .. } => stack.push(Frame::Run(condition)),
                        ScriptNode::Log { value, .. } => stack.extend(value.map(Frame::Run)),
                        ScriptNode::SetEntityY { y, .. } => stack.push(Frame::Run(y)),
                    }
                }
                Frame::Apply(id) => match &self.nodes[&id] {
                    ScriptNode::ConstFloat { value } => {
                        values.insert(id, *value);
                    }
                    ScriptNode::Add { a, b } => {
                        values.insert(id, values[a] + values[b]);
                    }
                    ScriptNode::Multiply { a, b } => {
                        values.insert(id, values[a] * values[b]);
                    }
                    ScriptNode::Branch {
                        condition,
                        when_true,
                        when_false,
                    } => {
                        let target = if is_truthy(values[condition]) {
                            *when_true
                        } else {
                            *when_false
                        };
                        if report.node_types[&id] == ScriptPortType::Float {
                            stack.push(Frame::StoreBranch(id, target));
                        }
                        stack.push(Frame::Run(target));
                    }
                    ScriptNode::Log {
                        message,
                        value,
                        next,
                    } => {
                        output.logs.push(match value {
                            Some(value) => format!("{message}: {}", values[value]),
                            None => message.clone(),
                        });
                        stack.extend(next.map(Frame::Run));
                    }
                    ScriptNode::SetEntityY { entity_id, y, next } => {
                        output.position_updates.push(EntityYUpdate {
                            entity_id: *entity_id,
                            y: values[y],
                        });
                        stack.extend(next.map(Frame::Run));
                    }
                },
                Frame::StoreBranch(id, target) => {
                    values.insert(id, values[&target]);
                }
            }
        }
        Ok(output)
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }
}

fn is_truthy(v: f32) -> bool {
    !v.is_nan() && v != 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_and_set_entity_y_and_log() {
        let mut script = VisualScript::new();
        let a = script.add_node(ScriptNode::ConstFloat { value: 2.5 });
        let b = script.add_node(ScriptNode::ConstFloat { value: 1.5 });
        let sum = script.add_node(ScriptNode::Add { a, b });
        let factor = script.add_node(ScriptNode::ConstFloat { value: 3.0 });
        let height = script.add_node(ScriptNode::Multiply { a: sum, b: factor });

        let log_done = script.add_node(ScriptNode::Log {
            message: "height".to_string(),
            value: Some(height),
            next: None,
        });
        let set_y = script.add_node(ScriptNode::SetEntityY {
            entity_id: 42,
            y: height,
            next: Some(log_done),
        });
        script.set_entry(Some(set_y));

        let output = script.execute().unwrap();
        assert_eq!(
            output.position_updates,
            vec![EntityYUpdate {
                entity_id: 42,
                y: 12.0,
            }]
        );
        assert_eq!(output.logs, vec!["height: 12".to_string()]);
    }

    #[test]
    fn branch_executes_only_selected_path() {
        let mut script = VisualScript::new();
        let cond_true = script.add_node(ScriptNode::ConstFloat { value: 1.0 });
        let cond_false = script.add_node(ScriptNode::ConstFloat { value: 0.0 });
        let t_log = script.add_node(ScriptNode::Log {
            message: "true".to_string(),
            value: None,
            next: None,
        });
        let f_log = script.add_node(ScriptNode::Log {
            message: "false".to_string(),
            value: None,
            next: None,
        });

        let branch_true = script.add_node(ScriptNode::Branch {
            condition: cond_true,
            when_true: t_log,
            when_false: f_log,
        });
        let branch_false = script.add_node(ScriptNode::Branch {
            condition: cond_false,
            when_true: t_log,
            when_false: f_log,
        });

        assert_eq!(script.execute_from(branch_true).unwrap().logs, vec!["true"]);
        assert_eq!(
            script.execute_from(branch_false).unwrap().logs,
            vec!["false"]
        );
    }

    #[test]
    fn branch_as_value_expression() {
        let mut script = VisualScript::new();
        let cond = script.add_node(ScriptNode::ConstFloat { value: 0.0 });
        let hi = script.add_node(ScriptNode::ConstFloat { value: 10.0 });
        let lo = script.add_node(ScriptNode::ConstFloat { value: -2.0 });
        let pick = script.add_node(ScriptNode::Branch {
            condition: cond,
            when_true: hi,
            when_false: lo,
        });
        let set_y = script.add_node(ScriptNode::SetEntityY {
            entity_id: 7,
            y: pick,
            next: None,
        });
        script.set_entry(Some(set_y));

        let output = script.execute().unwrap();
        assert_eq!(
            output.position_updates,
            vec![EntityYUpdate {
                entity_id: 7,
                y: -2.0,
            }]
        );
    }

    #[test]
    fn nan_condition_is_false() {
        let mut script = VisualScript::new();
        let cond = script.add_node(ScriptNode::ConstFloat { value: f32::NAN });
        let t_log = script.add_node(ScriptNode::Log {
            message: "true".to_string(),
            value: None,
            next: None,
        });
        let f_log = script.add_node(ScriptNode::Log {
            message: "false".to_string(),
            value: None,
            next: None,
        });
        let branch = script.add_node(ScriptNode::Branch {
            condition: cond,
            when_true: t_log,
            when_false: f_log,
        });

        assert_eq!(script.execute_from(branch).unwrap().logs, vec!["false"]);
    }

    #[test]
    fn detects_exec_cycle() {
        let mut script = VisualScript::new();
        let a = script.add_node(ScriptNode::Log {
            message: "a".to_string(),
            value: None,
            next: None,
        });
        let b = script.add_node(ScriptNode::Log {
            message: "b".to_string(),
            value: None,
            next: Some(a),
        });
        script.set_node(
            a,
            ScriptNode::Log {
                message: "a".to_string(),
                value: None,
                next: Some(b),
            },
        );
        script.set_entry(Some(a));

        assert_eq!(script.execute(), Err(VisualScriptError::CycleDetected(a)));
    }

    #[test]
    fn detects_value_cycle() {
        let mut script = VisualScript::new();
        let one = script.add_node(ScriptNode::ConstFloat { value: 1.0 });
        let a = script.add_node(ScriptNode::Add { a: one, b: one });
        let b = script.add_node(ScriptNode::Add { a, b: one });
        script.set_node(a, ScriptNode::Add { a: b, b: one });
        let set_y = script.add_node(ScriptNode::SetEntityY {
            entity_id: 1,
            y: a,
            next: None,
        });
        script.set_entry(Some(set_y));

        assert_eq!(script.execute(), Err(VisualScriptError::CycleDetected(a)));
    }

    #[test]
    fn missing_entry_and_missing_node_errors() {
        let mut script = VisualScript::new();
        assert_eq!(script.execute(), Err(VisualScriptError::MissingEntry));

        let set_y = script.add_node(ScriptNode::SetEntityY {
            entity_id: 1,
            y: 999,
            next: None,
        });
        script.set_entry(Some(set_y));
        assert_eq!(script.execute(), Err(VisualScriptError::MissingNode(999)));
    }

    #[test]
    fn editor_reports_dangling_and_incompatible_sockets_in_disconnected_drafts() {
        let mut script = VisualScript::new();
        let value = script.add_node(ScriptNode::ConstFloat { value: 3.0 });
        let log = script.add_node(ScriptNode::Log {
            message: "done".into(),
            value: Some(value),
            next: None,
        });
        let draft = script.add_node(ScriptNode::SetEntityY {
            entity_id: 1,
            y: log,
            next: Some(value),
        });
        let sum = script.add_node(ScriptNode::Add { a: 99, b: 99 });
        script.set_entry(Some(log));

        let report = script.validate();
        assert_eq!(report.node_types[&value], ScriptPortType::Float);
        assert_eq!(report.node_types[&draft], ScriptPortType::Flow);
        assert_eq!(
            script.get_node(log).unwrap().ports(),
            vec![(ScriptPort::Value, Some(value)), (ScriptPort::Next, None),]
        );
        let bad_value = VisualScriptError::TypeMismatch {
            target: log,
            expected: ScriptPortType::Float,
            actual: ScriptPortType::Flow,
        };
        assert_eq!(
            report.diagnostics,
            vec![
                VisualScriptDiagnostic {
                    socket: Some((sum, ScriptPort::A)),
                    error: VisualScriptError::MissingNode(99)
                },
                VisualScriptDiagnostic {
                    socket: Some((sum, ScriptPort::B)),
                    error: VisualScriptError::MissingNode(99)
                },
                VisualScriptDiagnostic {
                    socket: Some((draft, ScriptPort::Y)),
                    error: bad_value.clone()
                },
                VisualScriptDiagnostic {
                    socket: Some((draft, ScriptPort::Next)),
                    error: VisualScriptError::TypeMismatch {
                        target: value,
                        expected: ScriptPortType::Flow,
                        actual: ScriptPortType::Float,
                    },
                },
            ]
        );
        assert_eq!(script.execute_from(draft), Err(bad_value));
        assert_eq!(script.execute().unwrap().logs, ["done: 3"]);
    }

    #[test]
    fn nested_branch_infers_float_and_rejects_an_untaken_flow_arm() {
        let mut script = VisualScript::new();
        let number = script.add_node(ScriptNode::ConstFloat { value: 1.0 });
        let select = script.add_node(ScriptNode::Branch {
            condition: number,
            when_true: number,
            when_false: number,
        });
        let action = script.add_node(ScriptNode::Log {
            message: "unselected".into(),
            value: None,
            next: None,
        });
        let outer = script.add_node(ScriptNode::Branch {
            condition: number,
            when_true: select,
            when_false: action,
        });
        script.set_entry(Some(outer));
        let report = script.validate();
        assert_eq!(report.node_types[&select], ScriptPortType::Float);
        assert_eq!(
            report.diagnostics,
            vec![VisualScriptDiagnostic {
                socket: Some((outer, ScriptPort::WhenFalse)),
                error: VisualScriptError::TypeMismatch {
                    target: action,
                    expected: ScriptPortType::Float,
                    actual: ScriptPortType::Flow,
                },
            }]
        );
        assert_eq!(script.execute(), Err(report.diagnostics[0].error.clone()));
    }

    #[test]
    fn diagnostics_locate_a_cycle_and_a_missing_entry() {
        let mut script = VisualScript::new();
        script.set_node(
            8,
            ScriptNode::Log {
                message: String::new(),
                value: None,
                next: Some(9),
            },
        );
        script.set_node(9, ScriptNode::Add { a: 8, b: 10 });
        script.set_node(10, ScriptNode::ConstFloat { value: 0.0 });
        script.set_entry(Some(50));
        assert_eq!(
            script.validate().diagnostics,
            vec![
                VisualScriptDiagnostic {
                    socket: None,
                    error: VisualScriptError::MissingNode(50)
                },
                VisualScriptDiagnostic {
                    socket: Some((9, ScriptPort::A)),
                    error: VisualScriptError::CycleDetected(8)
                },
                VisualScriptDiagnostic {
                    socket: Some((8, ScriptPort::Next)),
                    error: VisualScriptError::TypeMismatch {
                        target: 9,
                        expected: ScriptPortType::Flow,
                        actual: ScriptPortType::Float,
                    },
                },
                VisualScriptDiagnostic {
                    socket: Some((9, ScriptPort::A)),
                    error: VisualScriptError::TypeMismatch {
                        target: 8,
                        expected: ScriptPortType::Float,
                        actual: ScriptPortType::Flow,
                    },
                },
            ]
        );
        script.set_entry(None);
        assert_eq!(
            script.validate().diagnostics[0].error,
            VisualScriptError::MissingEntry
        );
    }

    #[test]
    fn deep_shared_values_obey_the_exact_budget_and_branch_laziness() {
        let mut script = VisualScript::new();
        let zero = script.add_node(ScriptNode::ConstFloat { value: 0.0 });
        let mut value = zero;
        for _ in 1..MAX_EXECUTION_STEPS {
            value = script.add_node(ScriptNode::Add { a: value, b: value });
        }
        assert!(script.execute_from(value).is_ok());

        let pick = script.add_node(ScriptNode::Branch {
            condition: zero,
            when_true: value,
            when_false: zero,
        });
        let log = script.add_node(ScriptNode::Log {
            message: "value".into(),
            value: Some(pick),
            next: None,
        });
        assert_eq!(script.execute_from(log).unwrap().logs, ["value: 0"]);
        script.set_node(
            pick,
            ScriptNode::Branch {
                condition: zero,
                when_true: zero,
                when_false: value,
            },
        );
        assert_eq!(
            script.execute_from(pick),
            Err(VisualScriptError::StepLimitExceeded(MAX_EXECUTION_STEPS))
        );
    }

    #[test]
    fn serde_json_round_trip() {
        let mut script = VisualScript::new();
        let c = script.add_node(ScriptNode::ConstFloat { value: 3.25 });
        let log = script.add_node(ScriptNode::Log {
            message: "val".to_string(),
            value: Some(c),
            next: None,
        });
        let set_y = script.add_node(ScriptNode::SetEntityY {
            entity_id: 9,
            y: c,
            next: Some(log),
        });
        script.set_entry(Some(set_y));

        let json = script.to_json().unwrap();
        let restored = VisualScript::from_json(&json).unwrap();
        assert_eq!(restored, script);
        assert_eq!(restored.execute().unwrap(), script.execute().unwrap());
    }

    #[test]
    fn remove_node_clears_entry() {
        let mut script = VisualScript::new();
        let n = script.add_node(ScriptNode::Log {
            message: "hi".to_string(),
            value: None,
            next: None,
        });
        script.set_entry(Some(n));
        assert_eq!(script.len(), 1);
        assert!(!script.is_empty());

        script.remove_node(n);
        assert!(script.is_empty());
        assert_eq!(script.entry(), None);
    }
}
