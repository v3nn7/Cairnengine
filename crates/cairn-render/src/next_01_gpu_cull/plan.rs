use std::ops::Range;

use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};

use crate::gpu_culling::{Aabb, Frustum};

pub(super) const WIDTH: u32 = 64;
pub const MAX_INSTANCES: u32 = 262_144;
pub const MAX_DRAWS: u32 = 8_192;

/// One indexed draw in the same order as SceneRenderer's prepared material parts.
/// Bounds are mesh-local. Unknown bounds keep every instance of this part.
#[derive(Clone, Debug)]
pub struct Draw {
    pub instances: Range<u32>,
    pub indices: Range<u32>,
    pub base_vertex: i32,
    pub local_bounds: Option<Aabb>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct View {
    planes: [[f32; 4]; 6],
    draw_count: u32,
    padding: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Batch {
    center: [f32; 3],
    pub first: u32,
    extent: [f32; 3],
    pub count: u32,
    first_index: u32,
    index_count: u32,
    base_vertex: i32,
    first_tile: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Tile {
    draw: u32,
    prefix: u32,
    mask: [u32; 2],
}

const _: () = {
    assert!(size_of::<View>() == 112);
    assert!(size_of::<Batch>() == 48);
    assert!(size_of::<Tile>() == 16);
};

/// Reused staging. The first instance of each batch needs one tile, then
/// every additional tile consumes at least WIDTH more instances.
pub(super) struct Plan {
    max_instances: u32,
    max_draws: u32,
    pub batches: Vec<Batch>,
    pub tiles: Vec<Tile>,
}

impl Plan {
    pub fn new(max_instances: u32, max_draws: u32) -> Result<Self> {
        ensure!(
            (1..=MAX_INSTANCES).contains(&max_instances),
            "invalid instance capacity"
        );
        ensure!(
            (1..=MAX_DRAWS).contains(&max_draws),
            "invalid draw capacity"
        );
        let max_draws = max_draws.min(max_instances);
        let max_tiles = max_draws + (max_instances - max_draws) / WIDTH;
        Ok(Self {
            max_instances,
            max_draws,
            batches: Vec::with_capacity(max_draws as usize),
            tiles: Vec::with_capacity(max_tiles as usize),
        })
    }

    pub fn prepare(
        &mut self,
        frustum: &Frustum,
        instance_count: usize,
        draws: impl IntoIterator<Item = Draw>,
    ) -> Result<View> {
        self.batches.clear();
        self.tiles.clear();
        ensure!(
            instance_count <= self.max_instances as usize,
            "instance budget exceeded"
        );
        let planes = frustum.planes.map(|p| p.normal.extend(p.d).to_array());
        ensure!(
            planes.iter().flatten().all(|x| x.is_finite()),
            "invalid frustum"
        );

        let mut next = 0;
        for draw in draws {
            let id = self.batches.len() as u32;
            ensure!(id < self.max_draws, "draw budget exceeded");
            ensure!(
                draw.instances.start == next
                    && !draw.instances.is_empty()
                    && draw.instances.end <= instance_count as u32
                    && !draw.indices.is_empty(),
                "invalid instance or index range for draw {id}"
            );

            let (center, extent) = match draw.local_bounds {
                Some(b) if b.center.is_finite() && b.extents.is_finite() => {
                    (b.center.to_array(), b.extents.abs().to_array())
                }
                _ => ([0.0; 3], [-1.0; 3]),
            };
            let count = draw.instances.end - next;
            self.batches.push(Batch {
                center,
                first: next,
                extent,
                count,
                first_index: draw.indices.start,
                index_count: draw.indices.end - draw.indices.start,
                base_vertex: draw.base_vertex,
                first_tile: self.tiles.len() as u32,
            });
            self.tiles.resize(
                self.tiles.len() + count.div_ceil(WIDTH) as usize,
                Tile {
                    draw: id,
                    ..Tile::zeroed()
                },
            );
            next = draw.instances.end;
        }
        ensure!(next == instance_count as u32, "incomplete instance ranges");
        Ok(View {
            planes,
            draw_count: self.batches.len() as u32,
            padding: [0; 3],
        })
    }
}
