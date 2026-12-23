//! Branching dialogue graph with nodes, choices, variable conditions,
//! mutations, localization keys, validation, and a stateful runner.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Identifier for a node inside a [`DialogueGraph`].
pub type DialogueNodeId = String;

/// Default maximum consecutive silent [`DialogueNodeKind::Branch`] hops
/// before [`DialogueRunner`] aborts with [`DialogueError::BranchLimitExceeded`].
pub const DEFAULT_MAX_BRANCH_HOPS: usize = 64;

/// A typed value stored in [`DialogueVariables`] or node metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum DialogueValue {
    /// Boolean flag.
    Bool(bool),
    /// Signed 64-bit integer.
    Int(i64),
    /// 64-bit floating-point number.
    Float(f64),
    /// UTF-8 text value.
    String(String),
}

impl DialogueValue {
    /// Returns the human-readable variant name for diagnostics.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::Float(_) => "float",
            Self::String(_) => "string",
        }
    }

    /// Returns the contained boolean, if this is [`DialogueValue::Bool`].
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the contained integer, if this is [`DialogueValue::Int`].
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the contained number as `f64`, widening [`DialogueValue::Int`] if needed.
    pub fn as_float(&self) -> Option<f64> {
        match self {
            Self::Int(v) => Some(*v as f64),
            Self::Float(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the contained string slice, if this is [`DialogueValue::String`].
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(v) => Some(v.as_str()),
            _ => None,
        }
    }
}

impl From<bool> for DialogueValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for DialogueValue {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<f64> for DialogueValue {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl From<String> for DialogueValue {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<&str> for DialogueValue {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

/// Comparison operator used by [`DialogueCondition::Compare`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompareOp {
    /// Equal (`==`).
    Eq,
    /// Not equal (`!=`).
    Ne,
    /// Less than (`<`).
    Lt,
    /// Less than or equal (`<=`).
    Le,
    /// Greater than (`>`).
    Gt,
    /// Greater than or equal (`>=`).
    Ge,
}

impl CompareOp {
    fn eval_ord(self, lhs: &str, rhs: &str) -> bool {
        match self {
            Self::Eq => lhs == rhs,
            Self::Ne => lhs != rhs,
            Self::Lt => lhs < rhs,
            Self::Le => lhs <= rhs,
            Self::Gt => lhs > rhs,
            Self::Ge => lhs >= rhs,
        }
    }

    fn eval_f64(self, lhs: f64, rhs: f64) -> bool {
        match self {
            Self::Eq => lhs == rhs,
            Self::Ne => lhs != rhs,
            Self::Lt => lhs < rhs,
            Self::Le => lhs <= rhs,
            Self::Gt => lhs > rhs,
            Self::Ge => lhs >= rhs,
        }
    }

    fn eval_i64(self, lhs: i64, rhs: i64) -> bool {
        match self {
            Self::Eq => lhs == rhs,
            Self::Ne => lhs != rhs,
            Self::Lt => lhs < rhs,
            Self::Le => lhs <= rhs,
            Self::Gt => lhs > rhs,
            Self::Ge => lhs >= rhs,
        }
    }
}

/// Boolean predicate over dialogue variables and the runner's visit history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum DialogueCondition {
    /// True if the variable exists.
    IsSet { key: String },
    /// True if the variable does not exist.
    IsUnset { key: String },
    /// True if the variable exists and compares successfully against `value`.
    Compare {
        key: String,
        cmp: CompareOp,
        value: DialogueValue,
    },
    /// True if this runner has entered the node, including the current visit.
    Visited { node_id: DialogueNodeId },
    /// True if every nested condition evaluates to true (empty is true).
    And { conditions: Vec<DialogueCondition> },
    /// True if at least one nested condition evaluates to true (empty is false).
    Or { conditions: Vec<DialogueCondition> },
    /// Negates a nested condition.
    Not { condition: Box<DialogueCondition> },
}

impl DialogueCondition {
    /// Variable must exist.
    pub fn is_set(key: impl Into<String>) -> Self {
        Self::IsSet { key: key.into() }
    }

    /// Variable must not exist.
    pub fn is_unset(key: impl Into<String>) -> Self {
        Self::IsUnset { key: key.into() }
    }

    /// Variable must equal `value`.
    pub fn eq(key: impl Into<String>, value: impl Into<DialogueValue>) -> Self {
        Self::Compare {
            key: key.into(),
            cmp: CompareOp::Eq,
            value: value.into(),
        }
    }

    /// Variable must exist and not equal `value`.
    pub fn ne(key: impl Into<String>, value: impl Into<DialogueValue>) -> Self {
        Self::Compare {
            key: key.into(),
            cmp: CompareOp::Ne,
            value: value.into(),
        }
    }

    /// Variable must be strictly less than `value`.
    pub fn lt(key: impl Into<String>, value: impl Into<DialogueValue>) -> Self {
        Self::Compare {
            key: key.into(),
            cmp: CompareOp::Lt,
            value: value.into(),
        }
    }

    /// Variable must be less than or equal to `value`.
    pub fn le(key: impl Into<String>, value: impl Into<DialogueValue>) -> Self {
        Self::Compare {
            key: key.into(),
            cmp: CompareOp::Le,
            value: value.into(),
        }
    }

    /// Variable must be strictly greater than `value`.
    pub fn gt(key: impl Into<String>, value: impl Into<DialogueValue>) -> Self {
        Self::Compare {
            key: key.into(),
            cmp: CompareOp::Gt,
            value: value.into(),
        }
    }

    /// Variable must be greater than or equal to `value`.
    pub fn ge(key: impl Into<String>, value: impl Into<DialogueValue>) -> Self {
        Self::Compare {
            key: key.into(),
            cmp: CompareOp::Ge,
            value: value.into(),
        }
    }

    /// Variable must be boolean `true`.
    pub fn is_true(key: impl Into<String>) -> Self {
        Self::eq(key, true)
    }

    /// Variable must be boolean `false`.
    pub fn is_false(key: impl Into<String>) -> Self {
        Self::eq(key, false)
    }

    /// Requires a previous or current visit to the given node.
    pub fn visited(node_id: impl Into<DialogueNodeId>) -> Self {
        Self::Visited {
            node_id: node_id.into(),
        }
    }

    /// Logical conjunction.
    pub fn and(conditions: Vec<DialogueCondition>) -> Self {
        Self::And { conditions }
    }

    /// Logical disjunction.
    pub fn or(conditions: Vec<DialogueCondition>) -> Self {
        Self::Or { conditions }
    }

    /// Logical negation.
    pub fn negate(condition: DialogueCondition) -> Self {
        Self::Not {
            condition: Box::new(condition),
        }
    }
}

/// Side effect executed when entering a node, leaving a node, or picking a choice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum DialogueMutation {
    /// Sets a variable to an explicit value.
    Set { key: String, value: DialogueValue },
    /// Removes a variable if present.
    Unset { key: String },
    /// Adds an integer delta (initializes unset variables from `0`; widens floats).
    Add { key: String, delta: i64 },
    /// Adds a floating-point delta (initializes unset variables from `0.0`; promotes ints).
    AddFloat { key: String, delta: f64 },
    /// Toggles a boolean variable (initializes unset variables to `true`).
    Toggle { key: String },
    /// Appends text to a string variable (initializes unset variables to `suffix`).
    Append { key: String, suffix: String },
    /// Emits a named event for the host game to handle.
    EmitEvent {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        payload: Option<DialogueValue>,
    },
}

impl DialogueMutation {
    /// Sets `key` to `value`.
    pub fn set(key: impl Into<String>, value: impl Into<DialogueValue>) -> Self {
        Self::Set {
            key: key.into(),
            value: value.into(),
        }
    }

