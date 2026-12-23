//! Typed authoring of cairn_scene material graphs in the live rimgui editor.
//! See README.md for the panel host and the boundary between draft and scene.

mod compiler;
mod panel;

use anyhow::{Result, bail, ensure};
use cairn_scene::{Entity, MaterialGraph, MaterialNode as Node, NodeId, PbrMaterialOutput};
use rimgui::Vec2;
use std::collections::BTreeMap;

pub use compiler::{Compiled, compile};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PortType {
    Scalar,
    Rgba,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    A,
    B,
    T,
    Albedo,
    Roughness,
    Metallic,
    Ao,
}

impl Input {
    pub fn of(node: &Node) -> &'static [Self] {
        match node {
            Node::Constant { .. } | Node::Color { .. } => &[],
            Node::Add { .. } | Node::Multiply { .. } => &[Self::A, Self::B],
            Node::Lerp { .. } => &[Self::A, Self::B, Self::T],
            Node::Output { .. } => &[Self::Albedo, Self::Roughness, Self::Metallic, Self::Ao],
        }
    }

    /// A and B are polymorphic. A scalar paired with RGBA is broadcast to all lanes.
    pub fn required_type(self) -> Option<PortType> {
        match self {
            Self::A | Self::B => None,
            Self::Albedo => Some(PortType::Rgba),
            _ => Some(PortType::Scalar),
        }
    }

    fn check(self, dst: NodeId, src: NodeId, kind: PortType) -> Result<()> {
        if let Some(required) = self.required_type() {
            ensure!(
                kind == required,
                "#{dst} {self:?} needs {required:?}. Source #{src} is {kind:?}."
            );
        }
        Ok(())
    }

    pub fn source(self, node: &Node) -> Option<NodeId> {
        match (self, node) {
            (Self::A, Node::Add { a, .. } | Node::Multiply { a, .. } | Node::Lerp { a, .. }) => {
                Some(*a)
            }
            (Self::B, Node::Add { b, .. } | Node::Multiply { b, .. } | Node::Lerp { b, .. }) => {
                Some(*b)
            }
            (Self::T, Node::Lerp { t, .. }) => Some(*t),
            (Self::Albedo, Node::Output { albedo, .. }) => *albedo,
            (Self::Roughness, Node::Output { roughness, .. }) => *roughness,
            (Self::Metallic, Node::Output { metallic, .. }) => *metallic,
            (Self::Ao, Node::Output { ao, .. }) => *ao,
            _ => None,
        }
    }

    fn set(self, node: &mut Node, src: Option<NodeId>) -> Result<()> {
        match (self, node) {
            (Self::A, Node::Add { a, .. } | Node::Multiply { a, .. } | Node::Lerp { a, .. })
            | (
                Self::B,
                Node::Add { b: a, .. } | Node::Multiply { b: a, .. } | Node::Lerp { b: a, .. },
            )
            | (Self::T, Node::Lerp { t: a, .. }) => {
                let Some(id) = src else {
                    bail!("Required operand. Connect a replacement source.")
                };
                *a = id;
            }
            (Self::Albedo, Node::Output { albedo, .. }) => *albedo = src,
            (Self::Roughness, Node::Output { roughness, .. }) => *roughness = src,
            (Self::Metallic, Node::Output { metallic, .. }) => *metallic = src,
            (Self::Ao, Node::Output { ao, .. }) => *ao = src,
            _ => bail!("This node has no {self:?} input"),
        }
        Ok(())
    }
}

fn entity_channels(entity: &Entity) -> PbrMaterialOutput {
    let [r, g, b] = entity.color;
    PbrMaterialOutput {
        albedo: [r, g, b, 1.0],
        roughness: entity.roughness,
        metallic: entity.metallic,
        ao: entity.ao,
    }
}

fn supported(entity: &Entity) -> bool {
    entity.has_mesh_renderer && entity.mesh_path.is_none()
}

/// Scene mutation is separate from the panel so the host can push a single undo snapshot.
pub struct Editor {
    target: u64,
    graph: MaterialGraph,
    compiled: Compiled,
    positions: BTreeMap<NodeId, Vec2>,
    pan: Vec2,
    custom_layout: bool,
    selected: NodeId,
    pending_source: Option<NodeId>,
    drag: Option<panel::Drag>,
    message: Option<String>,
    show_code: bool,
}

impl Editor {
    pub fn new(entity: &Entity) -> Result<Self> {
        let p = entity_channels(entity);
        let mut graph = MaterialGraph::new();
        let albedo = graph.add_node(Node::Color { rgba: p.albedo });
        let [roughness, metallic, ao] =
            [p.roughness, p.metallic, p.ao].map(|value| graph.add_node(Node::Constant { value }));
        graph.add_node(Node::Output {
            albedo: Some(albedo),
            roughness: Some(roughness),
            metallic: Some(metallic),
            ao: Some(ao),
        });
        Self::from_graph(entity, graph, &[])
    }

