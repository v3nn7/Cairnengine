//! Optional compute backend. No device or renderer dependency in cairn-scene.
use super::{LayerStack, Transform};
use anyhow::{Context, Result};

pub const COMPOSE_WGSL: &str = include_str!("compose.wgsl");

/// Upload the two slices as tightly packed storage buffers. Each row is a vec4.
/// `locals` is also the output buffer. Each invocation owns exactly one node.
#[derive(Default)]
pub struct GpuLayers {
    /// Binding 0, read/write. Translation, quaternion XYZW, scale (48 B/node).
    pub locals: Vec<[[f32; 4]; 3]>,
    /// Binding 1, read only. Layer-major TRS + (wT, wR, wS, additive) (64 B/op).
    pub operations: Vec<[[f32; 4]; 4]>,
}

fn pack(tr: Transform) -> [[f32; 4]; 3] {
    [
        tr.translation.extend(0.).to_array(),
        tr.rotation.to_array(),
        tr.scale.extend(0.).to_array(),
    ]
}

impl GpuLayers {
    /// Start from rest just like LayerStack::compose_locals. Skip dispatch when
    /// operations is empty. A failed preparation invalidates both buffers.
    pub fn prepare(&mut self, stack: &LayerStack<'_>) -> Result<()> {
        self.locals.clear();
        self.operations.clear();
        let nodes = &stack.rig.nodes;
        let count = nodes
            .len()
            .checked_mul(stack.layers.len())
            .context("layer buffer overflow")?;
        self.operations.try_reserve(count)?;
        for (slot, layer) in stack.layers.iter().enumerate() {
            for (i, node) in nodes.iter().enumerate() {
                let op = match layer.operation(i, node.rest) {
                    Ok(op) => op,
                    Err(error) => {
                        self.operations.clear();
                        return Err(error.context(format!("layer {slot} on node {}", node.id)));
                    }
                };
                self.operations.push(match op {
                    None => [[0.; 4]; 4],
                    Some(op) => {
                        let [t, r, s] = pack(op.value);
                        let w = op.weights.extend(if op.additive { 1. } else { 0. });
                        [t, r, s, w.to_array()]
                    }
                });
            }
        }
        self.locals.extend(nodes.iter().map(|n| pack(n.rest)));
        Ok(())
    }
}
