//! Declarative frame `RenderGraph` with automatic topological pass scheduling and cycle detection.

use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceId(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PassId(pub usize);

#[derive(Debug, Clone)]
pub struct RenderPassNode {
    pub id: PassId,
    pub name: String,
    pub reads: Vec<ResourceId>,
    pub writes: Vec<ResourceId>,
}

/// Lightweight frame render graph resolving pass execution order from read/write dependencies.
#[derive(Debug, Default)]
pub struct RenderGraph {
    resources: Vec<String>,
    passes: Vec<RenderPassNode>,
}

impl RenderGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_resource(&mut self, name: impl Into<String>) -> ResourceId {
        let id = ResourceId(self.resources.len());
        self.resources.push(name.into());
        id
    }

    pub fn add_pass(
        &mut self,
        name: impl Into<String>,
        reads: Vec<ResourceId>,
        writes: Vec<ResourceId>,
    ) -> PassId {
        let id = PassId(self.passes.len());
        self.passes.push(RenderPassNode {
            id,
            name: name.into(),
            reads,
            writes,
        });
        id
    }

    pub fn pass(&self, id: PassId) -> Option<&RenderPassNode> {
        self.passes.get(id.0)
    }

    pub fn resource_name(&self, id: ResourceId) -> Option<&str> {
        self.resources.get(id.0).map(|s| s.as_str())
    }

    /// Computes a deterministic topological execution order using producer -> consumer edges.
    /// Returns an error if a dependency cycle is detected.
    pub fn compile(&self) -> Result<Vec<PassId>, String> {
        let n = self.passes.len();
        let mut last_writer: BTreeMap<ResourceId, usize> = BTreeMap::new();
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut indegree: Vec<usize> = vec![0; n];

        for (idx, pass) in self.passes.iter().enumerate() {
            for &res in &pass.reads {
                if let Some(&writer_idx) = last_writer.get(&res)
                    && writer_idx != idx
                {
                    adj[writer_idx].push(idx);
                    indegree[idx] += 1;
                }
            }
            for &res in &pass.writes {
                last_writer.insert(res, idx);
            }
        }

        let mut queue: VecDeque<usize> = VecDeque::new();
        for (i, &deg) in indegree.iter().enumerate() {
            if deg == 0 {
                queue.push_back(i);
            }
        }

        let mut order = Vec::with_capacity(n);
        while let Some(u) = queue.pop_front() {
            order.push(PassId(u));
            for &v in &adj[u] {
                indegree[v] -= 1;
                if indegree[v] == 0 {
                    queue.push_back(v);
                }
            }
        }

        if order.len() != n {
            return Err("RenderGraph contains a dependency cycle".to_string());
        }
        Ok(order)
    }

    pub fn clear(&mut self) {
        self.resources.clear();
        self.passes.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_graph_orders_shadow_scene_and_ui_passes() {
        let mut rg = RenderGraph::new();
        let shadow_map = rg.add_resource("shadow_map");
        let color = rg.add_resource("hdr_color");
        let depth = rg.add_resource("depth");
        let final_out = rg.add_resource("swapchain");

        let p_shadow = rg.add_pass("ShadowPass", vec![], vec![shadow_map]);
        let p_sky = rg.add_pass("SkyPass", vec![], vec![color, depth]);
        let p_scene = rg.add_pass("ScenePass", vec![shadow_map, depth], vec![color]);
        let p_ui = rg.add_pass("EguiPass", vec![color], vec![final_out]);

        let order = rg.compile().unwrap();
        assert_eq!(order.len(), 4);
        let pos = |p: PassId| order.iter().position(|&x| x == p).unwrap();
        assert!(pos(p_shadow) < pos(p_scene));
        assert!(pos(p_sky) < pos(p_scene));
        assert!(pos(p_scene) < pos(p_ui));
    }
}
