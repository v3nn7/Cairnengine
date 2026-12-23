//! Project PBR details onto opaque forward receivers in world space.
//! See INTEGRATION.md for the group-3 layout and the opt-in shader variant.

mod forward;
mod gpu;
mod stamps;

pub use forward::forward_variant;
pub use gpu::{DecalBinding, DecalMaps, layout};

use crate::decal_system::{DecalBlendMode, DecalDescriptor, DecalTransform, NormalFadeParams};
use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};

pub const WGSL: &str = include_str!("decals.wgsl");
/// Keep a draw's uniform below the WebGPU 16 KiB minimum binding limit.
pub const MAX_DECALS: usize = 64;

/// Layer numbers in [DecalMaps::built_in]. Local +Y is increasing V (toe to heel).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Stamp {
    Mud = 0,
    BootPrint = 1,
    Wear = 2,
}

impl Stamp {
    pub fn project(self, transform: DecalTransform) -> PbrDecal {
        PbrDecal::new(
            DecalDescriptor {
                transform,
                ..Default::default()
            },
            self as u32,
        )
    }
}

/// Atlas UVs must describe raw texel boundaries, before any half-texel inset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PbrDecal {
    pub descriptor: DecalDescriptor,
    pub layer: u32,
    /// Mirror texture coordinates and the tangent X component for the other foot.
    pub mirror_u: bool,
    /// Linear RGB, multiplied into decoded base color.
    pub tint: Vec3,
    /// Multipliers for occlusion, perceptual roughness and metalness (RGB).
    pub orm_scale: Vec3,
    /// Extra weight for the three scalar channels, independent of color and relief.
    pub orm_opacity: f32,
    /// Scale of the tangent-plane component. Zero preserves the underlying normal.
    pub normal_strength: f32,
}

impl PbrDecal {
    pub fn new(descriptor: DecalDescriptor, layer: u32) -> Self {
        Self {
            descriptor,
            layer,
            mirror_u: false,
            tint: Vec3::ONE,
            orm_scale: Vec3::ONE,
            orm_opacity: 1.0,
            normal_strength: 1.0,
        }
    }

    fn pack(&self, size: wgpu::Extent3d) -> Result<Projector> {
        use DecalBlendMode::*;
        let d = self.descriptor;
        ensure!(
            self.layer < size.depth_or_array_layers,
            "missing map layer {}",
            self.layer
        );
        let f = d.normal_fade;
        NormalFadeParams::from_cosines(f.fade_start_cos, f.fade_end_cos, f.two_sided)?;
        ensure!(
            [d.edge_fade, d.opacity, self.orm_opacity]
                .into_iter()
                .all(|x| (0.0..=1.0).contains(&x)),
            "edge fade and opacities must be in [0, 1]"
        );
        ensure!(
            self.tint.is_finite()
                && self.tint.min_element() >= 0.0
                && self.orm_scale.is_finite()
                && self.orm_scale.min_element() >= 0.0
                && (0.0..=16.0).contains(&self.normal_strength),
            "invalid material parameters"
        );

        let rect = d.uv_rect;
        let pixels = Vec2::new(size.width as f32, size.height as f32);
        let lo = rect.min * pixels;
        let hi = rect.max * pixels;
        ensure!(
            rect.is_valid()
                && lo.round().cmplt(hi.round()).all()
                && (lo - lo.round()).abs().max_element() < 0.002
                && (hi - hi.round()).abs().max_element() < 0.002,
            "atlas rectangle must cover whole texels"
        );

        let rotation_len = d.transform.rotation.length_squared();
        ensure!(
            rotation_len.is_finite() && rotation_len > 1e-8,
            "invalid rotation"
        );
        let volume = d.transform.half_extents.element_product();
        ensure!(
            volume.is_normal() && volume > 0.0,
            "degenerate projector volume"
        );
        let matrices = d.transform.build_matrices()?;
        ensure!(
            matrices.world_to_local.is_finite() && matrices.world_normal_dir.is_finite(),
            "non-finite projection matrix"
        );
        let u = d.transform.normalized_rotation() * Vec3::X;
        let mut flags = match d.blend_mode {
            Alpha => COLOR | NORMAL | ORM,
            NormalOnly => NORMAL,
            AlbedoOnly => COLOR,
            Multiply => COLOR | NORMAL | ORM | MULTIPLY,
            Additive => anyhow::bail!("additive emission has no PBR surface channel"),
        };
        if f.two_sided {
            flags |= TWO_SIDED;
        }
        if rect != crate::decal_system::AtlasUvRect::FULL {
            flags |= CROPPED;
        }
        Ok(Projector {
            world_to_box: matrices.world_to_local.to_cols_array_2d(),
            u_edge: u.extend(d.edge_fade).to_array(),
            z_strength: matrices
                .world_normal_dir
                .extend(self.normal_strength)
                .to_array(),
            rect: if self.mirror_u {
                [rect.max.x, rect.min.y, rect.min.x, rect.max.y]
            } else {
                [rect.min.x, rect.min.y, rect.max.x, rect.max.y]
            },
            tint_opacity: self.tint.extend(d.opacity).to_array(),
            orm_amount: self.orm_scale.extend(self.orm_opacity).to_array(),
            fade: [f.fade_start_cos, f.fade_end_cos],
            layer: self.layer,
            flags,
        })
    }
}

const COLOR: u32 = 1;
const NORMAL: u32 = 2;
const ORM: u32 = 4;
const MULTIPLY: u32 = 8;
const TWO_SIDED: u32 = 16;
const CROPPED: u32 = 32;

#[repr(C, align(16))]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Projector {
    world_to_box: [[f32; 4]; 4],
    u_edge: [f32; 4],
    z_strength: [f32; 4],
    rect: [f32; 4],
    tint_opacity: [f32; 4],
    orm_amount: [f32; 4],
    fade: [f32; 2],
    layer: u32,
    flags: u32,
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Batch {
    header: [u32; 4],
    items: [Projector; MAX_DECALS],
}

impl Batch {
    fn pack(decals: &[PbrDecal], size: wgpu::Extent3d) -> Result<Self> {
        ensure!(
            decals.len() <= MAX_DECALS,
            "more than {MAX_DECALS} projectors for one receiver set"
        );
        let mut order: Vec<_> = decals.iter().enumerate().collect();
        // Stable for equal priorities. The highest priority is composited last.
        order.sort_by_key(|(_, decal)| decal.descriptor.priority);
        let mut batch = Self::zeroed();
        batch.header[0] = decals.len() as u32;
        for (dst, (index, src)) in batch.items.iter_mut().zip(order) {
            *dst = src.pack(size).with_context(|| format!("decal {index}"))?;
        }
        Ok(batch)
    }
}

#[cfg(test)]
mod gpu_tests;
#[cfg(test)]
mod tests;