    /// Removes `key`.
    pub fn unset(key: impl Into<String>) -> Self {
        Self::Unset { key: key.into() }
    }

    /// Adds integer `delta` to `key`.
    pub fn add(key: impl Into<String>, delta: i64) -> Self {
        Self::Add {
            key: key.into(),
            delta,
        }
    }

    /// Adds float `delta` to `key`.
    pub fn add_float(key: impl Into<String>, delta: f64) -> Self {
        Self::AddFloat {
            key: key.into(),
            delta,
        }
    }

    /// Toggles boolean `key`.
    pub fn toggle(key: impl Into<String>) -> Self {
        Self::Toggle { key: key.into() }
    }

    /// Appends `suffix` to string `key`.
    pub fn append(key: impl Into<String>, suffix: impl Into<String>) -> Self {
        Self::Append {
            key: key.into(),
            suffix: suffix.into(),
        }
    }

    /// Emits a named event with no payload.
    pub fn emit(name: impl Into<String>) -> Self {
        Self::EmitEvent {
            name: name.into(),
            payload: None,
        }
    }

    /// Emits a named event with a typed payload.
    pub fn emit_with(name: impl Into<String>, payload: impl Into<DialogueValue>) -> Self {
        Self::EmitEvent {
            name: name.into(),
            payload: Some(payload.into()),
        }
    }
}

/// An event produced by [`DialogueMutation::EmitEvent`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DialogueEvent {
    /// Event identifier.
    pub name: String,
    /// Optional event payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<DialogueValue>,
}

/// Deterministic variable blackboard used to evaluate dialogue conditions and mutations.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DialogueVariables {
    values: BTreeMap<String, DialogueValue>,
}

impl DialogueVariables {
    /// Creates an empty variable store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces a variable value.
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<DialogueValue>) {
        self.values.insert(key.into(), value.into());
    }

    /// Retrieves a variable by key.
    pub fn get(&self, key: &str) -> Option<&DialogueValue> {
        self.values.get(key)
    }

    /// Retrieves a boolean variable by key.
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(DialogueValue::as_bool)
    }

    /// Retrieves an integer variable by key.
    pub fn get_int(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(DialogueValue::as_int)
    }

    /// Retrieves a numeric variable as `f64`.
    pub fn get_float(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(DialogueValue::as_float)
    }

    /// Retrieves a string variable by key.
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(DialogueValue::as_str)
    }

    /// Removes a variable and returns its previous value, if any.
    pub fn remove(&mut self, key: &str) -> Option<DialogueValue> {
        self.values.remove(key)
    }

    /// Returns true if a variable with `key` is stored.
    pub fn contains(&self, key: &str) -> bool {
        self.values.contains_key(key)
    }

    /// Returns the number of stored variables.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Returns true if no variables are stored.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Clears all variables.
    pub fn clear(&mut self) {
        self.values.clear();
    }

    /// Iterates over `(key, value)` pairs in sorted key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &DialogueValue)> {
        self.values.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Evaluates a condition with empty visit history. Use
    /// [`DialogueRunner::evaluate_condition`] for a running conversation.
    pub fn evaluate(&self, condition: &DialogueCondition) -> bool {
        self.evaluate_with_history(condition, &BTreeSet::new())
    }

    fn evaluate_with_history(
        &self,
        condition: &DialogueCondition,
        visited: &BTreeSet<DialogueNodeId>,
    ) -> bool {
        let evaluate = |c: &DialogueCondition| self.evaluate_with_history(c, visited);
        match condition {
            DialogueCondition::IsSet { key } => self.values.contains_key(key),
            DialogueCondition::IsUnset { key } => !self.values.contains_key(key),
            DialogueCondition::Compare { key, cmp, value } => {
                let Some(actual) = self.values.get(key) else {
                    return false;
                };
                compare_values(actual, *cmp, value)
            }
            DialogueCondition::Visited { node_id } => visited.contains(node_id),
            DialogueCondition::And { conditions } => conditions.iter().all(evaluate),
            DialogueCondition::Or { conditions } => conditions.iter().any(evaluate),
            DialogueCondition::Not { condition } => !evaluate(condition),
        }
    }

    /// Evaluates a slice of conditions as an implicit logical AND.
    pub fn evaluate_all(&self, conditions: &[DialogueCondition]) -> bool {
        conditions.iter().all(|c| self.evaluate(c))
    }

    /// Applies a single [`DialogueMutation`]. Returns an emitted event, if any.
    pub fn apply_mutation(
        &mut self,
        mutation: &DialogueMutation,
    ) -> Result<Option<DialogueEvent>, DialogueError> {
        match mutation {
            DialogueMutation::Set { key, value } => {
                self.values.insert(key.clone(), value.clone());
                Ok(None)
            }
            DialogueMutation::Unset { key } => {
                self.values.remove(key);
                Ok(None)
            }
            DialogueMutation::Add { key, delta } => match self.values.get_mut(key) {
                None => {
                    self.values.insert(key.clone(), DialogueValue::Int(*delta));
                    Ok(None)
                }
                Some(DialogueValue::Int(v)) => {
                    *v = v.saturating_add(*delta);
                    Ok(None)
                }
                Some(DialogueValue::Float(v)) => {
                    *v += *delta as f64;
                    Ok(None)
                }
                Some(other) => Err(DialogueError::MutationTypeMismatch {
                    key: key.clone(),
                    expected: "int or float",
                    actual: other.type_name(),
                }),
            },
            DialogueMutation::AddFloat { key, delta } => match self.values.get_mut(key) {
                None => {
                    self.values
                        .insert(key.clone(), DialogueValue::Float(*delta));
                    Ok(None)
                }
                Some(DialogueValue::Float(v)) => {
                    *v += *delta;
                    Ok(None)
                }
                Some(DialogueValue::Int(v)) => {
                    let sum = *v as f64 + *delta;
                    self.values.insert(key.clone(), DialogueValue::Float(sum));
                    Ok(None)
                }
                Some(other) => Err(DialogueError::MutationTypeMismatch {
                    key: key.clone(),
                    expected: "int or float",
                    actual: other.type_name(),
                }),
            },
            DialogueMutation::Toggle { key } => match self.values.get_mut(key) {
                None => {
                    self.values.insert(key.clone(), DialogueValue::Bool(true));
                    Ok(None)
                }
                Some(DialogueValue::Bool(v)) => {
                    *v = !*v;
                    Ok(None)
                }
                Some(other) => Err(DialogueError::MutationTypeMismatch {
                    key: key.clone(),
                    expected: "bool",
                    actual: other.type_name(),
                }),
            },
            DialogueMutation::Append { key, suffix } => match self.values.get_mut(key) {
                None => {
                    self.values
                        .insert(key.clone(), DialogueValue::String(suffix.clone()));
                    Ok(None)
                }
                Some(DialogueValue::String(s)) => {
                    s.push_str(suffix);
                    Ok(None)
                }
                Some(other) => Err(DialogueError::MutationTypeMismatch {
                    key: key.clone(),
                    expected: "string",
                    actual: other.type_name(),
                }),
            },
            DialogueMutation::EmitEvent { name, payload } => Ok(Some(DialogueEvent {
                name: name.clone(),
                payload: payload.clone(),
            })),
        }
    }

    /// Applies a sequence of mutations in order, returning all emitted events.
    pub fn apply_mutations(
        &mut self,
        mutations: &[DialogueMutation],
    ) -> Result<Vec<DialogueEvent>, DialogueError> {
        let mut events = Vec::new();
        for mutation in mutations {
            if let Some(event) = self.apply_mutation(mutation)? {
                events.push(event);
            }
        }
        Ok(events)
    }
}