    /// Scene graphs do not expose an iterator. Pass node_ids() alongside graph()
    /// to preserve unconnected work when reopening a draft, or &[] for a connected graph.
    pub fn from_graph(entity: &Entity, graph: MaterialGraph, extra: &[NodeId]) -> Result<Self> {
        ensure!(supported(entity), "Select a built-in mesh with a renderer");
        ensure!(extra.len() <= compiler::MAX_NODES, "Too many node IDs");
        let compiled = if extra.is_empty() {
            compile(&graph)?
        } else {
            compiler::compile_with(&graph, extra.iter().copied())?
        };
        ensure!(
            compiled.samples.len() + 1 == graph.node_count(),
            "Missing detached node IDs"
        );
        let sink = graph.output_node().expect("validated output");
        let selected = compiled.active.first().copied().unwrap_or(sink);
        let mut editor = Self {
            target: entity.id,
            graph,
            compiled,
            positions: BTreeMap::new(),
            pan: Vec2::ZERO,
            custom_layout: false,
            selected,
            pending_source: None,
            drag: None,
            message: None,
            show_code: false,
        };
        editor.arrange();
        Ok(editor)
    }

    pub fn graph(&self) -> &MaterialGraph {
        &self.graph
    }

    pub fn node_ids(&self) -> Vec<NodeId> {
        self.positions.keys().copied().collect()
    }

    pub fn compiled(&self) -> &Compiled {
        &self.compiled
    }

    fn commit(&mut self, graph: MaterialGraph, ids: Vec<NodeId>) -> Result<()> {
        // Recheck every consumer, even when a rewire changes the type of a shared subgraph.
        let compiled = compiler::compile_with(&graph, ids)?;
        ensure!(
            compiled.samples.len() + 1 == graph.node_count(),
            "Invalid graph node list"
        );
        self.graph = graph;
        self.compiled = compiled;
        Ok(())
    }

    /// Replaces one wire atomically. Only surface inputs may be disconnected.
    pub fn wire(&mut self, dst: NodeId, input: Input, source: Option<NodeId>) -> Result<()> {
        let mut graph = self.graph().clone();
        let Some(mut node) = graph.node(dst).cloned() else {
            bail!("Unknown target #{dst}")
        };
        input.set(&mut node, source)?;
        graph.set_node(dst, node);
        self.commit(graph, self.node_ids())
    }

    pub fn set_parameter(&mut self, id: NodeId, node: Node) -> Result<()> {
        ensure!(
            matches!(
                (self.graph.node(id), &node),
                (Some(Node::Constant { .. }), Node::Constant { .. })
                    | (Some(Node::Color { .. }), Node::Color { .. })
            ),
            "Expected a matching scalar or color parameter at #{id}"
        );
        let mut graph = self.graph().clone();
        graph.set_node(id, node);
        self.commit(graph, self.node_ids())
    }

    pub fn add(&mut self, node: Node) -> Result<NodeId> {
        ensure!(
            !matches!(node, Node::Output { .. }),
            "The graph already has a PBR output"
        );
        let mut graph = self.graph().clone();
        let id = graph.add_node(node);
        ensure!(
            self.graph.node(id).is_none(),
            "Node ID #{id} already exists"
        );
        let mut ids = self.node_ids();
        ids.push(id);
        self.commit(graph, ids)?;
        self.place_new(id);
        self.selected = id;
        self.pending_source = None;
        Ok(id)
    }

    pub fn remove(&mut self, id: NodeId) -> Result<()> {
        let sink = self.graph.output_node().expect("validated output");
        ensure!(id != sink, "The PBR output is required");
        let mut graph = self.graph().clone();
        ensure!(graph.remove_node(id).is_some(), "Unknown node #{id}");
        let ids = self
            .positions
            .keys()
            .copied()
            .filter(|&n| n != id)
            .collect();
        self.commit(graph, ids)?;
        self.positions.remove(&id);
        if self.selected == id {
            self.selected = sink;
        }
        self.pending_source = None;
        self.drag = None;
        Ok(())
    }

    pub fn would_change(&self, entity: &Entity) -> bool {
        let mut p = self.compiled().preview();
        p.albedo[3] = 1.0; // Entity stores RGB only.
        entity.id == self.target && supported(entity) && entity_channels(entity) != p
    }

    /// Writes only built-in mesh RGB and the three PBR factors.
    pub fn apply_to(&self, entity: &mut Entity) -> bool {
        if !self.would_change(entity) {
            return false;
        }
        let p = self.compiled.preview();
        let [r, g, b, _] = p.albedo;
        entity.color = [r, g, b];
        entity.roughness = p.roughness;
        entity.metallic = p.metallic;
        entity.ao = p.ao;
        true
    }
}

#[cfg(test)]
mod tests;
