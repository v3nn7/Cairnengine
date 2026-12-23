//! Checked lowering for the scene graph. The scene evaluator remains authoritative on CPU.
use super::{Input, PortType};
use anyhow::{Result, ensure};
use cairn_scene::{
    MaterialGraph, MaterialGraphError, MaterialNode as Node, NodeId, PbrMaterialOutput,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

// Keep the scene evaluator's recursion and the work per interactive edit bounded.
pub(super) const MAX_NODES: usize = 96;
const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy, Debug)]
pub(super) struct Sample {
    pub kind: PortType,
    pub value: [f32; 4],
    pub depth: usize,
}

#[derive(Debug)]
pub struct Compiled {
    pub(super) samples: BTreeMap<NodeId, Sample>,
    pub(super) active: Vec<NodeId>,
    preview: PbrMaterialOutput,
    wgsl: String,
}

impl Compiled {
    pub fn preview(&self) -> PbrMaterialOutput {
        self.preview
    }

    pub fn wgsl(&self) -> &str {
        &self.wgsl
    }

    /// The terminal surface has no output socket.
    pub fn output_type(&self, id: NodeId) -> Option<PortType> {
        self.samples.get(&id).map(|s| s.kind)
    }
}

#[derive(Default)]
struct Plan {
    visiting: BTreeSet<NodeId>,
    samples: BTreeMap<NodeId, Sample>,
    order: Vec<NodeId>,
}

impl Plan {
    fn visit(&mut self, graph: &MaterialGraph, id: NodeId) -> Result<Sample> {
        if let Some(sample) = self.samples.get(&id) {
            return Ok(*sample);
        }
        ensure!(
            self.visiting.insert(id),
            MaterialGraphError::CycleDetected(id)
        );
        ensure!(
            self.visiting.len() <= MAX_DEPTH,
            "Graph exceeds {MAX_DEPTH} levels at #{id}"
        );
        let node = graph.node(id).ok_or(MaterialGraphError::MissingNode(id))?;
        ensure!(
            !matches!(node, Node::Output { .. }),
            "PBR output #{id} cannot be a source"
        );
        let mut kind = match node {
            Node::Color { .. } => PortType::Rgba,
            _ => PortType::Scalar,
        };
        let mut depth = 1;
        for &port in Input::of(node) {
            let src = port.source(node).expect("arithmetic sockets are required");
            let input = self.visit(graph, src)?;
            port.check(id, src, input.kind)?;
            if input.kind == PortType::Rgba {
                kind = PortType::Rgba;
            }
            depth = depth.max(input.depth + 1);
        }
        // Reusing a cached subtree may exceed the depth bound even with a short DFS stack.
        ensure!(
            depth <= MAX_DEPTH,
            "Graph exceeds {MAX_DEPTH} levels at #{id}"
        );
        let value = graph.evaluate_node(id)?;
        ensure!(
            value.iter().all(|x| x.is_finite()),
            "Non-finite result at #{id}"
        );
        let sample = Sample { kind, value, depth };
        self.samples.insert(id, sample);
        self.order.push(id);
        self.visiting.remove(&id);
        Ok(sample)
    }
}

/// Compile only the active output and its ancestors, as in MaterialGraph::evaluate.
pub fn compile(graph: &MaterialGraph) -> Result<Compiled> {
    compile_with(graph, std::iter::empty())
}

/// Detached editor nodes must also be valid. Never emit them into the runtime shader.
pub(super) fn compile_with(
    graph: &MaterialGraph,
    detached: impl IntoIterator<Item = NodeId>,
) -> Result<Compiled> {
    ensure!(
        graph.node_count() <= MAX_NODES,
        "Graph limit is {MAX_NODES} nodes"
    );
    let sink = graph
        .output_node()
        .ok_or(MaterialGraphError::MissingOutput)?;
    let output = graph
        .node(sink)
        .ok_or(MaterialGraphError::MissingNode(sink))?;
    ensure!(
        matches!(output, Node::Output { .. }),
        MaterialGraphError::MissingOutput
    );
    let mut plan = Plan::default();
    for &port in Input::of(output) {
        if let Some(src) = port.source(output) {
            port.check(sink, src, plan.visit(graph, src)?.kind)?;
        }
    }
    let active = std::mem::take(&mut plan.order);
    for id in detached {
        if id != sink {
            plan.visit(graph, id)?;
        }
    }
    let preview = graph.evaluate()?;
    let wgsl = emit(graph, &active, &plan.samples, output);
    cairn_render::validate_wgsl_source(&wgsl, "Cairn material graph")?;
    Ok(Compiled {
        samples: plan.samples,
        active,
        preview,
        wgsl,
    })
}

// Only finite f32 and u32 data enter the fixed WGSL grammar. No labels, paths,
// user text, declarations of resources or editable source fragments are accepted.
fn scalar(x: f32) -> String {
    format!("{x:e}f")
}

fn rgba(v: [f32; 4]) -> String {
    format!("vec4<f32>({})", v.map(scalar).join(", "))
}

fn emit(
    graph: &MaterialGraph,
    order: &[NodeId],
    samples: &BTreeMap<NodeId, Sample>,
    output: &Node,
) -> String {
    let mut source = String::from(include_str!("surface.wgsl"));
    source.push_str("\nfn cairn_graph_eval() -> CairnGraphSurface {\n");
    // MaterialGraph broadcasts scalars into all four lanes for mixed arithmetic.
    for &id in order {
        let operand = |src| {
            if samples[&id].kind == PortType::Rgba && samples[&src].kind == PortType::Scalar {
                format!("vec4<f32>(n{src})")
            } else {
                format!("n{src}")
            }
        };
        let expr = match *graph.node(id).expect("checked graph node") {
            Node::Constant { value } => scalar(value),
            Node::Color { rgba: color } => rgba(color),
            Node::Add { a, b } => format!("{} + {}", operand(a), operand(b)),
            Node::Multiply { a, b } => format!("{} * {}", operand(a), operand(b)),
            Node::Lerp { a, b, t } => {
                let (a, b) = (operand(a), operand(b));
                format!("{a} + ({b} - {a}) * clamp(n{t}, 0.0, 1.0)")
            }
            Node::Output { .. } => unreachable!("the output is not a value"),
        };
        writeln!(source, "    let n{id} = {expr};").unwrap();
    }
    let defaults = PbrMaterialOutput::default();
    let channel = |port: Input, fallback| {
        port.source(output)
            .map_or_else(|| scalar(fallback), |id| format!("clamp(n{id}, 0.0, 1.0)"))
    };
    let albedo = Input::Albedo.source(output).map_or_else(
        || rgba(defaults.albedo),
        |id| format!("clamp(n{id}, vec4<f32>(0.0), vec4<f32>(1.0))"),
    );
    writeln!(
        source,
        "    return CairnGraphSurface(\n        {albedo},\n        {},\n        {},\n        {}\n    );\n}}",
        channel(Input::Roughness, defaults.roughness),
        channel(Input::Metallic, defaults.metallic),
        channel(Input::Ao, defaults.ao),
    ).unwrap();
    source
}