fn compare_values(lhs: &DialogueValue, cmp: CompareOp, rhs: &DialogueValue) -> bool {
    match (lhs, rhs) {
        (DialogueValue::Bool(a), DialogueValue::Bool(b)) => match cmp {
            CompareOp::Eq => a == b,
            CompareOp::Ne => a != b,
            _ => false,
        },
        (DialogueValue::Int(a), DialogueValue::Int(b)) => cmp.eval_i64(*a, *b),
        (DialogueValue::Float(a), DialogueValue::Float(b)) => cmp.eval_f64(*a, *b),
        (DialogueValue::Int(a), DialogueValue::Float(b)) => cmp.eval_f64(*a as f64, *b),
        (DialogueValue::Float(a), DialogueValue::Int(b)) => cmp.eval_f64(*a, *b as f64),
        (DialogueValue::String(a), DialogueValue::String(b)) => cmp.eval_ord(a, b),
        _ => false,
    }
}

/// Localized text entry combining a localization key with a fallback string.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueText {
    /// Localization table key (may be empty for unlocalized prototype text).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// Source-language fallback displayed when the key is missing or empty.
    #[serde(default)]
    pub fallback: String,
}

impl DialogueText {
    /// Creates localized text with a key and fallback string.
    pub fn new(key: impl Into<String>, fallback: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            fallback: fallback.into(),
        }
    }

    /// Creates unlocalized text with an empty key and the given fallback text.
    pub fn plain(fallback: impl Into<String>) -> Self {
        Self {
            key: String::new(),
            fallback: fallback.into(),
        }
    }

    /// Resolves this text using `lookup`, falling back to [`Self::fallback`]
    /// if `key` is empty or `lookup` returns `None`.
    pub fn resolve<'a>(&'a self, lookup: impl FnOnce(&str) -> Option<&'a str>) -> &'a str {
        if self.key.is_empty() {
            return &self.fallback;
        }
        lookup(&self.key).unwrap_or(&self.fallback)
    }
}

/// A selectable branch leaving a [`DialogueNode`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DialogueChoice {
    /// Choice identifier, unique within its parent node.
    pub id: String,
    /// Displayed choice prompt (or optional label for silent branch nodes).
    pub text: DialogueText,
    /// Target node when selected. `None` ends the dialogue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<DialogueNodeId>,
    /// All conditions must evaluate to true for this choice to be available.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<DialogueCondition>,
    /// Mutations applied when this choice is chosen.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mutations: Vec<DialogueMutation>,
    /// If true, the runner hides this choice after it has been picked once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub once: bool,
    /// Arbitrary tags (e.g. `"trade"`, `"skill_check"`, `"sarcastic"`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

impl DialogueChoice {
    /// Creates a new choice pointing at `next`.
    pub fn new(id: impl Into<String>, text: DialogueText, next: Option<DialogueNodeId>) -> Self {
        Self {
            id: id.into(),
            text,
            next,
            conditions: Vec::new(),
            mutations: Vec::new(),
            once: false,
            tags: Vec::new(),
        }
    }

    /// Appends a condition to this choice.
    pub fn with_condition(mut self, condition: DialogueCondition) -> Self {
        self.conditions.push(condition);
        self
    }

    /// Appends a mutation to this choice.
    pub fn with_mutation(mut self, mutation: DialogueMutation) -> Self {
        self.mutations.push(mutation);
        self
    }

    /// Marks this choice as single-use within a runner session.
    pub fn once(mut self) -> Self {
        self.once = true;
        self
    }

    /// Adds a tag to this choice.
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }
}

/// Behavioral role of a [`DialogueNode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogueNodeKind {
    /// Standard spoken line with optional player choices or auto-advance `next`.
    #[default]
    Line,
    /// Silent router that immediately picks the first matching choice, else `next`.
    Branch,
    /// Terminal node that executes `on_enter` mutations and ends the conversation.
    End,
}

/// A single node in a [`DialogueGraph`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DialogueNode {
    /// Unique identifier within the owning graph.
    pub id: DialogueNodeId,
    /// Node execution behavior.
    #[serde(default)]
    pub kind: DialogueNodeKind,
    /// Optional speaker name (with localization key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<DialogueText>,
    /// Optional spoken line text (with localization key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<DialogueText>,
    /// Outgoing choices (ordered by priority on [`DialogueNodeKind::Branch`] nodes).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<DialogueChoice>,
    /// Default continuation when there are no choices (or fallback on branch nodes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<DialogueNodeId>,
    /// Mutations executed immediately upon entering this node.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_enter: Vec<DialogueMutation>,
    /// Mutations executed when leaving this node via `advance` or `choose`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_exit: Vec<DialogueMutation>,
    /// Arbitrary tags for tooling or runtime filtering.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Custom key-value metadata (e.g. animation cue, audio clip id, portrait).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, DialogueValue>,
}

impl DialogueNode {
    /// Creates a [`DialogueNodeKind::Line`] node.
    pub fn line(
        id: impl Into<DialogueNodeId>,
        speaker: Option<DialogueText>,
        text: DialogueText,
    ) -> Self {
        Self {
            id: id.into(),
            kind: DialogueNodeKind::Line,
            speaker,
            text: Some(text),
            choices: Vec::new(),
            next: None,
            on_enter: Vec::new(),
            on_exit: Vec::new(),
            tags: Vec::new(),
            metadata: BTreeMap::new(),
        }
    }

    /// Creates a silent [`DialogueNodeKind::Branch`] node.
    pub fn branch(id: impl Into<DialogueNodeId>) -> Self {
        Self {
            id: id.into(),
            kind: DialogueNodeKind::Branch,
            speaker: None,
            text: None,
            choices: Vec::new(),
            next: None,
            on_enter: Vec::new(),
            on_exit: Vec::new(),
            tags: Vec::new(),
            metadata: BTreeMap::new(),
        }
    }

    /// Creates a terminal [`DialogueNodeKind::End`] node.
    pub fn end(id: impl Into<DialogueNodeId>) -> Self {
        Self {
            id: id.into(),
            kind: DialogueNodeKind::End,
            speaker: None,
            text: None,
            choices: Vec::new(),
            next: None,
            on_enter: Vec::new(),
            on_exit: Vec::new(),
            tags: Vec::new(),
            metadata: BTreeMap::new(),
        }
    }

