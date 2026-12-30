//! Extra forward lights. Each 2 KiB page stores 32 emitters, 127 axis masks and a list pointer.
//! The existing four camera slots retain their shadow / volumetric indices.
mod cell;
use bytemuck::{Pod, Zeroable};
use cairn_scene::{LightKind, Scene};
use glam::{Mat4, Vec3, Vec4};

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Page {
    lights: [[[f32; 4]; 3]; 32],
    masks: [u32; 128],
}
const BYTES: u64 = std::mem::size_of::<Page>() as u64;
// Binding 13 belongs to streamed diffuse probes.
const SLOT: u32 = 14;

// A light's screen bounds are rectangular. Intersecting its separate X
// and Y bits recovers that rectangle exactly, leaving space for depth
// without changing the GPU page stride or the maximum number of lights.
const X: usize = 16;
const Y: usize = 8;
const Z: usize = 127 - X - Y;

// Positive f32 exponents and the top three fraction bits give eight
// intervals per octave. Clamp the tails into the first and last bins.
// Keep the bit extraction in sync with tiled_lights.wgsl.
fn depth_bin(w: f32) -> usize {
    ((w.clamp(0.25, 1792.).to_bits() >> 20) - 1000) as usize
}

// A tile boundary is a world-space plane even for a perspective or
// off-axis camera. Test the actual light volume against those planes,
// including lights which cross the eye or the near plane.
#[derive(Clone, Copy)]
struct LightVolume {
    p: Vec3,
    r: f32,
    // Zero for an isotropic light or a degenerate spotlight transform.
    axis: Vec3,
}
impl LightVolume {
    // Support of a spherical sector in direction n, including its apex.
    // Slightly widen the shader's 35-degree outer cone for roundoff.
    fn reach(self, n: Vec3) -> f32 {
        const COS: f32 = 0.819;
        const SIN: f32 = 0.574;
        let length = n.length();
        let along = self.axis.dot(n);
        if self.axis == Vec3::ZERO || along >= COS * length {
            self.r * length
        } else {
            self.r * (COS * along + SIN * self.axis.cross(n).length()).max(0.)
        }
    }

    // Bound projection error before subtracting clip rows. Combining
    // them first can cancel large translation terms for off-axis cameras.
    fn guard(self, row: Vec4) -> f32 {
        let magnitude = row.abs().dot(self.p.abs().extend(1.)) + self.r * row.truncate().length();
        0.001 + magnitude * (32. * f32::EPSILON)
    }

    fn interval(self, plane: Vec4, guard: f32) -> (f32, f32) {
        let center = plane.dot(self.p.extend(1.));
        let n = plane.truncate();
        if !guard.is_finite() || !center.is_finite() {
            return (f32::NEG_INFINITY, f32::INFINITY);
        }
        (
            center - self.reach(-n) - guard,
            center + self.reach(n) + guard,
        )
    }

    fn depth_bins(self, row: Vec4) -> std::ops::RangeInclusive<usize> {
        let (lo, hi) = self.interval(row, self.guard(row));
        depth_bin(lo)..=depth_bin(hi)
    }

    fn span(self, row: Vec4, w: Vec4, bins: usize) -> Option<(usize, usize)> {
        let mut start = 0;
        // |k| <= 1. Include the shader's 1e-4 minimum W as well.
        let guard = self.guard(row) + self.guard(w);
        for i in 0..=bins {
            let k = 2. * i as f32 / bins as f32 - 1.;
            let (lo, hi) = self.interval(row - k * w, guard);
            if hi < 0. {
                return (start < i).then_some((start, i));
            }
            if lo > 0. {
                start = i;
            }
        }
        (start < bins).then_some((start, bins))
    }

