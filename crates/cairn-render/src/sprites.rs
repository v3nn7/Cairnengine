//! CPU-side 2D sprite and HUD quad batching (`AtlasRect`, `SpriteQuad`, `SpriteVertex`, `SpriteBatch`).

use bytemuck::{Pod, Zeroable};
use glam::Vec2;

/// Normalized UV rectangle within a texture atlas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtlasRect {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
}

impl Default for AtlasRect {
    fn default() -> Self {
        Self::FULL
    }
}

impl AtlasRect {
    /// Covers the entire texture (`[0.0, 0.0]` to `[1.0, 1.0]`).
    pub const FULL: Self = Self {
        u0: 0.0,
        v0: 0.0,
        u1: 1.0,
        v1: 1.0,
    };

    /// Creates a UV rectangle from normalized coordinates.
    pub fn new(u0: f32, v0: f32, u1: f32, v1: f32) -> Self {
        Self { u0, v0, u1, v1 }
    }

    /// Creates a UV rectangle from pixel coordinates inside an atlas of size `(atlas_width, atlas_height)`.
    pub fn from_pixels(
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        atlas_width: f32,
        atlas_height: f32,
    ) -> Self {
        let inv_w = if atlas_width > 0.0 {
            1.0 / atlas_width
        } else {
            0.0
        };
        let inv_h = if atlas_height > 0.0 {
            1.0 / atlas_height
        } else {
            0.0
        };
        Self {
            u0: x * inv_w,
            v0: y * inv_h,
            u1: (x + width) * inv_w,
            v1: (y + height) * inv_h,
        }
    }

    /// Width of the rectangle in UV space.
    pub fn width(self) -> f32 {
        self.u1 - self.u0
    }

    /// Height of the rectangle in UV space.
    pub fn height(self) -> f32 {
        self.v1 - self.v0
    }
}

/// GPU-ready vertex for a 2D sprite or HUD quad.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct SpriteVertex {
    pub position: [f32; 2],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

impl SpriteVertex {
    /// Returns the `wgpu` vertex buffer layout for [`SpriteVertex`].
    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SpriteVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: std::mem::size_of::<[f32; 2]>() as wgpu::BufferAddress,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: (std::mem::size_of::<[f32; 2]>() * 2) as wgpu::BufferAddress,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }
}

/// A single 2D textured and tinted quad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteQuad {
    /// Top-left position in 2D space.
    pub position: Vec2,
    /// Width and height of the quad.
    pub size: Vec2,
    /// UV region within the bound texture atlas.
    pub atlas_rect: AtlasRect,
    /// Linear RGBA tint color.
    pub color: [f32; 4],
    /// Rotation angle in radians around the quad center.
    pub rotation: f32,
}

impl Default for SpriteQuad {
    fn default() -> Self {
        Self {
            position: Vec2::ZERO,
            size: Vec2::ONE,
            atlas_rect: AtlasRect::FULL,
            color: [1.0, 1.0, 1.0, 1.0],
            rotation: 0.0,
        }
    }
}

impl SpriteQuad {
    /// Creates an unrotated sprite quad.
    pub fn new(position: Vec2, size: Vec2, atlas_rect: AtlasRect, color: [f32; 4]) -> Self {
        Self {
            position,
            size,
            atlas_rect,
            color,
            rotation: 0.0,
        }
    }

    /// Sets the rotation angle in radians around the quad center.
    pub fn with_rotation(mut self, radians: f32) -> Self {
        self.rotation = radians;
        self
    }

    /// Expands this quad into 4 corner vertices: top-left, top-right, bottom-right, bottom-left.
    pub fn vertices(&self) -> [SpriteVertex; 4] {
        let half = self.size * 0.5;
        let center = self.position + half;
        let corners = [
            Vec2::new(-half.x, -half.y),
            Vec2::new(half.x, -half.y),
            Vec2::new(half.x, half.y),
            Vec2::new(-half.x, half.y),
        ];
        let uvs = [
            [self.atlas_rect.u0, self.atlas_rect.v0],
            [self.atlas_rect.u1, self.atlas_rect.v0],
            [self.atlas_rect.u1, self.atlas_rect.v1],
            [self.atlas_rect.u0, self.atlas_rect.v1],
        ];

        let (sin, cos) = if self.rotation != 0.0 {
            self.rotation.sin_cos()
        } else {
            (0.0, 1.0)
        };

        let mut out = [SpriteVertex {
            position: [0.0; 2],
            uv: [0.0; 2],
            color: self.color,
        }; 4];

        for i in 0..4 {
            let local = corners[i];
            let rotated = if self.rotation != 0.0 {
                Vec2::new(local.x * cos - local.y * sin, local.x * sin + local.y * cos)
            } else {
                local
            };
            let world = center + rotated;
            out[i] = SpriteVertex {
                position: [world.x, world.y],
                uv: uvs[i],
                color: self.color,
            };
        }

        out
    }
}

/// Accumulates [`SpriteQuad`] entries and generates indexed vertex data for rendering.
#[derive(Debug, Clone, Default)]
pub struct SpriteBatch {
    quads: Vec<SpriteQuad>,
    vertices: Vec<SpriteVertex>,
    indices: Vec<u32>,
}

