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
    /// Evaluates `condition`; if non-zero (and finite/not NaN), follows `when_true`, else `when_false`.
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
    StepLimitExceeded(usize),
}

impl fmt::Display for VisualScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingEntry => write!(f, "visual script has no entry node"),
            Self::MissingNode(id) => write!(f, "visual script references missing node {id}"),
            Self::CycleDetected(id) => write!(f, "cycle detected at visual script node {id}"),
            Self::StepLimitExceeded(limit) => {
                write!(f, "visual script exceeded execution step limit ({limit})")
            }
        }
    }
}

impl std::error::Error for VisualScriptError {}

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

    /// Executes the graph starting from [`Self::entry`].
    pub fn execute(&self) -> Result<VisualScriptOutput, VisualScriptError> {
        let entry = self.entry.ok_or(VisualScriptError::MissingEntry)?;
        self.execute_from(entry)
    }

    /// Executes the graph starting from the specified `entry` node.
    pub fn execute_from(
        &self,
        entry: ScriptNodeId,
    ) -> Result<VisualScriptOutput, VisualScriptError> {
        let mut ctx = ExecContext {
            script: self,
            output: VisualScriptOutput::default(),
            visiting: BTreeSet::new(),
            value_cache: BTreeMap::new(),
            steps: 0,
        };
        ctx.exec_node(entry)?;
        Ok(ctx.output)
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }
}

struct ExecContext<'a> {
    script: &'a VisualScript,
    output: VisualScriptOutput,
    visiting: BTreeSet<ScriptNodeId>,
    value_cache: BTreeMap<ScriptNodeId, f32>,
    steps: usize,
}

impl<'a> ExecContext<'a> {
    fn tick(&mut self) -> Result<(), VisualScriptError> {
        self.steps += 1;
        if self.steps > MAX_EXECUTION_STEPS {
            return Err(VisualScriptError::StepLimitExceeded(MAX_EXECUTION_STEPS));
        }
        Ok(())
    }

    fn exec_node(&mut self, id: ScriptNodeId) -> Result<(), VisualScriptError> {
        self.tick()?;
        if !self.visiting.insert(id) {
            return Err(VisualScriptError::CycleDetected(id));
        }

        let node = self
            .script
            .nodes
            .get(&id)
            .ok_or(VisualScriptError::MissingNode(id))?;

        let result = match node {
            ScriptNode::ConstFloat { value } => {
                self.value_cache.insert(id, *value);
                Ok(())
            }
            ScriptNode::Add { a, b } => {
                let sum = self.eval_value(*a)? + self.eval_value(*b)?;
                self.value_cache.insert(id, sum);
                Ok(())
            }
            ScriptNode::Multiply { a, b } => {
                let prod = self.eval_value(*a)? * self.eval_value(*b)?;
                self.value_cache.insert(id, prod);
                Ok(())
            }
            ScriptNode::Branch {
                condition,
                when_true,
                when_false,
            } => {
                let cond = self.eval_value(*condition)?;
                let target = if is_truthy(cond) {
                    *when_true
                } else {
                    *when_false
                };
                self.exec_node(target)
            }
            ScriptNode::Log {
                message,
                value,
                next,
            } => {
                let line = match value {
                    Some(v_id) => {
                        let val = self.eval_value(*v_id)?;
                        format!("{message}: {val}")
                    }
                    None => message.clone(),
                };
                self.output.logs.push(line);
                if let Some(next_id) = next {
                    self.exec_node(*next_id)?;
                }
                Ok(())
            }
            ScriptNode::SetEntityY { entity_id, y, next } => {
                let y_val = self.eval_value(*y)?;
                self.output.position_updates.push(EntityYUpdate {
                    entity_id: *entity_id,
                    y: y_val,
                });
                if let Some(next_id) = next {
                    self.exec_node(*next_id)?;
                }
                Ok(())
            }
        };

        self.visiting.remove(&id);
        result
    }

    fn eval_value(&mut self, id: ScriptNodeId) -> Result<f32, VisualScriptError> {
        if let Some(&cached) = self.value_cache.get(&id) {
            return Ok(cached);
        }

        self.tick()?;
        if !self.visiting.insert(id) {
            return Err(VisualScriptError::CycleDetected(id));
        }

        let node = self
            .script
            .nodes
            .get(&id)
            .ok_or(VisualScriptError::MissingNode(id))?;

        let result = match node {
            ScriptNode::ConstFloat { value } => Ok(*value),
            ScriptNode::Add { a, b } => Ok(self.eval_value(*a)? + self.eval_value(*b)?),
            ScriptNode::Multiply { a, b } => Ok(self.eval_value(*a)? * self.eval_value(*b)?),
            ScriptNode::Branch {
                condition,
                when_true,
                when_false,
            } => {
                let cond = self.eval_value(*condition)?;
                if is_truthy(cond) {
                    self.eval_value(*when_true)
                } else {
                    self.eval_value(*when_false)
                }
            }
            ScriptNode::Log {
                message,
                value,
                next: _,
            } => {
                let val = match value {
                    Some(v_id) => {
                        let v = self.eval_value(*v_id)?;
                        self.output.logs.push(format!("{message}: {v}"));
                        v
                    }
                    None => {
                        self.output.logs.push(message.clone());
                        0.0
                    }
                };
                Ok(val)
            }
            ScriptNode::SetEntityY {
                entity_id,
                y,
                next: _,
            } => {
                let y_val = self.eval_value(*y)?;
                self.output.position_updates.push(EntityYUpdate {
                    entity_id: *entity_id,
                    y: y_val,
                });
                Ok(y_val)
            }
        };

        self.visiting.remove(&id);
        if let Ok(val) = result
            && matches!(
                node,
                ScriptNode::ConstFloat { .. }
                    | ScriptNode::Add { .. }
                    | ScriptNode::Multiply { .. }
            )
        {
            self.value_cache.insert(id, val);
        }
        result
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
