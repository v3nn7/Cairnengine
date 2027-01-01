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
    experimental_transport::{self as transport, Grid, Lamp, Quality, StaticSceneTransport, Sun},
    scene_transport_bridge::{self as bridge, ModelSnapshot},
};
use cairn_scene::{LightKind, Scene};
use glam::{UVec3, Vec3};

const MAX_PROBES: usize = 4096;
const PROBES_PER_FRAME: usize = 4 * transport::BAKE_THREADS;
/// Bounces after the first one. Three more leave about a tenth of the light in a bright room.
const MORE_BOUNCES: usize = 3;
const DEFAULT_STEP: f32 = 2.0;
/// Average radiance of the clear sky per unit of sun color, as drawn by `atmosphere.wgsl`.
const SCATTERED_SUN: Vec3 = Vec3::new(0.018, 0.032, 0.061);
const MIN_STEP: f32 = 1.0;

fn preferred_step(value: f32) -> Option<f32> {
    value
        .is_finite()
        .then(|| value.clamp(MIN_STEP, DEFAULT_STEP))
}
/// Brightest lamps whose bounced light is traced.
const MAX_LAMPS: usize = 16;

/// All visible point and spot lights with usable values.
fn lamps(scene: &Scene) -> Vec<Lamp> {
    let mut lamps: Vec<Lamp> = scene
        .entities
        .iter()
        .filter_map(|e| {
            let light = e.light.as_ref()?;
            if light.kind == LightKind::Directional || !scene.is_effectively_visible(e.id) {
                return None;
            }
            let lamp = Lamp {
                position: scene.world_position(e.id),
                power: Vec3::from_array(light.color).max(Vec3::ZERO) * light.intensity.max(0.0),
                range: light.range.max(0.1),
                axis: (light.kind == LightKind::Spot).then(|| {
                    scene
                        .world_matrix(e.id)
                        .transform_vector3(Vec3::NEG_Z)
                        .normalize_or(Vec3::NEG_Y)
                }),
            };
            let usable =
                lamp.position.is_finite() && lamp.power.is_finite() && lamp.range.is_finite();
            (usable && lamp.power != Vec3::ZERO).then_some(lamp)
        })
        .collect();
    lamps.sort_by(|a, b| b.power.element_sum().total_cmp(&a.power.element_sum()));
    lamps.truncate(MAX_LAMPS);
    lamps
}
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
    /// At most PROBES_PER_FRAME records per call; geometry BVH construction and bounded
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
    fn choose(scene: &Scene, limit: usize, preferred: f32) -> Option<Self> {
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
        let mut step = preferred_step(preferred)?;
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
    preferred_step: f32,
    sky_diffuse_bounce: bool,
    active: Option<Active>,
    // Don't repeatedly construct unavailable/over-budget geometry every frame.
    // Retry once a revision, asset epoch, light or marker-derived grid changes.
    rejected: Option<Request>,
}