    fn tiles(self, vp: Mat4) -> Option<[usize; 4]> {
        let w = vp.row(3);
        let z = vp.row(2);
        if !self.p.is_finite()
            || self.interval(w, self.guard(w)).1 <= 0.
            || self.interval(z, self.guard(z)).1 < 0.
            || self.interval(w - z, self.guard(w) + self.guard(z)).1 < 0.
        {
            return None;
        }
        let (x0, x1) = self.span(vp.row(0), w, X)?;
        let (y0, y1) = self.span(vp.row(1), w, Y)?;
        Some([x0, y0, x1, y1])
    }
}

impl Page {
    fn mark(&mut self, bit: u32, bounds: [usize; 4], depth: std::ops::RangeInclusive<usize>) {
        let [x0, y0, x1, y1] = bounds;
        for mask in &mut self.masks[x0..x1] {
            *mask |= bit;
        }
        for mask in &mut self.masks[X + y0..X + y1] {
            *mask |= bit;
        }
        for z in depth {
            self.masks[X + Y + z] |= bit;
        }
    }

    #[cfg(test)]
    fn candidates(&self, x: usize, y: usize, w: f32) -> u32 {
        self.masks[x] & self.masks[X + y] & self.masks[X + Y + depth_bin(w)]
    }
}
// Pack a list per screen/depth cell when many pages would otherwise
// be scanned by every fragment. A dense grid or a small adapter keeps
// every light via the factored mask path. Capacities count emitters only.
const CELLS: usize = X * Y * Z;
// Up to 256 references per emitter slot. Scale the list allocation
// ceiling from 1 to 4 MiB, always bounded by actual spare storage.
const MIN_WORDS: usize = 256 * 1024;
const MAX_WORDS: usize = 1024 * 1024;
#[derive(Default)]
struct Lists {
    words: Vec<u32>,
    // Position, range and spot axis affect the refined list even when
    // all three coarse masks stay unchanged. Radiance does not.
    shapes: Vec<[[f32; 4]; 2]>,
    vp: Mat4,
    spheres: Vec<cell::Sphere>,
    active: Vec<(usize, u32)>,
    candidates: usize,
}
impl Lists {
    fn valid(&self, pages: &[Page], vp: Mat4) -> bool {
        !self.words.is_empty()
            && self.vp == vp
            && self.shapes.len() == pages.len() * 32
            && self.shapes.iter().copied().eq(pages
                .iter()
                .flat_map(|p| p.lights.iter().map(|l| [l[0], l[2]])))
    }
    // Returns true if the previously uploaded list is still valid.
    fn update(&mut self, pages: &mut [Page], max_pages: usize, vp: Mat4) -> bool {
        let base = pages.len() * (BYTES as usize / 4);
        if self.valid(pages, vp) && base + self.words.len() <= max_pages * (BYTES as usize / 4) {
            pages[0].masks[127] = base as u32;
            return true;
        }
        self.words.clear();
        if let Some(first) = pages.first_mut() {
            first.masks[127] = 0;
        }
        let spare = max_pages.saturating_sub(pages.len()) * (BYTES as usize / 4);
        let limit = (pages.len() * 32 * 256)
            .clamp(MIN_WORDS, MAX_WORDS)
            .min(spare);
        // Keep the CPU projection scratch space bounded as well.
        if pages.len() < 2 || limit <= CELLS + 1 || pages.len() * 32 > MIN_WORDS {
            return false;
        }
        let projection = cell::Projection::new(vp);
        self.spheres.clear();
        if let Some(proj) = projection {
            self.spheres.extend(
                pages
                    .iter()
                    .flat_map(|p| p.lights.iter().map(|l| proj.project(*l))),
            );
        }
        self.candidates = 0;
        self.words.resize(CELLS + 1, 0);
        // Keep active pages in submission order, even when whole depth
        // slices contain no lights. This preserves the floating point sum.
        for z in 0..Z {
            self.active.clear();
            self.active
                .extend(pages.iter().enumerate().filter_map(|(i, page)| {
                    let bits = page.masks[X + Y + z];
                    (bits != 0).then_some((i, bits))
                }));
            let start = z * X * Y;
            if self.active.is_empty() {
                let next = (base + self.words.len()) as u32;
                self.words[start..start + X * Y].fill(next);
                continue;
            }
            for y in 0..Y {
                for x in 0..X {
                    self.words[start + y * X + x] = (base + self.words.len()) as u32;
                    let bounds = projection.map(|p| p.cell(x, y, z));
                    for &(i, depth) in &self.active {
                        let m = &pages[i].masks;
                        let mut bits = m[x] & m[X + y] & depth;
                        self.candidates += bits.count_ones() as usize;
                        while bits != 0 {
                            let slot = bits.trailing_zeros() as usize;
                            bits &= bits - 1;
                            if bounds.is_some_and(|b| b.rejects(self.spheres[i * 32 + slot])) {
                                continue;
                            }
                            if self.words.len() == limit {
                                self.words.clear();
                                return false;
                            }
                            self.words.push((i * 128 + slot * 3) as u32);
                        }
                    }
                }
            }
        }
        self.words[CELLS] = (base + self.words.len()) as u32;
        pages[0].masks[127] = base as u32;
        self.vp = vp;
        self.shapes.clear();
        self.shapes.extend(
            pages
                .iter()
                .flat_map(|p| p.lights.iter().map(|l| [l[0], l[2]])),
        );
        false
    }
}
pub(crate) struct TiledLights {
    pages: Vec<Page>,
    lists: Lists,
    pub use_lists: bool,
    allocated_pages: usize,
    buffer: wgpu::Buffer,
    max_pages: usize,
}
fn buffer(device: &wgpu::Device, pages: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Tiled local lights"),
        size: pages as u64 * BYTES,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
impl TiledLights {
    pub fn new(device: &wgpu::Device) -> Self {
        let limits = device.limits();
        Self {
            pages: Vec::new(),
            lists: Lists::default(),
            use_lists: true,
            allocated_pages: 1,
            buffer: buffer(device, 1),
            max_pages: (limits
                .max_buffer_size
                .min(limits.max_storage_buffer_binding_size)
                / BYTES) as usize,
        }
    }
    pub fn layout() -> wgpu::BindGroupLayoutEntry {
        wgpu::BindGroupLayoutEntry {
            binding: SLOT,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(BYTES),
            },
            count: None,
        }
    }
    pub fn entry(&self) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry {
            binding: SLOT,
            resource: self.buffer.as_entire_binding(),
        }
    }
    pub fn capacity(&self) -> usize {
        4 + self.allocated_pages * 32
    }
    pub fn cell_counts(&self) -> Option<(usize, usize)> {
        let l = &self.lists;
        (!l.words.is_empty()).then(|| (l.candidates, l.words.len() - CELLS - 1))
    }
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        cam: &mut crate::CameraUniform,
        visible: impl Fn(u64) -> bool,
        world: impl Fn(u64) -> Mat4,
    ) -> bool {
        let vp = Mat4::from_cols_array_2d(&cam.view_proj);
        let count = pack(&mut self.pages, self.max_pages, scene, vp, visible, world);
        cam.debug_flags[1] += count as f32;
        // Never shrink between views. Removed lights are masked out by count and
        // a freshly cleared final page, even if an old buffer was much larger.
        let list_limit = if self.use_lists { self.max_pages } else { 0 };
        let reuse = self.lists.update(&mut self.pages, list_limit, vp);
        self.allocated_pages = self
            .allocated_pages
            .max(self.pages.len().next_power_of_two().min(self.max_pages));
        let offset = self.pages.len() as u64 * BYTES;
        let needed = (offset + 4 * self.lists.words.len() as u64).div_ceil(BYTES) as usize;
        let grow = needed as u64 * BYTES > self.buffer.size();
        if grow {
            self.buffer = buffer(device, needed.next_power_of_two().min(self.max_pages));
        }
        if count != 0 {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&self.pages));
            if !reuse && !self.lists.words.is_empty() {
                queue.write_buffer(
                    &self.buffer,
                    offset,
                    bytemuck::cast_slice(&self.lists.words),
                );
            }
        }
        grow
    }
}
fn pack(
    out: &mut Vec<Page>,
    max_pages: usize,
    scene: &Scene,
    vp: Mat4,
    visible: impl Fn(u64) -> bool,
    world: impl Fn(u64) -> Mat4,
) -> usize {
    out.clear();
    let mut count = 0;
    let depth_row = vp.row(3);
    for (e, l) in scene
        .entities
        .iter()
        .filter_map(|e| {
            let l = e.light.as_ref()?;
            (l.kind != LightKind::Directional && visible(e.id)).then_some((e, l))
        })
        .skip(4)
    {
        if l.intensity <= 0.
            || !l.intensity.is_finite()
            || !l.range.is_finite()
            || l.color.iter().any(|c| !c.is_finite())
        {
            continue;
        }
        let m = world(e.id);
        let pos = m.w_axis.truncate();
        let r = l.range.max(0.1);
        let axis = if l.kind == LightKind::Spot {
            m.transform_vector3(Vec3::NEG_Z)
                .normalize_or_zero()
                .extend(1.)
                .to_array()
        } else {
            [0.; 4]
        };
        let volume = LightVolume {
            p: pos,
            r,
            axis: Vec3::from_slice(&axis),
        };
        let Some(bounds) = volume.tiles(vp) else {
            continue;
        };
        if count == max_pages * 32 {
            break;
        }
        if count.is_multiple_of(32) {
            out.push(Page::zeroed());
        }
        let page = out.last_mut().unwrap();
        page.lights[count % 32] = [
            pos.extend(r).to_array(),
            [l.color[0], l.color[1], l.color[2], l.intensity],
            axis,
        ];
        page.mark(1 << (count % 32), bounds, volume.depth_bins(depth_row));
        count += 1;
    }
    count
}
#[cfg(test)]
mod tests {
    use super::*;

