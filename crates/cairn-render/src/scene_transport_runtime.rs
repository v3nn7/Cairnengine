//! Opt-in host for local static diffuse transport. It owns a small CPU cache
//! and one fixed-size fragment storage buffer; it does not own pipeline layouts.
//!
//! Use `new` before constructing the forward pipeline. If it returns None,
//! compile the original shader/layout without the extra storage binding.
//! On supported devices include experimental_transport::layout_entry() at
//! group 1 binding 2, and include binding() in that group's entries.
//! Call update() before encoding draws, AFTER resolving imported model caches.
//! A blank header always selects the original sky fallback in the transport WGSL.
use crate::{
    experimental_transport::{self as transport, Grid, Quality, StaticSceneTransport, Sun},
    scene_transport_bridge::{self as bridge, ModelSnapshot},
};
use cairn_scene::Scene;
use glam::{UVec3, Vec3};

const MAX_PROBES: usize = 512;
const PROBES_PER_FRAME: usize = 2;
const INITIAL_STEP: f32 = 2.0;
const MAX_VOLUME_EXTENT: f32 = 1024.0;
const MAX_COORDINATE: f32 = 1_000_000.0;
// Default angular radius of a clear sun; caller supplies the same artist value as direct shadows.
pub(crate) const SUN_RADIUS_RADIANS: f32 = 0.00465;