    /// Sets the default continuation target.
    pub fn with_next(mut self, next: impl Into<DialogueNodeId>) -> Self {
        self.next = Some(next.into());
        self
    }

    /// Appends a choice to this node.
    pub fn with_choice(mut self, choice: DialogueChoice) -> Self {
        self.choices.push(choice);
        self
    }

    /// Appends an entry mutation to this node.
    pub fn with_on_enter(mut self, mutation: DialogueMutation) -> Self {
        self.on_enter.push(mutation);
        self
    }

    /// Appends an exit mutation to this node.
    pub fn with_on_exit(mut self, mutation: DialogueMutation) -> Self {
        self.on_exit.push(mutation);
        self
    }

    /// Adds a tag to this node.
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    /// Sets a metadata entry on this node.
    pub fn with_metadata(
        mut self,
        key: impl Into<String>,
        value: impl Into<DialogueValue>,
    ) -> Self {
        self.metadata.insert(key.into(), value.into());
        self
    }
}

/// Structural issue reported by [`DialogueGraph::validate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogueValidationError {
    /// Graph has nodes but no entry node configured.
    MissingEntry,
    /// Configured entry node does not exist in `nodes`.
    InvalidEntry { entry: DialogueNodeId },
    /// A node's `next` points to a missing node.
    DanglingNodeNext {
        node_id: DialogueNodeId,
        target: DialogueNodeId,
    },
    /// A choice's `next` points to a missing node.
    DanglingChoiceTarget {
        node_id: DialogueNodeId,
        choice_id: String,
        target: DialogueNodeId,
    },
    /// Two or more choices on the same node share an `id`.
    DuplicateChoiceId {
        node_id: DialogueNodeId,
        choice_id: String,
    },
    /// Node is not reachable from the entry node.
    UnreachableNode { node_id: DialogueNodeId },
}

impl fmt::Display for DialogueValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingEntry => write!(f, "dialogue graph has nodes but no entry node"),
            Self::InvalidEntry { entry } => {
                write!(f, "entry node '{entry}' does not exist")
            }
            Self::DanglingNodeNext { node_id, target } => {
                write!(
                    f,
                    "node '{node_id}' references missing next node '{target}'"
                )
            }
            Self::DanglingChoiceTarget {
                node_id,
                choice_id,
                target,
            } => write!(
                f,
                "choice '{choice_id}' on node '{node_id}' references missing target '{target}'"
            ),
            Self::DuplicateChoiceId { node_id, choice_id } => {
                write!(f, "duplicate choice id '{choice_id}' on node '{node_id}'")
            }
            Self::UnreachableNode { node_id } => {
                write!(f, "node '{node_id}' is unreachable from entry")
            }
        }
    }
}

impl std::error::Error for DialogueValidationError {}

/// A serializable branching dialogue graph.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DialogueGraph {
    /// Graph identifier.
    pub id: String,
    /// Entry node id where conversations begin by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<DialogueNodeId>,
    /// Nodes keyed by their [`DialogueNodeId`] in deterministic order.
    #[serde(default)]
    pub nodes: BTreeMap<DialogueNodeId, DialogueNode>,
}

impl DialogueGraph {
    /// Creates an empty dialogue graph.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            entry: None,
            nodes: BTreeMap::new(),
        }
    }

    /// Sets the entry node id.
    pub fn with_entry(mut self, entry: impl Into<DialogueNodeId>) -> Self {
        self.entry = Some(entry.into());
        self
    }

    /// Inserts or replaces a node in the graph.
    pub fn add_node(&mut self, node: DialogueNode) {
        self.nodes.insert(node.id.clone(), node);
    }

    /// Returns a reference to a node by id.
    pub fn get_node(&self, id: &str) -> Option<&DialogueNode> {
        self.nodes.get(id)
    }

    /// Removes a node by id.
    pub fn remove_node(&mut self, id: &str) -> Option<DialogueNode> {
        self.nodes.remove(id)
    }

    /// Returns the number of nodes in the graph.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns true if the graph contains no nodes.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Validates graph links, choice uniqueness, entry node, and reachability.
    pub fn validate(&self) -> Vec<DialogueValidationError> {
        let mut errors = Vec::new();

        if self.nodes.is_empty() {
            if let Some(entry) = &self.entry {
                errors.push(DialogueValidationError::InvalidEntry {
                    entry: entry.clone(),
                });
            }
            return errors;
        }

        let valid_entry = match &self.entry {
            None => {
                errors.push(DialogueValidationError::MissingEntry);
                None
            }
            Some(entry) if !self.nodes.contains_key(entry) => {
                errors.push(DialogueValidationError::InvalidEntry {
                    entry: entry.clone(),
                });
                None
            }
            Some(entry) => Some(entry.as_str()),
        };

        for node in self.nodes.values() {
            if let Some(target) = &node.next
                && !self.nodes.contains_key(target)
            {
                errors.push(DialogueValidationError::DanglingNodeNext {
                    node_id: node.id.clone(),
                    target: target.clone(),
                });
            }

            let mut seen_choice_ids = BTreeSet::new();
            for choice in &node.choices {
                if !seen_choice_ids.insert(choice.id.as_str()) {
                    errors.push(DialogueValidationError::DuplicateChoiceId {
                        node_id: node.id.clone(),
                        choice_id: choice.id.clone(),
                    });
                }
                if let Some(target) = &choice.next
                    && !self.nodes.contains_key(target)
                {
                    errors.push(DialogueValidationError::DanglingChoiceTarget {
                        node_id: node.id.clone(),
                        choice_id: choice.id.clone(),
                        target: target.clone(),
                    });
                }
            }
        }

        if let Some(entry) = valid_entry {
            let mut visited = BTreeSet::new();
            let mut stack = vec![entry];
            while let Some(id) = stack.pop() {
                if !visited.insert(id) {
                    continue;
                }
                if let Some(node) = self.nodes.get(id) {
                    if let Some(next) = &node.next {
                        stack.push(next.as_str());
                    }
                    for choice in &node.choices {
                        if let Some(next) = &choice.next {
                            stack.push(next.as_str());
                        }
                    }
                }
            }

            for id in self.nodes.keys() {
                if !visited.contains(id.as_str()) {
                    errors.push(DialogueValidationError::UnreachableNode {
                        node_id: id.clone(),
                    });
                }
            }
        }

        errors
    }

    /// Collects all unique, non-empty localization keys across the graph in sorted order.
    pub fn localization_keys(&self) -> Vec<&str> {
        let mut keys = BTreeSet::new();
        for node in self.nodes.values() {
            if let Some(speaker) = &node.speaker
                && !speaker.key.is_empty()
            {
                keys.insert(speaker.key.as_str());
            }
            if let Some(text) = &node.text
                && !text.key.is_empty()
            {
                keys.insert(text.key.as_str());
            }
            for choice in &node.choices {
                if !choice.text.key.is_empty() {
                    keys.insert(choice.text.key.as_str());
                }
            }
        }
        keys.into_iter().collect()
    }

    /// Serializes this graph to compact JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Serializes this graph to pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a graph from JSON.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

