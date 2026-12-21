//! Node-based PBR material graph with cycle-safe evaluation.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Unique identifier for a node inside a [`MaterialGraph`].
pub type NodeId = u32;

/// A node in a [`MaterialGraph`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MaterialNode {
    Constant {
        value: f32,
    },
    Color {
        rgba: [f32; 4],
    },
    Add {
        a: NodeId,
        b: NodeId,
    },
    Multiply {
        a: NodeId,
        b: NodeId,
    },
    Lerp {
        a: NodeId,
        b: NodeId,
        t: NodeId,
    },
    Output {
        albedo: Option<NodeId>,
        roughness: Option<NodeId>,
        metallic: Option<NodeId>,
        ao: Option<NodeId>,
    },
}

/// Evaluated PBR material channels produced by a [`MaterialGraph`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PbrMaterialOutput {
    pub albedo: [f32; 4],
    pub roughness: f32,
    pub metallic: f32,
    pub ao: f32,
}

impl Default for PbrMaterialOutput {
    fn default() -> Self {
        Self {
            albedo: [1.0, 1.0, 1.0, 1.0],
            roughness: 0.5,
            metallic: 0.0,
            ao: 1.0,
        }
    }
}

/// Errors produced when evaluating a [`MaterialGraph`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MaterialGraphError {
    MissingOutput,
    MissingNode(NodeId),
    CycleDetected(NodeId),
}

impl fmt::Display for MaterialGraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingOutput => write!(f, "material graph has no output node"),
            Self::MissingNode(id) => write!(f, "material graph references missing node {id}"),
            Self::CycleDetected(id) => write!(f, "cycle detected at material graph node {id}"),
        }
    }
}

impl std::error::Error for MaterialGraphError {}

/// Directed node graph evaluating to PBR surface parameters (`albedo`, `roughness`, `metallic`, `ao`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MaterialGraph {
    nodes: BTreeMap<NodeId, MaterialNode>,
    next_id: NodeId,
    output_node: Option<NodeId>,
}

impl MaterialGraph {
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a new node and returns its assigned [`NodeId`].
    /// If the node is `MaterialNode::Output` and no output node is set yet, it becomes the graph output.
    pub fn add_node(&mut self, node: MaterialNode) -> NodeId {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        if matches!(node, MaterialNode::Output { .. }) && self.output_node.is_none() {
            self.output_node = Some(id);
        }
        self.nodes.insert(id, node);
        id
    }

    /// Inserts or replaces a node at a specific [`NodeId`].
    pub fn set_node(&mut self, id: NodeId, node: MaterialNode) {
        if id >= self.next_id {
            self.next_id = id.saturating_add(1);
        }
        if matches!(node, MaterialNode::Output { .. }) && self.output_node.is_none() {
            self.output_node = Some(id);
        }
        self.nodes.insert(id, node);
    }

    pub fn set_output_node(&mut self, id: NodeId) {
        self.output_node = Some(id);
    }

    pub fn output_node(&self) -> Option<NodeId> {
        self.output_node
    }

    pub fn node(&self, id: NodeId) -> Option<&MaterialNode> {
        self.nodes.get(&id)
    }