fn sanitize_sun_radius(radius: f32) -> f32 {
    if radius.is_finite() {
        radius.clamp(0.0, 5.0_f32.to_radians())
    } else {
        SUN_RADIUS_RADIANS
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TransportBakeMode {
    /// At most two records per call; geometry BVH construction and bounded
    /// invalidation upload are outside this ray budget.
    Incremental,
    /// Explicit one-shot headless screenshot path. At most MAX_PROBES records;
    /// never set this automatically for normal interactive frames.
    FullForScreenshot,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TransportUpdate {
    /// A valid geometry snapshot and grid are present. Unbaked/invalid cells
    /// continue falling back to the existing ambient sky shader.
    pub(crate) active: bool,
    pub(crate) remaining: usize,
    pub(crate) total: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct GridSpec {
    origin: Vec3,
    step: f32,
    dimensions: UVec3,
}

impl GridSpec {
    fn choose(scene: &Scene, limit: usize) -> Option<Self> {
        // Exactly one visible, non-rendering marker is supported. Never pick
        // a different volume depending on camera position or scene draw order.
        let mut markers = scene.entities.iter().filter(|e| {
            e.visible
                && !e.has_mesh_renderer
                && e.tag.eq_ignore_ascii_case("IrradianceVolume")
                && scene.is_effectively_visible(e.id)
        });
        let marker = markers.next()?;
        if markers.next().is_some() || limit < 8 {
            return None;
        }
        // Reject malformed parent chains rather than trusting the renderer's
        // bounded traversal on a cyclic graph.
        let mut current = Some(marker.id);
        let mut ancestors = [0u64; 64];
        let mut depth = 0;
        while let Some(id) = current {
            if depth == ancestors.len() || ancestors[..depth].contains(&id) {
                return None;
            }
            ancestors[depth] = id;
            depth += 1;
            let mut entities = scene.entities.iter().filter(|e| e.id == id);
            let e = entities.next()?;
            if entities.next().is_some() {
                return None;
            }
            current = e.parent_id;
        }

        let m = scene.world_matrix(marker.id);
        let center = m.transform_point3(Vec3::ZERO);
        // The marker is a unit cube scaled to full extents; transform its
        // basis into a conservative world AABB, including parent transforms.
        let extent =
            m.x_axis.truncate().abs() + m.y_axis.truncate().abs() + m.z_axis.truncate().abs();
        if !m.is_finite()
            || !center.is_finite()
            || !extent.is_finite()
            || extent.min_element() <= 0.0
            || extent.max_element() > MAX_VOLUME_EXTENT
            || center.abs().max_element() + extent.max_element() > MAX_COORDINATE
        {
            return None;
        }
        // Adapt spacing, not crop coverage. Keep the world-aligned volume
        // centered and at least a half-cell away from its requested extent.
        let mut step = INITIAL_STEP;
        for _ in 0..96 {
            let dimensions = (extent / step).ceil().as_uvec3() + UVec3::splat(2);
            let n = u64::from(dimensions.x) * u64::from(dimensions.y) * u64::from(dimensions.z);
            if n <= limit as u64 {
                let origin = center - 0.5 * (dimensions - UVec3::ONE).as_vec3() * step;
                return Some(Self {
                    origin,
                    step,
                    dimensions,
                });
            }
            step *= 1.10;
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Request {
    grid: GridSpec,
    revision: u64,
    sky: Vec3,
    sun_axis: Vec3,
    sun_irradiance: Vec3,
    sun_radius: f32,
}

struct Active {
    spec: GridSpec,
    cache: StaticSceneTransport,
}

/// Owns a single bounded GPU allocation for its entire life. Inactive state
/// binds a zero header, not stale lighting. We never reallocate a bindable
/// storage buffer when a marker moves, changes bounds, or disappears.
pub(crate) struct SceneTransportRuntime {
    buffer: wgpu::Buffer,
    max_probes: usize,
    active: Option<Active>,
    // Don't repeatedly construct unavailable/over-budget geometry every frame.
    // Retry once a revision, asset epoch, light or marker-derived grid changes.
    rejected: Option<Request>,
}

impl SceneTransportRuntime {
    /// Use new_with_adapter where the Adapter is already available. On a
    /// device-only renderer, require negotiated fragment storage capacity and
    /// restrict to the core native/WebGPU backends (skip downlevel GL/noop).
    pub(crate) fn new(device: &wgpu::Device) -> Option<Self> {
        if !matches!(
            device.adapter_info().backend,
            wgpu::Backend::Vulkan
                | wgpu::Backend::Metal
                | wgpu::Backend::Dx12
                | wgpu::Backend::BrowserWebGpu
        ) {
            return None;
        }
        Self::allocate(device)
    }

    /// The caller can additionally check the adapter's actual downlevel flag.
    pub(crate) fn new_with_adapter(device: &wgpu::Device, adapter: &wgpu::Adapter) -> Option<Self> {
        if !adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::FRAGMENT_STORAGE)
        {
            return None;
        }
        Self::new(device)
    }

    fn allocate(device: &wgpu::Device) -> Option<Self> {
        let limits = device.limits();
        if limits.max_storage_buffers_per_shader_stage < 1
            || limits.max_bind_groups < 2
            || limits.max_bindings_per_bind_group < 3
        {
            return None;
        }
        let max_bytes = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        let max_probes = ((max_bytes.checked_sub(transport::HEADER_BYTES)?
            / transport::PROBE_BYTES)
            .min(MAX_PROBES as u64)) as usize;
        if max_probes < 8 {
            return None;
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cairn local diffuse transport (fixed cap)"),
            size: transport::HEADER_BYTES + transport::PROBE_BYTES * max_probes as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            // wgpu guarantees zero-initialized memory; thus the first draw
            // before update() already sees an invalid/empty header.
            mapped_at_creation: false,
        });
        Some(Self {
            buffer,
            max_probes,
            active: None,
            rejected: None,
        })
    }

    pub(crate) fn binding(&self) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry {
            binding: transport::BINDING,
            resource: self.buffer.as_entire_binding(),
        }
    }

    /// Stable throughout the host's life. Retained for callers tracking their
    /// bind group invalidation; marker changes never require rebinding.
    pub(crate) fn binding_generation(&self) -> u64 {
        0
    }

    fn deactivate(&mut self, queue: &wgpu::Queue) -> TransportUpdate {
        if self.active.take().is_some() {
            queue.write_buffer(&self.buffer, 0, &[0; transport::HEADER_BYTES as usize]);
        }
        TransportUpdate::default()
    }

    /// Advance the budgeted cache and upload dirty records before drawing.
    /// lookup accesses only existing model snapshots, never disk. asset_epoch
    /// should change on cache refresh, including newly available failed imports.
    pub(crate) fn update<'a>(
        &mut self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        asset_epoch: u64,
        sun_radius: f32,
        lookup: impl Fn(&str) -> Option<&'a ModelSnapshot>,
        mode: TransportBakeMode,
    ) -> TransportUpdate {
        let Some(grid) = GridSpec::choose(scene, self.max_probes) else {
            self.rejected = None;
            return self.deactivate(queue);
        };
        // Approximate constant hemispherical sky from the existing linear
        // sky/ambient UI controls. This is replacement diffuse irradiance,
        // not an additional ambient term. The forward shader retains its
        // original ambient fallback outside the region and in unready cells.
        let ambient = Vec3::from_array(scene.ambient_color);
        let sky_color = Vec3::from_array(scene.sky_color);
        let irradiance = Vec3::from_array(scene.sun_color);
        if !ambient.is_finite()
            || ambient.min_element() < 0.0
            || !sky_color.is_finite()
            || sky_color.min_element() < 0.0
            || !irradiance.is_finite()
            || irradiance.min_element() < 0.0
        {
            self.rejected = None;
            return self.deactivate(queue);
        }
        let sky = ambient + sky_color;
        if !sky.is_finite() {
            self.rejected = None;
            return self.deactivate(queue);
        }
        let axis = if irradiance == Vec3::ZERO {
            Vec3::ZERO
        } else {
            let Some(axis) = (-scene.sun_direction).try_normalize() else {
                self.rejected = None;
                return self.deactivate(queue);
            };
            axis
        };
        let sun_radius = sanitize_sun_radius(sun_radius);
        let request = Request {
            grid,
            revision: bridge::geometry_revision(scene, asset_epoch),
            sky,
            sun_axis: axis,
            sun_irradiance: irradiance,
            sun_radius,
        };
        if self.rejected == Some(request) {
            return self.deactivate(queue);
        }
        self.rejected = None;
        // A disabled, black sun has no directional contribution.
        let sun = (irradiance != Vec3::ZERO).then_some(Sun {
            direction: axis,
            irradiance,
            radius: sun_radius,
        });

        if self.active.as_ref().is_none_or(|a| a.spec != grid) {
            // Do not display old data with new geometry, and do not upload
            // anything until a valid CPU grid has been built.
            self.deactivate(queue);
            let max_bytes =
                transport::HEADER_BYTES + transport::PROBE_BYTES * self.max_probes as u64;
            let Ok(cpu_grid) = Grid::new(grid.origin, grid.step, grid.dimensions, max_bytes) else {
                self.rejected = Some(request);
                return TransportUpdate::default();
            };
            let cache = StaticSceneTransport::new(cpu_grid, Quality::Preview);
            self.active = Some(Active { spec: grid, cache });
            // Header with correct positive spacing + cleared whole active
            // range; old buffer suffix is ignored by WGSL dimensions.
            let g = self.active.as_ref().unwrap().cache.grid();
            queue.write_buffer(&self.buffer, 0, g.header_bytes());
            if g.upload(queue, &self.buffer, 0..g.probe_count()).is_err() {
                self.rejected = Some(request);
                return self.deactivate(queue);
            }
        }

        // sync builds actual triangles only on geometry revisions. No geometry
        // (including an empty snapshot) is an opt-out here, not an all-sky bake.
        let active = self.active.as_mut().unwrap();
        if active
            .cache
            .sync(request.revision, request.sky, sun, || {
                let triangles = bridge::world_triangles(scene, &lookup)?;
                (!triangles.is_empty()).then_some(triangles)
            })
            .is_err()
        {
            self.rejected = Some(request);
            return self.deactivate(queue);
        }
        let budget = match mode {
            TransportBakeMode::Incremental => PROBES_PER_FRAME,
            TransportBakeMode::FullForScreenshot => self.max_probes,
        };
        let Ok(dirty) = active.cache.tick(budget) else {
            self.rejected = Some(request);
            return self.deactivate(queue);
        };
        if active
            .cache
            .grid()
            .upload(queue, &self.buffer, dirty)
            .is_err()
        {
            self.rejected = Some(request);
            return self.deactivate(queue);
        }
        TransportUpdate {
            active: true,
            remaining: active.cache.remaining(),
            total: active.cache.grid().probe_count(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_scene::{Entity, MeshKind};

    fn test_scene() -> Scene {
        let mut scene = Scene::default();
        scene.entities.clear();
        scene
    }
    fn marker(id: u64) -> Entity {
        let mut e = Entity::new(
            id,
            "Irradiance region",
            Vec3::new(0.0, 2.0, 0.0),
            MeshKind::Cube,
        );
        e.has_mesh_renderer = false;
        e.tag = "IrradianceVolume".into();
        e.scale = Vec3::new(16.0, 8.0, 18.0);
        e
    }

    #[test]
    fn bounded_grid_covers_marker_and_preserves_center() {
        let mut scene = test_scene();
        scene.entities.push(marker(1));
        let g = GridSpec::choose(&scene, MAX_PROBES).unwrap();
        let d = g.dimensions;
        assert!(d.x * d.y * d.z <= MAX_PROBES as u32);
        let span = (d - UVec3::ONE).as_vec3() * g.step;
        assert!(
            span.cmpge(scene.entities[0].scale + Vec3::splat(g.step * 0.99))
                .all()
        );
        assert!((g.origin + span * 0.5 - scene.entities[0].position).length() < 1e-5);
    }

    #[test]
    fn disabled_multiple_and_invalid_markers_do_not_activate() {
        let mut scene = test_scene();
        assert!(GridSpec::choose(&scene, MAX_PROBES).is_none());
        let mut e = marker(1);
        e.visible = false;
        scene.entities.push(e);
        assert!(GridSpec::choose(&scene, MAX_PROBES).is_none());
        scene.entities[0].visible = true;
        scene.entities.push(marker(2));
        assert!(GridSpec::choose(&scene, MAX_PROBES).is_none());
        scene.entities.pop();
        scene.entities[0].scale.x = f32::NAN;
        assert!(GridSpec::choose(&scene, MAX_PROBES).is_none());
    }
}