impl SceneTransportRuntime {
    /// Require negotiated fragment storage capacity and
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
            preferred_step: DEFAULT_STEP,
            sky_diffuse_bounce: false,
            active: None,
            rejected: None,
        })
    }

    /// Prefer a smaller grid cell where the existing fixed storage budget permits.
    /// Geometry/lighting otherwise uses exactly the same transport and samples.
    pub(crate) fn set_probe_spacing(&mut self, value: f32) {
        if let Some(step) = preferred_step(value) {
            self.preferred_step = step;
        }
    }

    /// Explicit first-hit diffuse sky reflection; not enabled by default.
    pub(crate) fn set_sky_diffuse_bounce(&mut self, enabled: bool) {
        if self.sky_diffuse_bounce != enabled {
            self.sky_diffuse_bounce = enabled;
            self.rejected = None;
            if let Some(active) = &mut self.active {
                active.cache.set_sky_diffuse_bounce(enabled);
            }
        }
    }

    pub(crate) fn binding(&self) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry {
            binding: transport::BINDING,
            resource: self.buffer.as_entire_binding(),
        }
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
        queue: &wgpu::Queue,
        scene: &Scene,
        asset_epoch: u64,
        sun_radius: f32,
        lookup: impl Fn(&str) -> Option<&'a ModelSnapshot>,
        mode: TransportBakeMode,
    ) -> TransportUpdate {
        let Some(grid) = GridSpec::choose(scene, self.max_probes, self.preferred_step) else {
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
        // The visible sky also glows with scattered sunlight, so it has to light the scene, too.
        let sky = ambient + sky_color + irradiance * SCATTERED_SUN;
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
            let mut cache =
                StaticSceneTransport::new(cpu_grid, Quality::Preview).with_bounces(MORE_BOUNCES);
            cache.set_sky_diffuse_bounce(self.sky_diffuse_bounce);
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
        active.cache.set_lamps(lamps(scene));
        let budget = match mode {
            TransportBakeMode::Incremental => PROBES_PER_FRAME,
            TransportBakeMode::FullForScreenshot => self.max_probes,
        };
        let mut result = active.cache.tick(budget);
        // A still needs all bounces at once. Every sweep then covers the whole grid.
        while mode == TransportBakeMode::FullForScreenshot
            && result.is_ok()
            && active.cache.remaining() > 0
        {
            result = active.cache.tick(budget);
        }
        let Ok(dirty) = result else {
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
        let g = GridSpec::choose(&scene, MAX_PROBES, DEFAULT_STEP).unwrap();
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
    fn fine_volume_is_denser_without_exceeding_storage_budget() {
        let mut scene = test_scene();
        let mut e = marker(1);
        e.scale = Vec3::new(6.0, 4.0, 6.0);
        scene.entities.push(e);
        let normal = GridSpec::choose(&scene, MAX_PROBES, DEFAULT_STEP).unwrap();
        let fine = GridSpec::choose(&scene, MAX_PROBES, MIN_STEP).unwrap();
        assert_eq!(normal.step, 2.0);
        assert_eq!(normal.dimensions, UVec3::new(5, 4, 5));
        assert_eq!(fine.step, 1.0);
        assert_eq!(fine.dimensions, UVec3::new(8, 6, 8));
        // Fine changes density, not the marker center or transport allocation.
        let center = |g: GridSpec| g.origin + 0.5 * (g.dimensions - UVec3::ONE).as_vec3() * g.step;
        assert!((center(normal) - center(fine)).length() < 1e-6);
        assert!(GridSpec::choose(&scene, 8, MIN_STEP).is_none());
        for cap in [27, 32, 100, MAX_PROBES] {
            let g = GridSpec::choose(&scene, cap, MIN_STEP).unwrap();
            assert!(g.dimensions.x * g.dimensions.y * g.dimensions.z <= cap as u32);
            assert!((center(g) - scene.entities[0].position).length() < 1e-5);
        }
        assert_eq!(preferred_step(10.0), Some(DEFAULT_STEP));
        assert_eq!(preferred_step(-10.0), Some(MIN_STEP));
        assert_eq!(preferred_step(f32::NAN), None);
    }

    #[test]
    fn disabled_multiple_and_invalid_markers_do_not_activate() {
        let mut scene = test_scene();
        assert!(GridSpec::choose(&scene, MAX_PROBES, DEFAULT_STEP).is_none());
        let mut e = marker(1);
        e.visible = false;
        scene.entities.push(e);
        assert!(GridSpec::choose(&scene, MAX_PROBES, DEFAULT_STEP).is_none());
        scene.entities[0].visible = true;
        scene.entities.push(marker(2));
        assert!(GridSpec::choose(&scene, MAX_PROBES, DEFAULT_STEP).is_none());
        scene.entities.pop();
        scene.entities[0].scale.x = f32::NAN;
        assert!(GridSpec::choose(&scene, MAX_PROBES, DEFAULT_STEP).is_none());
    }
}