/// Errors produced while executing a [`DialogueGraph`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogueError {
    /// Graph has no entry node configured.
    MissingEntry,
    /// Referenced node does not exist.
    NodeNotFound(DialogueNodeId),
    /// Referenced choice does not exist on the current node.
    ChoiceNotFound {
        node_id: DialogueNodeId,
        choice_id: String,
    },
    /// Choice exists, but its conditions failed or it was already used (`once`).
    ChoiceUnavailable {
        node_id: DialogueNodeId,
        choice_id: String,
    },
    /// `advance` was called on a node that currently has selectable choices.
    ChoiceRequired { node_id: DialogueNodeId },
    /// Operation requires an active conversation.
    NotActive,
    /// Consecutive silent [`DialogueNodeKind::Branch`] hops exceeded the limit.
    BranchLimitExceeded { limit: usize },
    /// A mutation tried to operate on an incompatible variable type.
    MutationTypeMismatch {
        key: String,
        expected: &'static str,
        actual: &'static str,
    },
}

impl fmt::Display for DialogueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingEntry => write!(f, "dialogue graph has no entry node"),
            Self::NodeNotFound(id) => write!(f, "dialogue node '{id}' not found"),
            Self::ChoiceNotFound { node_id, choice_id } => {
                write!(f, "choice '{choice_id}' not found on node '{node_id}'")
            }
            Self::ChoiceUnavailable { node_id, choice_id } => {
                write!(
                    f,
                    "choice '{choice_id}' is currently unavailable on node '{node_id}'"
                )
            }
            Self::ChoiceRequired { node_id } => {
                write!(f, "node '{node_id}' requires selecting a choice")
            }
            Self::NotActive => write!(f, "no dialogue is currently active"),
            Self::BranchLimitExceeded { limit } => {
                write!(f, "exceeded max consecutive branch hops ({limit})")
            }
            Self::MutationTypeMismatch {
                key,
                expected,
                actual,
            } => write!(
                f,
                "cannot mutate variable '{key}': expected {expected}, found {actual}"
            ),
        }
    }
}

impl std::error::Error for DialogueError {}

/// Outcome of starting, advancing, or choosing in a [`DialogueRunner`].
#[derive(Debug, Clone, PartialEq)]
pub struct DialogueStepResult {
    /// Active node after the transition, or `None` if the dialogue ended.
    pub node_id: Option<DialogueNodeId>,
    /// Events emitted during this step in execution order.
    pub events: Vec<DialogueEvent>,
    /// True if the dialogue has terminated.
    pub ended: bool,
}

// Borrow the live state when writing and own the decoded state when loading.
#[derive(Serialize, Deserialize)]
struct DialogueSave<R, V> {
    graph_id: String,
    runner: R,
    variables: V,
}

/// Stateful cursor executing a [`DialogueGraph`] against [`DialogueVariables`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialogueRunner {
    current_node: Option<DialogueNodeId>,
    visited_nodes: BTreeSet<DialogueNodeId>,
    chosen_once: BTreeSet<(DialogueNodeId, String)>,
    max_branch_hops: usize,
}

impl Default for DialogueRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl DialogueRunner {
    /// Creates a new idle runner with [`DEFAULT_MAX_BRANCH_HOPS`].
    pub fn new() -> Self {
        Self {
            current_node: None,
            visited_nodes: BTreeSet::new(),
            chosen_once: BTreeSet::new(),
            max_branch_hops: DEFAULT_MAX_BRANCH_HOPS,
        }
    }

    /// Configures the maximum consecutive silent branch transitions allowed.
    pub fn with_max_branch_hops(mut self, limit: usize) -> Self {
        self.max_branch_hops = limit;
        self
    }

    /// Saves the cursor, visited nodes, spent single-use choices, branch limit and variables.
    pub fn save_json(
        &self,
        graph: &DialogueGraph,
        vars: &DialogueVariables,
    ) -> Result<String, serde_json::Error> {
        if let Some((key, _)) = vars
            .iter()
            .find(|(_, value)| matches!(value, DialogueValue::Float(number) if !number.is_finite()))
        {
            return Err(serde::ser::Error::custom(format!(
                "dialogue variable '{key}' is not a finite JSON number"
            )));
        }
        serde_json::to_string(&DialogueSave {
            graph_id: graph.id.clone(),
            runner: self,
            variables: vars,
        })
    }

    /// Restores a save for this graph without executing mutations or emitting events.
    /// An active cursor must still identify a line in the supplied graph.
    pub fn load_json(
        graph: &DialogueGraph,
        json: &str,
    ) -> Result<(Self, DialogueVariables), serde_json::Error> {
        let save: DialogueSave<Self, DialogueVariables> = serde_json::from_str(json)?;
        if save.graph_id != graph.id {
            return Err(serde::de::Error::custom(format!(
                "dialogue save belongs to graph '{}' instead of '{}'",
                save.graph_id, graph.id
            )));
        }
        if let Some(id) = save.runner.current_node_id()
            && graph
                .get_node(id)
                .is_none_or(|node| node.kind != DialogueNodeKind::Line)
        {
            return Err(serde::de::Error::custom(format!(
                "saved dialogue line '{id}' is missing or has changed kind"
            )));
        }
        Ok((save.runner, save.variables))
    }

    /// Starts execution at `graph.entry`.
    pub fn start(
        &mut self,
        graph: &DialogueGraph,
        vars: &mut DialogueVariables,
    ) -> Result<DialogueStepResult, DialogueError> {
        let entry = graph.entry.as_deref().ok_or(DialogueError::MissingEntry)?;
        self.start_at(graph, entry, vars)
    }

    /// Starts execution at a specific `node_id`.
    pub fn start_at(
        &mut self,
        graph: &DialogueGraph,
        node_id: &str,
        vars: &mut DialogueVariables,
    ) -> Result<DialogueStepResult, DialogueError> {
        self.current_node = None;
        let mut events = Vec::new();
        self.enter_node(graph, node_id, vars, &mut events)?;
        Ok(self.make_step_result(events))
    }

    /// Returns the id of the active node, if any.
    pub fn current_node_id(&self) -> Option<&str> {
        self.current_node.as_deref()
    }