impl SpriteBatch {
    /// Creates an empty sprite batch.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an empty sprite batch pre-allocated for `capacity` quads.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            quads: Vec::with_capacity(capacity),
            vertices: Vec::with_capacity(capacity.saturating_mul(4)),
            indices: Vec::with_capacity(capacity.saturating_mul(6)),
        }
    }

    /// Appends a [`SpriteQuad`] and emits its 4 vertices and 6 triangle indices.
    pub fn push_sprite(&mut self, sprite: SpriteQuad) {
        let base =
            u32::try_from(self.vertices.len()).expect("sprite batch vertex count exceeds u32::MAX");
        self.vertices.extend_from_slice(&sprite.vertices());
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        self.quads.push(sprite);
    }

    /// Appends an axis-aligned solid/full-UV HUD rectangle.
    pub fn push_hud_rect(&mut self, x: f32, y: f32, width: f32, height: f32, color: [f32; 4]) {
        self.push_sprite(SpriteQuad::new(
            Vec2::new(x, y),
            Vec2::new(width, height),
            AtlasRect::FULL,
            color,
        ));
    }

    /// Clears all queued quads, vertices, and indices while retaining allocated capacity.
    pub fn clear(&mut self) {
        self.quads.clear();
        self.vertices.clear();
        self.indices.clear();
    }

    /// Returns the number of quads currently in the batch.
    pub fn len(&self) -> usize {
        self.quads.len()
    }

    /// Returns `true` if the batch contains no quads.
    pub fn is_empty(&self) -> bool {
        self.quads.is_empty()
    }

    /// Returns the queued quads.
    pub fn quads(&self) -> &[SpriteQuad] {
        &self.quads
    }

    /// Returns the generated vertex buffer data (4 vertices per quad).
    pub fn vertices(&self) -> &[SpriteVertex] {
        &self.vertices
    }

    /// Returns the generated index buffer data (6 indices / 2 triangles per quad).
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn atlas_rect_from_pixels() {
        let rect = AtlasRect::from_pixels(64.0, 32.0, 64.0, 96.0, 256.0, 128.0);
        assert!(approx_eq(rect.u0, 0.25));
        assert!(approx_eq(rect.v0, 0.25));
        assert!(approx_eq(rect.u1, 0.5));
        assert!(approx_eq(rect.v1, 1.0));
        assert!(approx_eq(rect.width(), 0.25));
        assert!(approx_eq(rect.height(), 0.75));
    }

    #[test]
    fn atlas_rect_zero_atlas_size_is_safe() {
        let rect = AtlasRect::from_pixels(10.0, 20.0, 30.0, 40.0, 0.0, 0.0);
        assert_eq!(rect, AtlasRect::new(0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn batch_push_sprite_generates_indexed_quad() {
        let mut batch = SpriteBatch::new();
        assert!(batch.is_empty());
        assert_eq!(batch.len(), 0);

        let rect = AtlasRect::new(0.0, 0.0, 0.5, 0.5);
        let color = [0.2, 0.4, 0.6, 1.0];
        batch.push_sprite(SpriteQuad::new(
            Vec2::new(10.0, 20.0),
            Vec2::new(30.0, 40.0),
            rect,
            color,
        ));

        assert_eq!(batch.len(), 1);
        assert!(!batch.is_empty());
        assert_eq!(batch.vertices().len(), 4);
        assert_eq!(batch.indices(), &[0, 1, 2, 0, 2, 3]);

        let verts = batch.vertices();
        assert_eq!(verts[0].position, [10.0, 20.0]);
        assert_eq!(verts[1].position, [40.0, 20.0]);
        assert_eq!(verts[2].position, [40.0, 60.0]);
        assert_eq!(verts[3].position, [10.0, 60.0]);
        assert_eq!(verts[0].uv, [0.0, 0.0]);
        assert_eq!(verts[2].uv, [0.5, 0.5]);
        assert_eq!(verts[3].color, color);
    }

    #[test]
    fn batch_push_hud_rect_and_clear() {
        let mut batch = SpriteBatch::with_capacity(2);
        batch.push_hud_rect(0.0, 0.0, 100.0, 20.0, [1.0, 1.0, 1.0, 0.8]);
        batch.push_hud_rect(10.0, 30.0, 50.0, 10.0, [0.0, 1.0, 0.0, 1.0]);

        assert_eq!(batch.len(), 2);
        assert_eq!(batch.vertices().len(), 8);
        assert_eq!(batch.indices(), &[0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
        assert_eq!(batch.quads()[0].atlas_rect, AtlasRect::FULL);

        batch.clear();
        assert_eq!(batch.len(), 0);
        assert!(batch.is_empty());
        assert!(batch.vertices().is_empty());
        assert!(batch.indices().is_empty());
    }

    #[test]
    fn sprite_quad_rotation_rotates_around_center() {
        let quad = SpriteQuad::new(
            Vec2::new(0.0, 0.0),
            Vec2::new(20.0, 10.0),
            AtlasRect::FULL,
            [1.0; 4],
        )
        .with_rotation(std::f32::consts::FRAC_PI_2);

        let verts = quad.vertices();
        // Center is (10, 5). Rotating top-left (-10, -5) by +90 deg gives (5, -10) -> (15, -5).
        assert!(approx_eq(verts[0].position[0], 15.0));
        assert!(approx_eq(verts[0].position[1], -5.0));
        // Rotating bottom-right (10, 5) by +90 deg gives (-5, 10) -> (5, 15).
        assert!(approx_eq(verts[2].position[0], 5.0));
        assert!(approx_eq(verts[2].position[1], 15.0));
    }

    #[test]
    fn sprite_vertex_is_pod_and_matches_layout() {
        let layout = SpriteVertex::layout();
        assert_eq!(
            layout.array_stride as usize,
            std::mem::size_of::<SpriteVertex>()
        );
        let vert = SpriteVertex {
            position: [1.0, 2.0],
            uv: [0.25, 0.75],
            color: [1.0, 0.5, 0.25, 1.0],
        };
        let bytes = bytemuck::bytes_of(&vert);
        assert_eq!(bytes.len(), 32);
    }
}
