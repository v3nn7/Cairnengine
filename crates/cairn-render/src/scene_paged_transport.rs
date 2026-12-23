//! Bounded camera-relative diffuse probe pages beside the original fixed-volume path.
use crate::{
    experimental_transport as tr,
    next_06_probe_stream::{Config, ProbeStream},
    scene_transport_bridge as bridge,
};
use cairn_scene::{Scene, world_streaming::WorldStreaming};
use glam::Vec3;
type Sky = Box<dyn Fn(Vec3) -> Vec3 + Send + Sync>;
pub(crate) struct Paged {
    stream: ProbeStream,
    world: WorldStreaming,
    buffer: wgpu::Buffer,
    revision: u64,
    key: Option<(u64, Vec3, Vec3, Vec3, f32)>,
    scene: Option<(tr::TriangleScene<Sky>, tr::Baker)>,
}
impl Paged {
    pub fn new(d: &wgpu::Device) -> Option<Self> {
        let l = d.limits();
        if l.max_storage_buffers_per_shader_stage < 2 || l.max_bindings_per_bind_group < 14 {
            return None;
        }
        let world = WorldStreaming::new(12., 1);
        let cap = l.max_buffer_size.min(l.max_storage_buffer_binding_size);
        let mut stream = ProbeStream::new(
            Config {
                radius: 1,
                side: 5,
                layers: 4,
                first_y: -1.5,
                warm_pages: 3,
            },
            &world,
            cap,
        )
        .ok()?;
        let buffer = stream.create_buffer(d).ok()?;
        Some(Self {
            stream,
            world,
            buffer,
            revision: 0,
            key: None,
            scene: None,
        })
    }
    pub fn layout(&self) -> wgpu::BindGroupLayoutEntry {
        let mut l = self.stream.layout_entry();
        l.binding = 13;
        l
    }
    pub fn entry(&self) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry {
            binding: 13,
            resource: self.buffer.as_entire_binding(),
        }
    }
    pub fn shader(&self, source: String) -> String {
        let extension = self
            .stream
            .wgsl()
            .expect("valid page addressing WGSL")
            .replace("@binding(2)", "@binding(13)")
            .replace("Transport", "PagedTransport")
            .replace("transport_", "paged_transport_")
            .replace("stream_", "paged_stream_");
        let old = "let solved = transport_diffuse(in.world_pos, geo_n, n, fallback) * mat_ao * contact_ao;";
        assert_eq!(source.matches(old).count(), 1, "paged diffuse route anchor");
        let mut s=source.replace(old,"var irradiance:vec3f;\n        if camera.sky_color.w < 0.0 { irradiance=paged_transport_diffuse(in.world_pos,geo_n,n,fallback); } else { irradiance=transport_diffuse(in.world_pos,geo_n,n,fallback); }\n        let solved=irradiance*mat_ao*contact_ao;").replace("if (camera.sky_color.w > 0.0)","if (camera.sky_color.w != 0.0)").replace("clamp(camera.sky_color.w, 0.0, 1.0)","clamp(abs(camera.sky_color.w),0.0,1.0)");
        s.push('\n');
        s.push_str(&extension);
        s
    }
    pub fn progress(&self) -> crate::next_06_probe_stream::Progress {
        self.stream.progress()
    }
    pub fn update<'a>(
        &mut self,
        q: &wgpu::Queue,
        s: &Scene,
        eye: Vec3,
        epoch: u64,
        rad: f32,
        lookup: impl Fn(&str) -> Option<&'a bridge::ModelSnapshot>,
        offline: bool,
    ) -> bool {
        if !eye.is_finite() || eye.abs().max_element() > 1_000_000. {
            return false;
        }
        let sky = Vec3::from_array(s.ambient_color) + Vec3::from_array(s.sky_color);
        let sun = Vec3::from_array(s.sun_color);
        let axis = (-s.sun_direction).normalize_or_zero();
        if !sky.is_finite()
            || sky.min_element() < 0.
            || !sun.is_finite()
            || sun.min_element() < 0.
            || !rad.is_finite()
        {
            return false;
        }
        let key = (bridge::geometry_revision(s, epoch), sky, sun, axis, rad);
        if self.key != Some(key) {
            self.key = Some(key);
            self.revision = self.revision.wrapping_add(1);
            self.scene = None;
            if let Some(tris) = bridge::world_triangles(s, &lookup).filter(|t| !t.is_empty()) {
                let light = (sun != Vec3::ZERO).then_some(tr::Sun {
                    direction: axis,
                    irradiance: sun,
                    radius: rad,
                });
                if let Some(b) = tr::Baker::new(tr::Quality::Preview, light) {
                    let sky: Sky = Box::new(move |_| sky);
                    self.scene = Some((tr::TriangleScene::new(tris, sky), b));
                }
            }
        }
        let Some((geometry, baker)) = &self.scene else {
            return false;
        };
        self.world.update(eye);
        if self
            .stream
            .sync(&self.world, self.revision, |_| Some(self.revision))
            .is_err()
        {
            return false;
        }
        let n = if offline { 900 } else { 2 };
        self.stream.bake(n, baker, geometry).is_ok()
            && self
                .stream
                .upload(q, &self.buffer, n as u64 * tr::PROBE_BYTES)
                .is_ok()
            && self.stream.progress().published > 0
    }
}