    /// Returns a reference to the active [`DialogueNode`], if any.
    pub fn current_node<'a>(&self, graph: &'a DialogueGraph) -> Option<&'a DialogueNode> {
        self.current_node
            .as_deref()
            .and_then(|id| graph.get_node(id))
    }

    /// Returns true if a dialogue is currently active.
    pub fn is_active(&self) -> bool {
        self.current_node.is_some()
    }

    /// Returns true if `node_id` has been entered during this runner's lifetime.
    pub fn has_visited(&self, node_id: &str) -> bool {
        self.visited_nodes.contains(node_id)
    }

    /// Returns the set of all visited node ids.
    pub fn visited_nodes(&self) -> &BTreeSet<DialogueNodeId> {
        &self.visited_nodes
    }

    /// Ends the active dialogue immediately without running `on_exit` mutations.
    pub fn stop(&mut self) {
        self.current_node = None;
    }

    /// Clears visited history and single-use choice tracking.
    pub fn reset_history(&mut self) {
        self.visited_nodes.clear();
        self.chosen_once.clear();
    }

    /// Evaluates a choice or host-supplied condition with this runner's visit history.
    pub fn evaluate_condition(
        &self,
        condition: &DialogueCondition,
        vars: &DialogueVariables,
    ) -> bool {
        vars.evaluate_with_history(condition, &self.visited_nodes)
    }

    /// Returns the choices on the current node that satisfy conditions and `once` rules.
    pub fn available_choices<'a>(
        &self,
        graph: &'a DialogueGraph,
        vars: &DialogueVariables,
    ) -> Vec<&'a DialogueChoice> {
        let Some(node) = self.current_node(graph) else {
            return Vec::new();
        };
        node.choices
            .iter()
            .filter(|choice| self.is_choice_available(node.id.as_str(), choice, vars))
            .collect()
    }

    /// Selects a choice on the current node by `choice_id`, runs exit/choice mutations,
    /// and transitions to the choice's target node (or ends if `next` is `None`).
    pub fn choose(
        &mut self,
        graph: &DialogueGraph,
        choice_id: &str,
        vars: &mut DialogueVariables,
    ) -> Result<DialogueStepResult, DialogueError> {
        let node_id = self.current_node.clone().ok_or(DialogueError::NotActive)?;
        let node = graph
            .get_node(&node_id)
            .ok_or_else(|| DialogueError::NodeNotFound(node_id.clone()))?;
        let choice = node
            .choices
            .iter()
            .find(|c| c.id == choice_id)
            .ok_or_else(|| DialogueError::ChoiceNotFound {
                node_id: node_id.clone(),
                choice_id: choice_id.to_owned(),
            })?;

        if !self.is_choice_available(&node_id, choice, vars) {
            return Err(DialogueError::ChoiceUnavailable {
                node_id,
                choice_id: choice_id.to_owned(),
            });
        }

        let mut events = Vec::new();
        events.extend(vars.apply_mutations(&node.on_exit)?);
        events.extend(vars.apply_mutations(&choice.mutations)?);

        if choice.once {
            self.chosen_once.insert((node_id, choice.id.clone()));
        }

        match choice.next.as_deref() {
            Some(target) => {
                self.enter_node(graph, target, vars, &mut events)?;
            }
            None => {
                self.current_node = None;
            }
        }

        Ok(self.make_step_result(events))
    }

    /// Advances a node that has no currently available choices along its `next` link.
    /// Returns [`DialogueError::ChoiceRequired`] if the player must pick a choice.
    pub fn advance(
        &mut self,
        graph: &DialogueGraph,
        vars: &mut DialogueVariables,
    ) -> Result<DialogueStepResult, DialogueError> {
        let node_id = self.current_node.clone().ok_or(DialogueError::NotActive)?;
        let node = graph
            .get_node(&node_id)
            .ok_or_else(|| DialogueError::NodeNotFound(node_id.clone()))?;

        if node
            .choices
            .iter()
            .any(|c| self.is_choice_available(&node_id, c, vars))
        {
            return Err(DialogueError::ChoiceRequired { node_id });
        }

        let mut events = Vec::new();
        events.extend(vars.apply_mutations(&node.on_exit)?);

        match node.next.as_deref() {
            Some(target) => {
                self.enter_node(graph, target, vars, &mut events)?;
            }
            None => {
                self.current_node = None;
            }
        }

        Ok(self.make_step_result(events))
    }

    fn is_choice_available(
        &self,
        node_id: &str,
        choice: &DialogueChoice,
        vars: &DialogueVariables,
    ) -> bool {
        if choice.once
            && self
                .chosen_once
                .contains(&(node_id.to_owned(), choice.id.clone()))
        {
            return false;
        }
        choice
            .conditions
            .iter()
            .all(|condition| self.evaluate_condition(condition, vars))
    }

    fn enter_node(
        &mut self,
        graph: &DialogueGraph,
        start_id: &str,
        vars: &mut DialogueVariables,
        events: &mut Vec<DialogueEvent>,
    ) -> Result<(), DialogueError> {
        let mut target_id = start_id.to_owned();
        let mut branch_hops = 0usize;

        loop {
            let node = graph
                .get_node(&target_id)
                .ok_or_else(|| DialogueError::NodeNotFound(target_id.clone()))?;

            self.visited_nodes.insert(target_id.clone());
            events.extend(vars.apply_mutations(&node.on_enter)?);

            match node.kind {
                DialogueNodeKind::Line => {
                    self.current_node = Some(target_id);
                    return Ok(());
                }
                DialogueNodeKind::End => {
                    self.current_node = None;
                    return Ok(());
                }
                DialogueNodeKind::Branch => {
                    branch_hops += 1;
                    if branch_hops > self.max_branch_hops {
                        self.current_node = None;
                        return Err(DialogueError::BranchLimitExceeded {
                            limit: self.max_branch_hops,
                        });
                    }

                    events.extend(vars.apply_mutations(&node.on_exit)?);

                    if let Some(choice) = node
                        .choices
                        .iter()
                        .find(|c| self.is_choice_available(&target_id, c, vars))
                    {
                        events.extend(vars.apply_mutations(&choice.mutations)?);
                        if choice.once {
                            self.chosen_once
                                .insert((target_id.clone(), choice.id.clone()));
                        }
                        match choice.next.as_deref() {
                            Some(next) => {
                                target_id = next.to_owned();
                                continue;
                            }
                            None => {
                                self.current_node = None;
                                return Ok(());
                            }
                        }
                    } else if let Some(next) = node.next.as_deref() {
                        target_id = next.to_owned();
                        continue;
                    } else {
                        self.current_node = None;
                        return Ok(());
                    }
                }
            }
        }
    }

    fn make_step_result(&self, events: Vec<DialogueEvent>) -> DialogueStepResult {
        DialogueStepResult {
            node_id: self.current_node.clone(),
            events,
            ended: self.current_node.is_none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn sample_merchant_graph() -> DialogueGraph {
        let mut graph = DialogueGraph::new("merchant_intro").with_entry("check_met");

        let mut check_met = DialogueNode::branch("check_met")
            .with_choice(
                DialogueChoice::new(
                    "returning",
                    DialogueText::plain(""),
                    Some("welcome_back".into()),
                )
                .with_condition(DialogueCondition::is_true("met_merchant")),
            )
            .with_next("greet_new");
        check_met
            .on_enter
            .push(DialogueMutation::emit("dialogue_opened"));
        graph.add_node(check_met);

        let greet_new = DialogueNode::line(
            "greet_new",
            Some(DialogueText::new("npc.merchant.name", "Merchant")),
            DialogueText::new("dlg.merchant.hello", "Welcome, traveler."),
        )
        .with_on_enter(DialogueMutation::set("met_merchant", true))
        .with_choice(
            DialogueChoice::new(
                "buy_potion",
                DialogueText::new("dlg.merchant.buy_potion", "Buy potion (10g)"),
                Some("bought".into()),
            )
            .with_condition(DialogueCondition::ge("gold", 10_i64))
            .with_mutation(DialogueMutation::add("gold", -10))
            .with_mutation(DialogueMutation::emit_with("item_bought", "potion"))
            .once(),
        )
        .with_choice(
            DialogueChoice::new(
                "ask_rumor",
                DialogueText::new("dlg.merchant.rumor", "Any rumors?"),
                Some("rumor".into()),
            )
            .once(),
        )
        .with_choice(DialogueChoice::new(
            "leave",
            DialogueText::new("dlg.common.bye", "Goodbye."),
            Some("end".into()),
        ));
        graph.add_node(greet_new);

        let welcome_back = DialogueNode::line(
            "welcome_back",
            Some(DialogueText::new("npc.merchant.name", "Merchant")),
            DialogueText::new("dlg.merchant.back", "Good to see you again."),
        )
        .with_next("end");
        graph.add_node(welcome_back);

        let bought = DialogueNode::line(
            "bought",
            Some(DialogueText::new("npc.merchant.name", "Merchant")),
            DialogueText::new("dlg.merchant.thanks", "Here is your potion."),
        )
        .with_next("end");
        graph.add_node(bought);

        let rumor = DialogueNode::line(
            "rumor",
            Some(DialogueText::new("npc.merchant.name", "Merchant")),
            DialogueText::new("dlg.merchant.rumor_line", "Wolves near the bridge."),
        )
        .with_next("greet_new");
        graph.add_node(rumor);

        graph.add_node(DialogueNode::end("end"));
        graph
    }

    #[test]
    fn condition_evaluation_and_numeric_coercion() {
        let mut vars = DialogueVariables::new();
        vars.set("gold", 10_i64);
        vars.set("rep", 2.5_f64);
        vars.set("name", "Aria");
        vars.set("has_key", true);

        assert!(vars.evaluate(&DialogueCondition::is_set("gold")));
        assert!(vars.evaluate(&DialogueCondition::is_unset("missing")));
        assert!(vars.evaluate(&DialogueCondition::eq("gold", 10.0_f64)));
        assert!(vars.evaluate(&DialogueCondition::lt("rep", 3_i64)));
        assert!(vars.evaluate(&DialogueCondition::gt("gold", 5_i64)));
        assert!(vars.evaluate(&DialogueCondition::ne("name", "Bob")));
        assert!(vars.evaluate(&DialogueCondition::is_true("has_key")));
        assert!(!vars.evaluate(&DialogueCondition::is_false("has_key")));

        // Missing or mismatched types return false.
        assert!(!vars.evaluate(&DialogueCondition::eq("missing", 0_i64)));
        assert!(!vars.evaluate(&DialogueCondition::ne("missing", 0_i64)));
        assert!(!vars.evaluate(&DialogueCondition::eq("name", 10_i64)));
        assert!(!vars.evaluate(&DialogueCondition::lt("has_key", true)));

        // Compound predicates.
        let compound = DialogueCondition::and(vec![
            DialogueCondition::ge("gold", 10_i64),
            DialogueCondition::or(vec![
                DialogueCondition::is_true("vip"),
                DialogueCondition::negate(DialogueCondition::is_unset("has_key")),
            ]),
        ]);
        assert!(vars.evaluate(&compound));
        assert!(vars.evaluate(&DialogueCondition::and(vec![])));
        assert!(!vars.evaluate(&DialogueCondition::or(vec![])));
    }

    #[test]
    fn mutations_and_type_mismatch_errors() {
        let mut vars = DialogueVariables::new();

        // Unset initialization semantics.
        assert!(
            vars.apply_mutation(&DialogueMutation::add("coins", 5))
                .unwrap()
                .is_none()
        );
        assert_eq!(vars.get_int("coins"), Some(5));

        vars.apply_mutation(&DialogueMutation::add_float("coins", 2.5))
            .unwrap();
        assert_eq!(vars.get_float("coins"), Some(7.5));

        vars.apply_mutation(&DialogueMutation::add("coins", 2))
            .unwrap();
        assert_eq!(vars.get_float("coins"), Some(9.5));

        vars.apply_mutation(&DialogueMutation::toggle("flag"))
            .unwrap();
        assert_eq!(vars.get_bool("flag"), Some(true));
        vars.apply_mutation(&DialogueMutation::toggle("flag"))
            .unwrap();
        assert_eq!(vars.get_bool("flag"), Some(false));

        vars.apply_mutation(&DialogueMutation::append("log", "a"))
            .unwrap();
        vars.apply_mutation(&DialogueMutation::append("log", "b"))
            .unwrap();
        assert_eq!(vars.get_str("log"), Some("ab"));

        let evt = vars
            .apply_mutation(&DialogueMutation::emit_with("sfx", "chime"))
            .unwrap()
            .unwrap();
        assert_eq!(evt.name, "sfx");
        assert_eq!(evt.payload, Some(DialogueValue::from("chime")));

        // Type mismatches fail cleanly.
        let err = vars
            .apply_mutation(&DialogueMutation::toggle("log"))
            .unwrap_err();
        assert!(matches!(
            err,
            DialogueError::MutationTypeMismatch {
                key,
                expected: "bool",
                actual: "string",
            } if key == "log"
        ));

        vars.apply_mutation(&DialogueMutation::unset("log"))
            .unwrap();
        assert!(!vars.contains("log"));
    }

    #[test]
    fn runner_branching_choices_once_and_events() {
        let graph = sample_merchant_graph();
        assert!(graph.validate().is_empty());

        let mut vars = DialogueVariables::new();
        vars.set("gold", 15_i64);

        let mut runner = DialogueRunner::new();
        let step = runner.start(&graph, &mut vars).unwrap();
        assert_eq!(step.node_id.as_deref(), Some("greet_new"));
        assert!(!step.ended);
        assert_eq!(step.events.len(), 1);
        assert_eq!(step.events[0].name, "dialogue_opened");
        assert_eq!(vars.get_bool("met_merchant"), Some(true));
        assert!(runner.has_visited("check_met"));
        assert!(runner.has_visited("greet_new"));

        // All 3 choices available because gold >= 10.
        let ids: Vec<&str> = runner
            .available_choices(&graph, &vars)
            .into_iter()
            .map(|c| c.id.as_str())
            .collect();
        assert_eq!(ids, vec!["buy_potion", "ask_rumor", "leave"]);

        // Cannot call advance while choices are available.
        assert_eq!(
            runner.advance(&graph, &mut vars).unwrap_err(),
            DialogueError::ChoiceRequired {
                node_id: "greet_new".into()
            }
        );

        // Pick single-use rumor choice, loop back to greet_new.
        let step = runner.choose(&graph, "ask_rumor", &mut vars).unwrap();
        assert_eq!(step.node_id.as_deref(), Some("rumor"));
        let step = runner.advance(&graph, &mut vars).unwrap();
        assert_eq!(step.node_id.as_deref(), Some("greet_new"));

        // ask_rumor is hidden now because `once` is true.
        let ids: Vec<&str> = runner
            .available_choices(&graph, &vars)
            .into_iter()
            .map(|c| c.id.as_str())
            .collect();
        assert_eq!(ids, vec!["buy_potion", "leave"]);

        assert_eq!(
            runner.choose(&graph, "ask_rumor", &mut vars).unwrap_err(),
            DialogueError::ChoiceUnavailable {
                node_id: "greet_new".into(),
                choice_id: "ask_rumor".into(),
            }
        );

        // Buy potion -> deducts gold, emits event, ends via advance -> end node.
        let step = runner.choose(&graph, "buy_potion", &mut vars).unwrap();
        assert_eq!(step.node_id.as_deref(), Some("bought"));
        assert_eq!(vars.get_int("gold"), Some(5));
        assert_eq!(step.events.len(), 1);
        assert_eq!(step.events[0].name, "item_bought");

        let step = runner.advance(&graph, &mut vars).unwrap();
        assert!(step.ended);
        assert_eq!(step.node_id, None);
        assert!(!runner.is_active());

        // Second conversation routes through branch node to welcome_back.
        let step = runner.start(&graph, &mut vars).unwrap();
        assert_eq!(step.node_id.as_deref(), Some("welcome_back"));
    }

    #[test]
    fn saved_conversation_resumes_with_history_and_spent_event_choice() {
        let mut graph = DialogueGraph::new("delivery").with_entry("offer");
        graph.add_node(
            DialogueNode::line("offer", None, DialogueText::plain("Take the parcel?"))
                .with_on_enter(DialogueMutation::add("visits", 1))
                .with_choice(
                    DialogueChoice::new("take", DialogueText::plain("Take"), Some("route".into()))
                        .with_mutation(DialogueMutation::emit("received_parcel"))
                        .once(),
                ),
        );
        let delivered = DialogueCondition::and(vec![
            DialogueCondition::visited("offer"),
            DialogueCondition::negate(DialogueCondition::visited("missing")),
        ]);
        graph.add_node(
            DialogueNode::branch("route").with_choice(
                DialogueChoice::new("return", DialogueText::plain(""), Some("offer".into()))
                    .with_condition(delivered.clone()),
            ),
        );
        let mut vars = DialogueVariables::new();
        let mut runner = DialogueRunner::new().with_max_branch_hops(1);
        runner.start(&graph, &mut vars).unwrap();
        let step = runner.choose(&graph, "take", &mut vars).unwrap();
        assert_eq!(
            step.events,
            vec![DialogueEvent {
                name: "received_parcel".into(),
                payload: None
            }]
        );

        let saved = runner.save_json(&graph, &vars).unwrap();
        let (mut resumed, mut vars) = DialogueRunner::load_json(&graph, &saved).unwrap();
        assert_eq!(resumed.current_node_id(), Some("offer"));
        assert_eq!(resumed.max_branch_hops, 1);
        assert_eq!(vars.get_int("visits"), Some(2));
        assert!(resumed.has_visited("route"));
        assert!(resumed.evaluate_condition(&delivered, &vars));
        assert!(!vars.evaluate(&delivered));
        assert!(resumed.available_choices(&graph, &vars).is_empty());
        assert!(matches!(
            resumed.choose(&graph, "take", &mut vars),
            Err(DialogueError::ChoiceUnavailable { .. })
        ));
        let step = resumed.advance(&graph, &mut vars).unwrap();
        assert!(step.ended && step.events.is_empty());
        let ended = resumed.save_json(&graph, &vars).unwrap();
        assert!(
            !DialogueRunner::load_json(&graph, &ended)
                .unwrap()
                .0
                .is_active()
        );
    }

    #[test]
    fn dialogue_save_rejects_wrong_graph_stale_cursor_and_non_finite_values() {
        let mut graph = sample_merchant_graph();
        let mut vars = DialogueVariables::new();
        let mut runner = DialogueRunner::new();
        runner.start(&graph, &mut vars).unwrap();
        let save = runner.save_json(&graph, &vars).unwrap();
        assert!(DialogueRunner::load_json(&DialogueGraph::new("other"), &save).is_err());
        graph.remove_node("greet_new");
        assert!(DialogueRunner::load_json(&graph, &save).is_err());
        graph.add_node(DialogueNode::end("greet_new"));
        assert!(DialogueRunner::load_json(&graph, &save).is_err());
        vars.set("score", f64::INFINITY);
        assert!(runner.save_json(&graph, &vars).is_err());
    }

    #[test]
    fn branch_cycle_hits_hop_limit() {
        let mut graph = DialogueGraph::new("loop").with_entry("a");
        graph.add_node(DialogueNode::branch("a").with_next("b"));
        graph.add_node(DialogueNode::branch("b").with_next("a"));

        let mut vars = DialogueVariables::new();
        let mut runner = DialogueRunner::new().with_max_branch_hops(8);
        let err = runner.start(&graph, &mut vars).unwrap_err();
        assert_eq!(err, DialogueError::BranchLimitExceeded { limit: 8 });
        assert!(!runner.is_active());
    }

    #[test]
    fn validation_reports_structural_issues() {
        let mut graph = DialogueGraph::new("broken").with_entry("start");
        let start = DialogueNode::line("start", None, DialogueText::plain("Hi"))
            .with_next("missing_next")
            .with_choice(DialogueChoice::new(
                "dup",
                DialogueText::plain("One"),
                Some("missing_target".into()),
            ))
            .with_choice(DialogueChoice::new("dup", DialogueText::plain("Two"), None));
        graph.add_node(start);
        graph.add_node(DialogueNode::end("orphan"));

        let errors = graph.validate();
        assert!(errors.contains(&DialogueValidationError::DanglingNodeNext {
            node_id: "start".into(),
            target: "missing_next".into(),
        }));
        assert!(
            errors.contains(&DialogueValidationError::DuplicateChoiceId {
                node_id: "start".into(),
                choice_id: "dup".into(),
            })
        );
        assert!(
            errors.contains(&DialogueValidationError::DanglingChoiceTarget {
                node_id: "start".into(),
                choice_id: "dup".into(),
                target: "missing_target".into(),
            })
        );
        assert!(errors.contains(&DialogueValidationError::UnreachableNode {
            node_id: "orphan".into(),
        }));
    }

    #[test]
    fn localization_keys_and_resolution() {
        let graph = sample_merchant_graph();
        let keys = graph.localization_keys();
        assert!(keys.contains(&"npc.merchant.name"));
        assert!(keys.contains(&"dlg.merchant.hello"));
        assert!(keys.contains(&"dlg.common.bye"));
        // Deduplicated.
        assert_eq!(
            keys.iter().filter(|k| **k == "npc.merchant.name").count(),
            1
        );

        let mut table = HashMap::new();
        table.insert("dlg.merchant.hello", "Willkommen, Reisender.");

        let hello = graph.get_node("greet_new").unwrap().text.as_ref().unwrap();
        assert_eq!(
            hello.resolve(|k| table.get(k).copied()),
            "Willkommen, Reisender."
        );

        let missing = DialogueText::new("dlg.missing", "Fallback line");
        assert_eq!(missing.resolve(|k| table.get(k).copied()), "Fallback line");

        let plain = DialogueText::plain("Literal");
        assert_eq!(plain.resolve(|_| Some("ignored")), "Literal");
    }

    #[test]
    fn serde_json_round_trip() {
        let graph = sample_merchant_graph();
        let json = graph.to_json_pretty().unwrap();
        let decoded = DialogueGraph::from_json(&json).unwrap();
        assert_eq!(decoded, graph);

        let mut vars = DialogueVariables::new();
        vars.set("gold", 42_i64);
        vars.set("name", "Kael");
        let vars_json = serde_json::to_string(&vars).unwrap();
        let vars_decoded: DialogueVariables = serde_json::from_str(&vars_json).unwrap();
        assert_eq!(vars_decoded, vars);
    }
}
