//! Visual scripting document and rimgui editor. Only ScriptNode fields own edges.
//! Selection, layout and pointer gestures never enter the runtime asset.
mod canvas;
#[cfg(test)]
mod tests;

use cairn_script_core::visual_script::{
    ScriptNode as Node, ScriptNodeId as Id, ScriptPort as Port, ScriptPortType as Type,
    VisualScript, VisualScriptDiagnostic as Diagnostic, VisualScriptError,
    VisualScriptValidation as Validation,
};
use rimgui::Vec2;
use std::{collections::BTreeMap, fmt};

/// A socket stores a reference. The opposite pin represents the referenced
/// node itself (a float source or a flow destination). Either end may be dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pin {
    Node(Id),
    Socket(Id, Port),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Replace,
    Add,
    Toggle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    MissingNode(Id),
    UnknownPort(Id, Port),
    IncompatiblePins,
    AlreadyConnected,
    Required(Id, Port),
    Invalid(Diagnostic),
    IdUnavailable(Id),
    InvalidPosition,
    Selection(&'static str),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingNode(id) => write!(f, "Missing node #{id}"),
            Self::UnknownPort(id, port) => write!(f, "No {port:?} socket on #{id}"),
            Self::IncompatiblePins => f.write_str("Connect a socket to a node pin"),
            Self::AlreadyConnected => f.write_str("Already connected"),
            Self::Required(id, port) => {
                write!(f, "Reconnect #{id}.{port:?} before removing this link")
            }
            Self::Invalid(d) => {
                if let Some((id, port)) = d.socket {
                    write!(f, "#{id}.{port:?} - ")?;
                }
                d.error.fmt(f)
            }
            Self::IdUnavailable(id) => write!(f, "Node ID #{id} is already in use"),
            Self::InvalidPosition => f.write_str("Invalid canvas position"),
            Self::Selection(hint) => f.write_str(hint),
        }
    }
}

impl std::error::Error for EditError {}

pub struct VisualGraph {
    script: VisualScript,
    report: Validation,
    positions: BTreeMap<Id, Vec2>,
    order: Vec<Id>,
    selected: Vec<Id>,
    revision: u64,
    canvas: canvas::Canvas,
}

impl VisualGraph {
    /// Invalid assets are editable too. Keep the core's full report, even for
    /// dangling connections on nodes outside the current execution path.
    pub fn new(script: VisualScript) -> Self {
        let order: Vec<_> = script.nodes().keys().copied().collect();
        Self {
            positions: order
                .iter()
                .enumerate()
                .map(|(i, &id)| (id, slot(i)))
                .collect(),
            order,
            selected: vec![],
            revision: 0,
            report: script.validate(),
            script,
            canvas: canvas::Canvas::default(),
        }
    }