    fn point(p: Vec3, r: f32) -> LightVolume {
        LightVolume {
            p,
            r,
            axis: Vec3::ZERO,
        }
    }
    fn tiles(vp: Mat4, p: Vec3, r: f32) -> Option<[usize; 4]> {
        point(p, r).tiles(vp)
    }
    #[test]
    fn frustum_masks_fail_open_across_the_eye_and_reject_distant_sources() {
        let vp = Mat4::perspective_rh(1.0, 1.78, 0.1, 200.);
        assert_eq!(tiles(vp, Vec3::ZERO, 1.), Some([0, 0, 16, 8]));
        assert_eq!(tiles(vp, Vec3::Z * 5., 1.), None);
        assert_eq!(tiles(vp, Vec3::NEG_Z * 220., 2.), None);
        assert_eq!(tiles(vp, Vec3::new(30., 0., -5.), 2.), None);
        assert!(tiles(vp, Vec3::new(0., 0., -5.), 1.).is_some());
    }

    #[test]
    fn factored_masks_preserve_rectangles_and_separate_aligned_lights() {
        let mut page = Page::zeroed();
        let vp = Mat4::perspective_rh(1.0, 1.78, 0.1, 200.);
        for i in 0..32 {
            let z = 2. + i as f32 * 2.;
            let p = -Vec3::Z * z;
            let bounds = tiles(vp, p, 0.4).unwrap();
            page.mark(1 << i, bounds, point(p, 0.4).depth_bins(vp.row(3)));
            for y in 0..Y {
                for x in 0..X {
                    let inside =
                        (bounds[0]..bounds[2]).contains(&x) && (bounds[1]..bounds[3]).contains(&y);
                    assert_eq!(page.candidates(x, y, z) & (1 << i) != 0, inside);
                }
            }
        }
        assert_eq!(page.candidates(8, 4, 2.), 1);
        assert!(page.candidates(8, 4, 64.).count_ones() < 5);
        assert_eq!(page.candidates(8, 4, 100.), 0);
    }