    pub fn remove_node(&mut self, id: NodeId) -> Option<MaterialNode> {
        if self.output_node == Some(id) {
            self.output_node = None;
        }
        self.nodes.remove(&id)
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Evaluates an arbitrary node's RGBA/broadcast vector value with cycle detection.
    pub fn evaluate_node(&self, id: NodeId) -> Result<[f32; 4], MaterialGraphError> {
        let mut visiting = BTreeSet::new();
        let mut memo = BTreeMap::new();
        self.eval_vec4(id, &mut visiting, &mut memo)
    }

    /// Evaluates the graph's output node into [`PbrMaterialOutput`], rejecting cycles and dangling references.
    pub fn evaluate(&self) -> Result<PbrMaterialOutput, MaterialGraphError> {
        let output_id = self.output_node.ok_or(MaterialGraphError::MissingOutput)?;
        let output_node = self
            .nodes
            .get(&output_id)
            .ok_or(MaterialGraphError::MissingNode(output_id))?;

        let (albedo_id, roughness_id, metallic_id, ao_id) = match output_node {
            MaterialNode::Output {
                albedo,
                roughness,
                metallic,
                ao,
            } => (*albedo, *roughness, *metallic, *ao),
            _ => return Err(MaterialGraphError::MissingOutput),
        };

        let mut visiting = BTreeSet::new();
        visiting.insert(output_id);
        let mut memo = BTreeMap::new();

        let defaults = PbrMaterialOutput::default();
        let albedo = match albedo_id {
            Some(id) => clamp_rgba(self.eval_vec4(id, &mut visiting, &mut memo)?),
            None => defaults.albedo,
        };
        let roughness = match roughness_id {
            Some(id) => self.eval_vec4(id, &mut visiting, &mut memo)?[0].clamp(0.0, 1.0),
            None => defaults.roughness,
        };
        let metallic = match metallic_id {
            Some(id) => self.eval_vec4(id, &mut visiting, &mut memo)?[0].clamp(0.0, 1.0),
            None => defaults.metallic,
        };
        let ao = match ao_id {
            Some(id) => self.eval_vec4(id, &mut visiting, &mut memo)?[0].clamp(0.0, 1.0),
            None => defaults.ao,
        };

        Ok(PbrMaterialOutput {
            albedo,
            roughness,
            metallic,
            ao,
        })
    }

    fn eval_vec4(
        &self,
        id: NodeId,
        visiting: &mut BTreeSet<NodeId>,
        memo: &mut BTreeMap<NodeId, [f32; 4]>,
    ) -> Result<[f32; 4], MaterialGraphError> {
        if let Some(cached) = memo.get(&id) {
            return Ok(*cached);
        }
        if !visiting.insert(id) {
            return Err(MaterialGraphError::CycleDetected(id));
        }

        let node = self
            .nodes
            .get(&id)
            .ok_or(MaterialGraphError::MissingNode(id))?;

        let value = match node {
            MaterialNode::Constant { value } => [*value, *value, *value, *value],
            MaterialNode::Color { rgba } => *rgba,
            MaterialNode::Add { a, b } => {
                let va = self.eval_vec4(*a, visiting, memo)?;
                let vb = self.eval_vec4(*b, visiting, memo)?;
                [va[0] + vb[0], va[1] + vb[1], va[2] + vb[2], va[3] + vb[3]]
            }
            MaterialNode::Multiply { a, b } => {
                let va = self.eval_vec4(*a, visiting, memo)?;
                let vb = self.eval_vec4(*b, visiting, memo)?;
                [va[0] * vb[0], va[1] * vb[1], va[2] * vb[2], va[3] * vb[3]]
            }
            MaterialNode::Lerp { a, b, t } => {
                let va = self.eval_vec4(*a, visiting, memo)?;
                let vb = self.eval_vec4(*b, visiting, memo)?;
                let vt = self.eval_vec4(*t, visiting, memo)?;
                [
                    lerp(va[0], vb[0], vt[0].clamp(0.0, 1.0)),
                    lerp(va[1], vb[1], vt[1].clamp(0.0, 1.0)),
                    lerp(va[2], vb[2], vt[2].clamp(0.0, 1.0)),
                    lerp(va[3], vb[3], vt[3].clamp(0.0, 1.0)),
                ]
            }
            MaterialNode::Output { albedo, .. } => match albedo {
                Some(a) => self.eval_vec4(*a, visiting, memo)?,
                None => PbrMaterialOutput::default().albedo,
            },
        };

        visiting.remove(&id);
        memo.insert(id, value);
        Ok(value)
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn clamp_rgba(v: [f32; 4]) -> [f32; 4] {
    [
        v[0].clamp(0.0, 1.0),
        v[1].clamp(0.0, 1.0),
        v[2].clamp(0.0, 1.0),
        v[3].clamp(0.0, 1.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn evaluates_pbr_graph_with_math_and_lerp() {
        let mut graph = MaterialGraph::new();
        let red = graph.add_node(MaterialNode::Color {
            rgba: [1.0, 0.0, 0.0, 1.0],
        });
        let blue = graph.add_node(MaterialNode::Color {
            rgba: [0.0, 0.0, 1.0, 1.0],
        });
        let half = graph.add_node(MaterialNode::Constant { value: 0.5 });
        let blended = graph.add_node(MaterialNode::Lerp {
            a: red,
            b: blue,
            t: half,
        });
        let tint = graph.add_node(MaterialNode::Color {
            rgba: [1.0, 1.0, 0.5, 1.0],
        });
        let albedo = graph.add_node(MaterialNode::Multiply {
            a: blended,
            b: tint,
        });

        let base_r = graph.add_node(MaterialNode::Constant { value: 0.2 });
        let delta_r = graph.add_node(MaterialNode::Constant { value: 0.4 });
        let roughness = graph.add_node(MaterialNode::Add {
            a: base_r,
            b: delta_r,
        });
        let metallic = graph.add_node(MaterialNode::Constant { value: 0.9 });
        let ao = graph.add_node(MaterialNode::Constant { value: 0.75 });

        graph.add_node(MaterialNode::Output {
            albedo: Some(albedo),
            roughness: Some(roughness),
            metallic: Some(metallic),
            ao: Some(ao),
        });

        let out = graph.evaluate().expect("graph evaluation succeeds");
        assert!(approx(out.albedo[0], 0.5, 1e-5));
        assert!(approx(out.albedo[1], 0.0, 1e-5));
        assert!(approx(out.albedo[2], 0.25, 1e-5));
        assert!(approx(out.albedo[3], 1.0, 1e-5));
        assert!(approx(out.roughness, 0.6, 1e-5));
        assert!(approx(out.metallic, 0.9, 1e-5));
        assert!(approx(out.ao, 0.75, 1e-5));
    }

    #[test]
    fn output_uses_defaults_for_unconnected_channels_and_clamps() {
        let mut graph = MaterialGraph::new();
        let high = graph.add_node(MaterialNode::Constant { value: 2.5 });
        graph.add_node(MaterialNode::Output {
            albedo: None,
            roughness: Some(high),
            metallic: None,
            ao: None,
        });

        let out = graph.evaluate().unwrap();
        assert_eq!(out.albedo, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(out.roughness, 1.0);
        assert_eq!(out.metallic, 0.0);
        assert_eq!(out.ao, 1.0);
    }

    #[test]
    fn detects_direct_and_indirect_cycles() {
        let mut graph = MaterialGraph::new();
        let a = graph.add_node(MaterialNode::Constant { value: 0.1 });
        let b = graph.add_node(MaterialNode::Constant { value: 0.2 });
        graph.set_node(a, MaterialNode::Add { a: b, b: a });
        graph.add_node(MaterialNode::Output {
            albedo: Some(a),
            roughness: None,
            metallic: None,
            ao: None,
        });

        assert!(matches!(
            graph.evaluate(),
            Err(MaterialGraphError::CycleDetected(_))
        ));

        let mut indirect = MaterialGraph::new();
        let n0 = indirect.add_node(MaterialNode::Constant { value: 0.0 });
        let n1 = indirect.add_node(MaterialNode::Constant { value: 0.0 });
        let n2 = indirect.add_node(MaterialNode::Constant { value: 1.0 });
        indirect.set_node(n0, MaterialNode::Add { a: n1, b: n2 });
        indirect.set_node(n1, MaterialNode::Multiply { a: n0, b: n2 });
        indirect.add_node(MaterialNode::Output {
            albedo: Some(n0),
            roughness: None,
            metallic: None,
            ao: None,
        });

        assert!(matches!(
            indirect.evaluate(),
            Err(MaterialGraphError::CycleDetected(_))
        ));
    }

    #[test]
    fn handles_missing_output_and_missing_node() {
        let empty = MaterialGraph::new();
        assert_eq!(empty.evaluate(), Err(MaterialGraphError::MissingOutput));

        let mut dangling = MaterialGraph::new();
        dangling.add_node(MaterialNode::Output {
            albedo: Some(99),
            roughness: None,
            metallic: None,
            ao: None,
        });
        assert_eq!(
            dangling.evaluate(),
            Err(MaterialGraphError::MissingNode(99))
        );
    }
}