    pub fn script(&self) -> &VisualScript {
        &self.script
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Host-facing graph diagnostics are staged for integration"
        )
    )]
    pub fn validation(&self) -> &Validation {
        &self.report
    }

    /// Changes only on edits to the runtime asset, never on canvas navigation.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn position(&self, id: Id) -> Option<Vec2> {
        self.positions.get(&id).copied()
    }

    pub fn set_position(&mut self, id: Id, pos: Vec2) -> Result<(), EditError> {
        check_position(pos)?;
        *self
            .positions
            .get_mut(&id)
            .ok_or(EditError::MissingNode(id))? = pos;
        Ok(())
    }

    /// Click order is significant for the Branch, Add and Multiply tools.
    pub fn selection(&self) -> &[Id] {
        &self.selected
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
    }

    pub fn select(&mut self, id: Id, mode: Selection) -> Result<(), EditError> {
        self.node(id)?;
        if mode == Selection::Replace {
            self.clear_selection();
        }
        if let Some(i) = self.selected.iter().position(|&n| n == id) {
            if mode == Selection::Toggle {
                self.selected.remove(i);
            }
        } else {
            self.selected.push(id);
        }
        Ok(())
    }

    pub fn set_entry(&mut self, id: Option<Id>) -> Result<(), EditError> {
        if let Some(id) = id {
            self.node(id)?;
        }
        if self.script.entry() != id {
            self.script.set_entry(id);
            self.report = self.script.validate();
            self.changed();
        }
        Ok(())
    }

    pub fn insert(&mut self, node: Node, pos: Vec2) -> Result<Id, EditError> {
        check_position(pos)?;
        let mut script = self.script.clone();
        let id = script.add_node(node);
        // The core allocator saturates at u32::MAX. A stale next_id can also
        // collide with an existing node or silently bind an imported broken link.
        if self.script.get_node(id).is_some()
            || self
                .report
                .diagnostics
                .iter()
                .any(|d| d.error == VisualScriptError::MissingNode(id))
        {
            return Err(EditError::IdUnavailable(id));
        }
        self.commit(script)?;
        self.positions.insert(id, pos);
        self.order.push(id);
        Ok(id)
    }

    pub fn replace(&mut self, id: Id, node: Node) -> Result<(), EditError> {
        if self.node(id)? == &node {
            return Ok(());
        }
        let mut script = self.script.clone();
        script.set_node(id, node);
        self.commit(script)
    }

    /// Delete as a unit. Mandatory references between deleted nodes are fine.
    /// Surviving optional references are cleared and required ones veto deletion.
    pub fn delete_selected(&mut self) -> Result<(), EditError> {
        if self.selected.is_empty() {
            return Ok(());
        }
        let mut script = self.script.clone();
        for &id in &self.selected {
            script.remove_node(id);
        }
        for (&id, node) in self.script.nodes() {
            if script.get_node(id).is_none() {
                continue;
            }
            let mut updated = None;
            for (port, target) in node.ports() {
                if let Some(target) = target
                    && script.get_node(target).is_none()
                    && self.script.get_node(target).is_some()
                {
                    assign(updated.get_or_insert_with(|| node.clone()), id, port, None)?;
                }
            }
            if let Some(node) = updated {
                script.set_node(id, node);
            }
        }
        self.commit(script)?;
        self.order.retain(|id| self.script.get_node(*id).is_some());
        for id in self.selected.drain(..) {
            self.positions.remove(&id);
        }
        Ok(())
    }

    pub fn disconnect(&mut self, owner: Id, port: Port) -> Result<(), EditError> {
        let mut node = self.node(owner)?.clone();
        assign(&mut node, owner, port, None)?;
        self.replace(owner, node)
    }

    /// Same transaction as connect, without committing or executing any node.
    pub fn preview(&self, a: Pin, b: Pin) -> Result<(), EditError> {
        self.check(&self.connected(a, b)?).map(|_| ())
    }

    pub fn connect(&mut self, a: Pin, b: Pin) -> Result<(), EditError> {
        self.commit(self.connected(a, b)?)
    }

    fn connected(&self, a: Pin, b: Pin) -> Result<VisualScript, EditError> {
        let ((Pin::Socket(owner, port), Pin::Node(target))
        | (Pin::Node(target), Pin::Socket(owner, port))) = (a, b)
        else {
            return Err(EditError::IncompatiblePins);
        };
        let mut node = self.node(owner)?.clone();
        self.node(target)?;
        if node.ports().contains(&(port, Some(target))) {
            return Err(EditError::AlreadyConnected);
        }
        assign(&mut node, owner, port, Some(target))?;
        let mut script = self.script.clone();
        script.set_node(owner, node);
        Ok(script)
    }

    fn node(&self, id: Id) -> Result<&Node, EditError> {
        self.script.get_node(id).ok_or(EditError::MissingNode(id))
    }

    fn check(&self, script: &VisualScript) -> Result<Validation, EditError> {
        // Replacing a branch arm can invalidate a different socket further up
        // the graph. Compare complete core reports so other drafts remain editable.
        let report = script.validate();
        for diagnostic in &report.diagnostics {
            if diagnostic.error != VisualScriptError::MissingEntry
                && !self.report.diagnostics.contains(diagnostic)
            {
                return Err(EditError::Invalid(diagnostic.clone()));
            }
        }
        Ok(report)
    }

    fn commit(&mut self, script: VisualScript) -> Result<(), EditError> {
        self.report = self.check(&script)?;
        self.script = script;
        self.changed();
        Ok(())
    }

    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.canvas.cancel();
    }
}

fn check_position(pos: Vec2) -> Result<(), EditError> {
    if pos.x.is_finite() && pos.y.is_finite() {
        Ok(())
    } else {
        Err(EditError::InvalidPosition)
    }
}

fn slot(index: usize) -> Vec2 {
    Vec2::new(
        36.0 + (index % 3) as f32 * 260.0,
        40.0 + (index / 3) as f32 * 166.0,
    )
}

// script-core exposes read-only ports. This is the sole mapping for writes.
// Do not manufacture dummy IDs or encode unconnected inputs as node zero.
fn assign(node: &mut Node, id: Id, port: Port, target: Option<Id>) -> Result<(), EditError> {
    let field = match (node, port) {
        (Node::Add { a, .. } | Node::Multiply { a, .. }, Port::A) => a,
        (Node::Add { b, .. } | Node::Multiply { b, .. }, Port::B) => b,
        (Node::Branch { condition, .. }, Port::Condition) => condition,
        (Node::Branch { when_true, .. }, Port::WhenTrue) => when_true,
        (Node::Branch { when_false, .. }, Port::WhenFalse) => when_false,
        (Node::SetEntityY { y, .. }, Port::Y) => y,
        (Node::Log { value: field, .. }, Port::Value)
        | (Node::Log { next: field, .. } | Node::SetEntityY { next: field, .. }, Port::Next) => {
            *field = target;
            return Ok(());
        }
        _ => return Err(EditError::UnknownPort(id, port)),
    };
    *field = target.ok_or(EditError::Required(id, port))?;
    Ok(())
}
