use super::{Category, DebugOverlay};
use cairn_dynamics::nav_mesh_bake::{BakedNavMesh, NavPortal, PortalEdge, RegionId};
use cairn_render::debug_draw::DebugDrawBatch;
use glam::{Vec2, Vec3, Vec4};

fn at_height(xz: Vec2, y: f32) -> Vec3 {
    Vec3::new(xz.x, y, xz.y)
}

impl DebugOverlay {
    /// Exposed edges (including holes) and unique openings, in the baker's XZ plane.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Navigation overlay awaits live navmesh source integration"
        )
    )]
    pub fn navmesh(&mut self, mesh: &BakedNavMesh, y: f32) {
        let boundaries = self.layers.enabled(Category::NavBoundary);
        let openings = self.layers.enabled(Category::NavPortal);
        if !boundaries && !openings {
            return;
        }
        let config = mesh.config();
        if !y.is_finite() || !config.origin.is_finite() || config.validate().is_err() {
            self.stats.invalid_shapes += 1;
            return;
        }
        for region in mesh.regions() {
            let portals = mesh.portals_from(region.id);
            if boundaries {
                if !self.room(if portals.is_empty() { 4 } else { 1 }) {
                    break;
                }
                // The baker visits each edge in increasing tangent order. Keep
                // one cursor per edge, so no sort or per-cell buffer is needed.
                self.emit(Category::NavBoundary, 0, |batch, color| {
                    use PortalEdge::*;
                    let lo = region.world_min(config);
                    let hi = region.world_max(config);
                    if !lo.is_finite() || !hi.is_finite() || !lo.cmplt(hi).all() {
                        return false;
                    }
                    if portals.is_empty() {
                        return batch.polyline(
                            &[
                                at_height(lo, y),
                                Vec3::new(hi.x, y, lo.y),
                                at_height(hi, y),
                                Vec3::new(lo.x, y, hi.y),
                            ],
                            true,
                            color,
                        );
                    }
                    for (edge, boundary, start, end) in [
                        (NegX, lo.x, region.min_z, region.max_z),
                        (PosX, hi.x, region.min_z, region.max_z),
                        (NegZ, lo.y, region.min_x, region.max_x),
                        (PosZ, hi.y, region.min_x, region.max_x),
                    ] {
                        let point = |i: i32| {
                            let d = i as f32 * config.cell_size;
                            match edge {
                                NegX | PosX => Vec3::new(boundary, y, config.origin.y + d),
                                NegZ | PosZ => Vec3::new(config.origin.x + d, y, boundary),
                            }
                        };
                        let mut cursor = start;
                        for p in portals.iter().filter(|p| p.edge == edge) {
                            if p.span_start < cursor
                                || p.span_end <= p.span_start
                                || p.span_end > end
                            {
                                return false;
                            }
                            if cursor < p.span_start
                                && !batch.line(point(cursor), point(p.span_start), color)
                            {
                                return false;
                            }
                            cursor = p.span_end;
                        }
                        if cursor < end && !batch.line(point(cursor), point(end), color) {
                            return false;
                        }
                    }
                    true
                });
            }
            if openings {
                // Each opening appears twice as a directed pair.
                for p in portals.iter().filter(|p| p.from < p.to) {
                    if !self.room(1) {
                        return;
                    }
                    self.emit(Category::NavPortal, 1, |batch, color| {
                        portal(batch, p, y, color)
                    });
                }
            }
        }
    }

    /// Draw a route returned by BakedNavMesh::find_region_path. Connect centers
    /// through each portal, so the preview cannot cut across a blocked corner.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Navigation overlay awaits live route source integration"
        )
    )]
    pub fn nav_path(&mut self, mesh: &BakedNavMesh, ids: &[RegionId], y: f32) {
        if ids.len() < 2 {
            return;
        }
        self.emit(
            Category::NavPath,
            (ids.len() - 1).saturating_mul(2),
            |batch, color| {
                ids.windows(2).all(|pair| {
                    let (Some(a), Some(b)) = (mesh.region(pair[0]), mesh.region(pair[1])) else {
                        return false;
                    };
                    let Some(p) = mesh.portals_from(a.id).iter().find(|p| p.to == b.id) else {
                        return false;
                    };
                    let via = at_height(p.midpoint, y);
                    batch.line(at_height(a.world_center(mesh.config()), y), via, color)
                        && batch.line(via, at_height(b.world_center(mesh.config()), y), color)
                })
            },
        );
    }
}

fn portal(batch: &mut DebugDrawBatch, p: &NavPortal, y: f32, color: Vec4) -> bool {
    let tangent = match p.edge {
        PortalEdge::PosX | PortalEdge::NegX => Vec3::Z,
        PortalEdge::PosZ | PortalEdge::NegZ => Vec3::X,
    };
    let center = at_height(p.midpoint, y);
    let delta = tangent * (0.5 * p.width);
    p.width > 0.0 && batch.line(center - delta, center + delta, color)
}
