//! Optional project-authored triplanar soil. The geometry, shadows and post resolve remain shared.
use crate::next_11_terrain_layers as layers;
use anyhow::{Context, Result, ensure};
use std::path::Path;
pub(super) struct Surface {
    pub layout: wgpu::BindGroupLayout,
    pub single: wgpu::RenderPipeline,
    pub mrt: Option<wgpu::RenderPipeline>,
    pub group: Option<wgpu::BindGroup>,
    pub attempted: bool,
}
pub(super) fn shader(source: &str) -> Result<String> {
    let mut src = source.to_owned();
    let start = src
        .find("fn fs_main(in: VertexOutput)")
        .context("terrain fragment")?;
    let lo = start
        + src[start..]
            .find("let geo_n = normalize(in.world_normal);")
            .context("terrain material start")?;
    let hi = lo
        + src[lo..]
            .find("let l = normalize(-camera.sun_dir.xyz);")
            .context("terrain light start")?;
    src.replace_range(lo..hi,"let dx=dpdx(in.world_pos); let dy=dpdy(in.world_pos);\n    let s=terrain_surface(in.world_pos,in.world_normal,dx,dy); let geo_n=s.geo;var n=s.geo;var albedo=s.albedo;var roughness=s.roughness;let metallic=0.0;let glow=vec3f(0.);let sheet=vec4f(0.);let mat_ao=clamp(in.pbr.z,0.,1.);\n    ");
    let anchor = "if (!is_ground && !wet_route)";
    ensure!(src.matches(anchor).count() == 1, "terrain bevel anchor");
    src = src.replacen(anchor, "if (false)", 1);
    src.push('\n');
    src.push_str(layers::WGSL);
    Ok(src)
}
impl Surface {
    pub fn prepare(&mut self, d: &wgpu::Device, q: &wgpu::Queue, root: &Path) {
        if self.attempted {
            return;
        }
        self.attempted = true;
        match self.load(d, q, root) {
            Ok(g) => self.group = Some(g),
            Err(e) => log::warn!("TerrainLayers fallback: {e:#}"),
        }
    }
    fn load(&self, d: &wgpu::Device, q: &wgpu::Queue, root: &Path) -> Result<wgpu::BindGroup> {
        let root = root.canonicalize()?;
        let base = root.join("materials/terrain");
        let mut images = Vec::new();
        for name in ["grass", "rock", "sand", "snow"] {
            let p = base.join(format!("{name}.png")).canonicalize()?;
            ensure!(p.starts_with(&root), "terrain texture outside project");
            ensure!(
                p.metadata()?.len() <= 16 * 1024 * 1024,
                "oversize terrain tile"
            );
            let reader = image::ImageReader::open(&p)?.with_guessed_format()?;
            let (w, h) = reader.into_dimensions()?;
            ensure!(
                (1..=1024).contains(&w) && w == h && w.is_power_of_two(),
                "terrain tile must be square 1..1024 power of two"
            );
            if let Some((size, _)) = images.first() {
                ensure!(*size == w, "terrain layers must be equal size");
            }
            images.push((w, image::open(&p)?.to_rgba8()));
        }
        let n = images[0].0;
        let levels = n.ilog2() + 1;
        let tex = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("Cairn authored four-layer terrain"),
            size: wgpu::Extent3d {
                width: n,
                height: n,
                depth_or_array_layers: 4,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (i, (_, mut im)) in images.into_iter().enumerate() {
            for mip in 0..levels {
                let size = wgpu::Extent3d {
                    width: im.width(),
                    height: im.height(),
                    depth_or_array_layers: 1,
                };
                q.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex,
                        mip_level: mip,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: i as u32,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    im.as_raw(),
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(im.width() * 4),
                        rows_per_image: Some(im.height()),
                    },
                    size,
                );
                if mip + 1 < levels {
                    im = crate::gltf_textures::downsample(&im, true);
                }
            }
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Config {
            elevations: [f32; 4],
            rock_slope_degrees: [f32; 2],
            repeats_per_metre: [f32; 4],
            roughness: [f32; 4],
            height_contrast: f32,
        }
        let f = base.join("layers.json");
        let params = if f.is_file() {
            let f = f.canonicalize()?;
            ensure!(
                f.starts_with(&root) && f.metadata()?.len() < 16384,
                "invalid terrain layer configuration path/size"
            );
            let c: Config = serde_json::from_slice(&std::fs::read(f)?)?;
            layers::TerrainParams::new(
                c.elevations,
                c.rock_slope_degrees,
                c.repeats_per_metre,
                c.roughness,
                c.height_contrast,
            )
            .map_err(anyhow::Error::msg)?
        } else {
            Default::default()
        };
        layers::bind(d, &self.layout, &params, &tex, None).map_err(anyhow::Error::msg)
    }
}