    #[test]
    fn conservative_depth_includes_slice_boundaries_and_translated_cameras() {
        assert_eq!(depth_bin(-1.), 0);
        assert_eq!(depth_bin(f32::MAX), Z - 1);
        let mut previous = 0.;
        for z in 0..Z {
            let boundary = f32::from_bits((1000 + z as u32) << 20);
            assert!(boundary > previous);
            assert_eq!(depth_bin(boundary), z);
            previous = boundary;
        }
        let eye = Vec3::new(8_000., -210., -7_000.);
        let view = Mat4::look_to_rh(eye, Vec3::new(0.6, 0.3, -0.75).normalize(), Vec3::Y);
        for clip in [
            Mat4::perspective_rh(0.9, 1.77, 0.01, 5000.),
            Mat4::orthographic_rh(-5., 5., -4., 4., 0.01, 5000.),
        ] {
            let vp = clip * view;
            for z in 0..Z {
                let w = f32::from_bits((1000 + z as u32) << 20);
                let center = eye - view.row(2).truncate() * w;
                for radius in [0.1, 2., 32.] {
                    let bins = point(center, radius).depth_bins(vp.row(3));
                    for axis in [Vec3::X, Vec3::Y, Vec3::Z, view.row(2).truncate()] {
                        for sign in [-1., 0., 1.] {
                            let p = center + axis * (radius * sign);
                            let depth = (vp * p.extend(1.)).w;
                            assert!(bins.contains(&depth_bin(depth)));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn tile_planes_include_the_cone_rim_and_sphere_across_the_eye() {
        let mut visible = 0;
        for eye in [Vec3::ZERO, Vec3::new(8192., -201., -7321.)] {
            let f = Vec3::new(0.6, 0.3, -0.75).normalize();
            let right = f.cross(Vec3::Y).normalize();
            let up = right.cross(f);
            let view = Mat4::look_to_rh(eye, f, up);
            let mut oblique = Mat4::perspective_rh(0.9, 1.77, 0.01, 5000.);
            oblique.z_axis.x = 0.37;
            oblique.z_axis.y = -0.16;
            for projection in [
                oblique,
                Mat4::perspective_rh(0.9, 1.77, 0.01, 5000.),
                Mat4::orthographic_rh(-7., 8., -3., 6., 0.01, 5000.),
            ] {
                let vp = projection * view;
                for z in [-2., 0., 0.01, 1., 8., 256., 4999.] {
                    for side in [-1., 0., 1.] {
                        let p = eye + z * f + right * side * z * 0.75;
                        for axis in [Vec3::ZERO, f, right, -f, (f + up).normalize()] {
                            let volume = LightVolume { p, r: 3., axis };
                            let bounds = volume.tiles(vp);
                            let metric = cell::Projection::new(vp);
                            let ball = metric.map(|m| {
                                m.project([
                                    p.extend(volume.r).to_array(),
                                    [1.; 4],
                                    axis.extend(if axis == Vec3::ZERO { 0. } else { 1. })
                                        .to_array(),
                                ])
                            });
                            let bins = volume.depth_bins(vp.row(3));
                            let pole = if axis == Vec3::ZERO { f } else { axis };
                            let u = pole.any_orthonormal_vector();
                            let v = pole.cross(u);
                            for step in 0..32 {
                                let (s, c) = (step as f32 * std::f32::consts::TAU / 32.).sin_cos();
                                let side = s * u + c * v;
                                for cosine in [-1_f32, -0.5, 0., 0.819153, 0.88, 1.] {
                                    if axis != Vec3::ZERO && cosine < 0.819152 {
                                        continue;
                                    }
                                    let ray = pole * cosine + side * (1. - cosine * cosine).sqrt();
                                    for radius in [0.01, 1.5, 2.999] {
                                        let q = vp * (p + ray * radius).extend(1.);
                                        if q.z < 0. || q.z > q.w || q.x.abs().max(q.y.abs()) > q.w {
                                            continue;
                                        }
                                        let x = (((q.x / q.w.max(0.0001) + 1.) * 8.) as usize)
                                            .min(X - 1);
                                        let y = (((q.y / q.w.max(0.0001) + 1.) * 4.) as usize)
                                            .min(Y - 1);
                                        let [x0, y0, x1, y1] =
                                            bounds.expect("missed visible volume");
                                        assert!((x0..x1).contains(&x) && (y0..y1).contains(&y));
                                        assert!(bins.contains(&depth_bin(q.w)));
                                        if let (Some(proj), Some(ball)) = (metric, ball) {
                                            assert!(
                                                !proj.cell(x, y, depth_bin(q.w)).rejects(ball),
                                                "discarded emitter {volume_p:?} at {q:?}",
                                                volume_p = volume.p
                                            );
                                        }
                                        visible += 1;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(visible > 10_000);
    }

    #[test]
    fn sideways_spot_rejects_tiles_behind_its_apex() {
        let vp = Mat4::perspective_rh(1.0, 1.78, 0.1, 200.);
        let sphere = point(-Vec3::Z * 5., 4.);
        let spot = LightVolume {
            axis: Vec3::X,
            ..sphere
        };
        let wide = sphere.tiles(vp).unwrap();
        let narrow = spot.tiles(vp).unwrap();
        assert_eq!(wide[0], 0);
        assert_eq!(narrow[0], 7);
        assert!(narrow[2] > X / 2);
        let away = LightVolume {
            p: Vec3::Z,
            r: 3.,
            axis: Vec3::Z,
        };
        assert_eq!(away.tiles(vp), None);
    }

    #[test]
    fn clustered_cells_match_unbounded_page_order_and_fallback_clears_the_pointer() {
        let mut pages = vec![Page::zeroed(); 8];
        for (page_id, page) in pages.iter_mut().enumerate() {
            for slot in 0..32 {
                let x = (slot * 3 + page_id) % X;
                let y = (slot + page_id * 5) % Y;
                let z = (page_id * 13 + slot * 17) % Z;
                page.mark(
                    1 << slot,
                    [x, y, (x + 5).min(X), (y + 3).min(Y)],
                    z..=(z + 11).min(Z - 1),
                );
            }
        }
        let mut lists = Lists::default();
        lists.update(&mut pages, 1024, Mat4::IDENTITY);
        let words = &lists.words;
        let base = pages[0].masks[127] as usize;
        assert_eq!(base, 512 * pages.len());
        assert_eq!(words[CELLS] as usize, words.len() + base);
        for cell in 0..CELLS {
            let x = cell % X;
            let y = (cell / X) % Y;
            let z = cell / (X * Y);
            let mut expected = Vec::new();
            for (page_id, page) in pages.iter().enumerate() {
                let mask = page.candidates(x, y, f32::from_bits((1000 + z as u32) << 20));
                for slot in 0..32 {
                    if mask & (1 << slot) != 0 {
                        expected.push(page_id as u32 * 128 + slot * 3);
                    }
                }
            }
            assert_eq!(
                expected,
                &words[words[cell] as usize - base..words[cell + 1] as usize - base]
            );
        }
        lists.update(&mut pages, 8, Mat4::IDENTITY);
        assert!(lists.words.is_empty());
        assert_eq!(pages[0].masks[127], 0);
        // All 256 lights overlap every cell. Fall back without truncation.
        for page in &mut pages {
            page.mark(u32::MAX, [0, 0, X, Y], 0..=Z - 1);
        }
        lists.update(&mut pages, 1024, Mat4::IDENTITY);
        assert!(lists.words.is_empty());
        assert_eq!(pages[0].masks[127], 0);
        for page in &pages {
            assert_eq!(page.candidates(0, 0, 0.), u32::MAX);
            assert_eq!(page.candidates(X - 1, Y - 1, 2000.), u32::MAX);
        }
    }

    #[test]
    fn lists_refine_corners_above_32_pages_and_refresh_on_shape_or_camera_changes() {
        let vp = Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1., 0.1, 200.);
        let mut pages = vec![Page::zeroed(); 33];
        let last = pages.len() - 1;
        let mut lists = Lists::default();
        let prepare = |p: &mut Page, center: Vec3, axis: Vec3| {
            let light = LightVolume {
                p: center,
                r: 2.3,
                axis,
            };
            p.masks.fill(0);
            p.mark(1, light.tiles(vp).unwrap(), light.depth_bins(vp.row(3)));
            p.lights[0] = [
                center.extend(light.r).to_array(),
                [1.; 4],
                axis.extend(if axis == Vec3::ZERO { 0. } else { 1. })
                    .to_array(),
            ];
        };
        let center = Vec3::new(0., 0., -8.);
        prepare(&mut pages[last], center, Vec3::ZERO);
        assert!(!lists.update(&mut pages, 1024, vp));
        let base = 33 * 512;
        assert_eq!(pages[0].masks[127], base);
        let retained = &lists.words[CELLS + 1..];
        assert!(!retained.is_empty() && retained.len() < lists.candidates);
        assert!(retained.iter().all(|i| *i == 32 * 128));
        let first = lists.words.clone();
        let masks = pages[last].masks;
        pages[last].lights[0][1] = [0.; 4];
        assert!(lists.update(&mut pages, 1024, vp));
        for delta in [0.01, 0.02] {
            prepare(&mut pages[last], center + Vec3::X * delta, Vec3::ZERO);
            assert_eq!(masks, pages[last].masks);
            assert!(!lists.update(&mut pages, 1024, vp));
        }
        prepare(&mut pages[last], center, Vec3::NEG_Z);
        assert!(!lists.update(&mut pages, 1024, vp));
        assert_ne!(lists.words, first);
        assert!(lists.update(&mut pages, 1024, vp));
        assert!(!lists.update(&mut pages, 1024, vp * Mat4::from_translation(Vec3::Y * 0.1)));
        assert!(!lists.update(&mut pages, 1024, vp));
        // Switching to a single page invalidates the uploaded index even
        // when we return with bit-identical light shapes.
        assert!(!lists.update(&mut pages[..1], 1024, vp));
        assert_eq!(pages[0].masks[127], 0);
        assert!(!lists.update(&mut pages, 1024, vp));
        assert_eq!(pages[0].masks[127], base);
    }

    #[test]
    fn grow_across_64_and_clear_tail() {
        assert_eq!(BYTES, 2048);
        let mut s = Scene::default_demo();
        s.entities.clear();
        let mut pages = Vec::new();
        for n in [4, 5, 64, 65, 257, 6, 0] {
            while s.entities.len() < n {
                s.add_empty("light", None);
                s.entities.last_mut().unwrap().light = Some(cairn_scene::LightComponent {
                    kind: LightKind::Spot,
                    intensity: 1.,
                    range: 0.02,
                    ..Default::default()
                });
            }
            s.entities.truncate(n);
            let count = pack(
                &mut pages,
                100,
                &s,
                Mat4::IDENTITY,
                |_| true,
                |_| Mat4::IDENTITY,
            );
            assert_eq!(count, n.saturating_sub(4));
            assert_eq!(
                pages
                    .iter()
                    .map(|p| p.candidates(8, 4, 1.).count_ones() as usize)
                    .sum::<usize>(),
                count
            );
            assert!(
                pages
                    .iter()
                    .all(|p| p.candidates(0, 0, 1.) == 0 && p.lights[0][2][3] == 1.)
            );
        }
    }
}
