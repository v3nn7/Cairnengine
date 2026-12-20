//! Fixed-size 16×16×16 voxel chunk with palette IDs, neighbor-culled face quad
//! emission, and lossless run-length encoding (RLE).

use std::fmt;

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Edge length of a cubic voxel chunk in voxels.
pub const CHUNK_SIZE: usize = 16;

/// Total number of voxels stored in one chunk (`16 * 16 * 16 = 4096`).
pub const CHUNK_VOLUME: usize = CHUNK_SIZE * CHUNK_SIZE * CHUNK_SIZE;

/// Reserved palette identifier representing empty (air) space.
pub const AIR_ID: VoxelId = 0;

/// Compact palette identifier for a voxel material.
pub type VoxelId = u16;

/// Errors returned by voxel chunk, palette, and RLE operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoxelError {
    /// A voxel coordinate was outside `0..CHUNK_SIZE`.
    OutOfBounds { x: usize, y: usize, z: usize },
    /// The palette reached its maximum capacity of `u16::MAX as usize + 1` entries.
    PaletteFull,
    /// An RLE stream contained a run with a count of zero.
    RleEmptyRun,
    /// An RLE stream decoded to a total voxel count other than [`CHUNK_VOLUME`].
    RleLengthMismatch { expected: usize, actual: usize },
}

impl fmt::Display for VoxelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfBounds { x, y, z } => write!(
                f,
                "voxel coordinates ({x}, {y}, {z}) out of bounds for chunk size {CHUNK_SIZE}"
            ),
            Self::PaletteFull => write!(f, "voxel palette is full (max {} entries)", u16::MAX),
            Self::RleEmptyRun => write!(f, "RLE stream contains a zero-length run"),
            Self::RleLengthMismatch { expected, actual } => {
                write!(
                    f,
                    "RLE stream decoded to {actual} voxels, expected {expected}"
                )
            }
        }
    }
}

impl std::error::Error for VoxelError {}

/// Bi-directional string palette mapping material names to compact [`VoxelId`]s.
///
/// ID `0` ([`AIR_ID`]) is always pre-registered as `"air"`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoxelPalette {
    entries: Vec<String>,
}

impl Default for VoxelPalette {
    fn default() -> Self {
        Self::new()
    }
}

impl VoxelPalette {
    /// Creates a new palette containing only `"air"` at [`AIR_ID`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: vec!["air".to_owned()],
        }
    }

    /// Returns the existing ID for `name`, or appends a new entry and returns its ID.
    ///
    /// # Errors
    ///
    /// Returns [`VoxelError::PaletteFull`] if inserting a new entry would overflow [`VoxelId`].
    pub fn intern(&mut self, name: &str) -> Result<VoxelId, VoxelError> {
        if let Some(id) = self.id_of(name) {
            return Ok(id);
        }
        let next = self.entries.len();
        if next > usize::from(u16::MAX) {
            return Err(VoxelError::PaletteFull);
        }
        self.entries.push(name.to_owned());
        Ok(next as VoxelId)
    }

    /// Looks up the palette ID for `name`, if registered.
    #[must_use]
    pub fn id_of(&self, name: &str) -> Option<VoxelId> {
        self.entries
            .iter()
            .position(|entry| entry == name)
            .map(|idx| idx as VoxelId)
    }

    /// Looks up the material name for `id`, if registered.
    #[must_use]
    pub fn name_of(&self, id: VoxelId) -> Option<&str> {
        self.entries.get(usize::from(id)).map(String::as_str)
    }

    /// Returns the number of entries in the palette (including `"air"`).
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the palette contains no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns all palette names indexed by [`VoxelId`].
    #[must_use]
    pub fn entries(&self) -> &[String] {
        &self.entries
    }
}

/// Cardinal face direction on a unit voxel cube.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FaceDir {
    /// +X face (east).
    PosX,
    /// -X face (west).
    NegX,
    /// +Y face (up).
    PosY,
    /// -Y face (down).
    NegY,
    /// +Z face (south).
    PosZ,
    /// -Z face (north).
    NegZ,
}

impl FaceDir {
    /// All six cardinal face directions.
    pub const ALL: [Self; 6] = [
        Self::PosX,
        Self::NegX,
        Self::PosY,
        Self::NegY,
        Self::PosZ,
        Self::NegZ,
    ];

    /// Unit integer normal vector pointing outward from the voxel.
    #[must_use]
    pub const fn normal(self) -> [i32; 3] {
        match self {
            Self::PosX => [1, 0, 0],
            Self::NegX => [-1, 0, 0],
            Self::PosY => [0, 1, 0],
            Self::NegY => [0, -1, 0],
            Self::PosZ => [0, 0, 1],
            Self::NegZ => [0, 0, -1],
        }
    }

    /// Unit floating-point normal vector pointing outward from the voxel.
    #[must_use]
    pub const fn normal_vec3(self) -> Vec3 {
        match self {
            Self::PosX => Vec3::X,
            Self::NegX => Vec3::NEG_X,
            Self::PosY => Vec3::Y,
            Self::NegY => Vec3::NEG_Y,
            Self::PosZ => Vec3::Z,
            Self::NegZ => Vec3::NEG_Z,
        }
    }

    /// Local unit-cube corner positions in counter-clockwise winding order when
    /// viewed from outside the face.
    ///
    /// Splitting as triangles `[0, 1, 2]` and `[0, 2, 3]` yields outward normals
    /// matching [`Self::normal_vec3`].
    #[must_use]
    pub const fn corners(self) -> [[f32; 3]; 4] {
        match self {
            Self::PosX => [
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [1.0, 1.0, 1.0],
                [1.0, 0.0, 1.0],
            ],
            Self::NegX => [
                [0.0, 0.0, 1.0],
                [0.0, 1.0, 1.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0],
            ],
            Self::PosY => [
                [0.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
            ],
            Self::NegY => [
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 0.0, 1.0],
                [0.0, 0.0, 1.0],
            ],
            Self::PosZ => [
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 1.0],
                [1.0, 1.0, 1.0],
                [0.0, 1.0, 1.0],
            ],
            Self::NegZ => [
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
            ],
        }
    }

    /// Standard quad UV coordinates matching [`Self::corners`].
    #[must_use]
    pub const fn uvs() -> [[f32; 2]; 4] {
        [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
    }
}

/// A single emitted voxel face quad ready for mesh batching.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaceQuad {
    /// Palette ID of the solid voxel that owns this face.
    pub voxel: VoxelId,
    /// Outward direction of the face.
    pub dir: FaceDir,
    /// Four corner positions in counter-clockwise winding order.
    pub positions: [Vec3; 4],
    /// Outward unit face normal.
    pub normal: Vec3,
    /// Per-corner UV coordinates.
    pub uvs: [[f32; 2]; 4],
    /// Chunk-local integer cell coordinates `(x, y, z)`.
    pub cell: [u8; 3],
}

/// Optional adjacent chunks used to cull faces along chunk boundaries.
#[derive(Clone, Copy, Debug, Default)]
pub struct ChunkNeighbors<'a> {
    pub pos_x: Option<&'a VoxelChunk>,
    pub neg_x: Option<&'a VoxelChunk>,
    pub pos_y: Option<&'a VoxelChunk>,
    pub neg_y: Option<&'a VoxelChunk>,
    pub pos_z: Option<&'a VoxelChunk>,
    pub neg_z: Option<&'a VoxelChunk>,
}

/// A single run in a lossless run-length encoded chunk stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RleRun {
    /// Palette ID repeated in this run.
    pub value: VoxelId,
    /// Number of consecutive voxels (`1..=CHUNK_VOLUME`).
    pub count: u16,
}

/// A 16×16×16 grid of voxel palette IDs stored in Y-major (`x + z*16 + y*256`) order.
///
/// Storing horizontal layers contiguously improves run-length compression ratios
/// on layered terrain data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoxelChunk {
    voxels: Vec<VoxelId>,
}

impl Default for VoxelChunk {
    fn default() -> Self {
        Self::new()
    }
}

impl VoxelChunk {
    /// Creates an empty chunk filled with [`AIR_ID`].
    #[must_use]
    pub fn new() -> Self {
        Self::filled(AIR_ID)
    }

    /// Creates a chunk completely filled with `voxel`.
    #[must_use]
    pub fn filled(voxel: VoxelId) -> Self {
        Self {
            voxels: vec![voxel; CHUNK_VOLUME],
        }
    }

    /// Computes the flat array index for `(x, y, z)`, returning `None` if out of bounds.
    #[must_use]
    pub const fn index(x: usize, y: usize, z: usize) -> Option<usize> {
        if x < CHUNK_SIZE && y < CHUNK_SIZE && z < CHUNK_SIZE {
            Some(x + z * CHUNK_SIZE + y * CHUNK_SIZE * CHUNK_SIZE)
        } else {
            None
        }
    }

    /// Returns the voxel ID at `(x, y, z)`, or `None` if out of bounds.
    #[must_use]
    pub fn get(&self, x: usize, y: usize, z: usize) -> Option<VoxelId> {
        let idx = Self::index(x, y, z)?;
        self.voxels.get(idx).copied()
    }

    /// Sets the voxel ID at `(x, y, z)`.
    ///
    /// # Errors
    ///
    /// Returns [`VoxelError::OutOfBounds`] if any coordinate is `>= CHUNK_SIZE`.
    pub fn set(&mut self, x: usize, y: usize, z: usize, value: VoxelId) -> Result<(), VoxelError> {
        let idx = Self::index(x, y, z).ok_or(VoxelError::OutOfBounds { x, y, z })?;
        self.voxels[idx] = value;
        Ok(())
    }

    /// Fills every cell in the chunk with `value`.
    pub fn fill(&mut self, value: VoxelId) {
        self.voxels.fill(value);
    }

    /// Counts the number of non-air voxels in the chunk.
    #[must_use]
    pub fn solid_count(&self) -> usize {
        self.voxels.iter().filter(|&&id| id != AIR_ID).count()
    }

    /// Returns `true` if every voxel in the chunk is [`AIR_ID`].
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.voxels.iter().all(|&id| id == AIR_ID)
    }

    /// Returns `true` if no voxel in the chunk is [`AIR_ID`].
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.voxels.iter().all(|&id| id != AIR_ID)
    }

    /// Returns the raw flat slice of `CHUNK_VOLUME` voxel IDs in Y-major order.
    #[must_use]
    pub fn as_slice(&self) -> &[VoxelId] {
        &self.voxels
    }

    /// Losslessly compresses the chunk using run-length encoding over the flat slice.
    #[must_use]
    pub fn encode_rle(&self) -> Vec<RleRun> {
        let mut runs = Vec::new();
        let mut iter = self.voxels.iter().copied();
        let Some(mut current) = iter.next() else {
            return runs;
        };
        let mut count: u16 = 1;

        for voxel in iter {
            if voxel == current && count < u16::MAX {
                count += 1;
            } else {
                runs.push(RleRun {
                    value: current,
                    count,
                });
                current = voxel;
                count = 1;
            }
        }
        runs.push(RleRun {
            value: current,
            count,
        });
        runs
    }

    /// Reconstructs a chunk from a run-length encoded slice.
    ///
    /// # Errors
    ///
    /// Returns [`VoxelError::RleEmptyRun`] if any run has `count == 0`, or
    /// [`VoxelError::RleLengthMismatch`] if the decoded length is not [`CHUNK_VOLUME`].
    pub fn decode_rle(runs: &[RleRun]) -> Result<Self, VoxelError> {
        let mut voxels = Vec::with_capacity(CHUNK_VOLUME);
        for run in runs {
            if run.count == 0 {
                return Err(VoxelError::RleEmptyRun);
            }
            let count = usize::from(run.count);
            let next_len = voxels.len().saturating_add(count);
            if next_len > CHUNK_VOLUME {
                return Err(VoxelError::RleLengthMismatch {
                    expected: CHUNK_VOLUME,
                    actual: runs
                        .iter()
                        .map(|r| usize::from(r.count))
                        .fold(0usize, usize::saturating_add),
                });
            }
            voxels.resize(next_len, run.value);
        }
        if voxels.len() != CHUNK_VOLUME {
            return Err(VoxelError::RleLengthMismatch {
                expected: CHUNK_VOLUME,
                actual: voxels.len(),
            });
        }
        Ok(Self { voxels })
    }

    /// Emits all exposed face quads in chunk-local space without external neighbors.
    #[must_use]
    pub fn emit_quads(&self) -> Vec<FaceQuad> {
        self.emit_quads_with_offset(Vec3::ZERO, ChunkNeighbors::default())
    }

    /// Emits all exposed face quads in chunk-local space, culling faces occluded by
    /// adjacent chunks in `neighbors`.
    #[must_use]
    pub fn emit_quads_with_neighbors(&self, neighbors: ChunkNeighbors<'_>) -> Vec<FaceQuad> {
        self.emit_quads_with_offset(Vec3::ZERO, neighbors)
    }

    /// Emits all exposed face quads translated by `origin`, culling any face whose
    /// neighboring voxel (inside this chunk or in `neighbors`) is non-air.
    #[must_use]
    pub fn emit_quads_with_offset(
        &self,
        origin: Vec3,
        neighbors: ChunkNeighbors<'_>,
    ) -> Vec<FaceQuad> {
        let mut quads = Vec::new();
        let uvs = FaceDir::uvs();

        for y in 0..CHUNK_SIZE {
            for z in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    let voxel = self.voxels[x + z * CHUNK_SIZE + y * CHUNK_SIZE * CHUNK_SIZE];
                    if voxel == AIR_ID {
                        continue;
                    }
                    let base = origin + Vec3::new(x as f32, y as f32, z as f32);
                    for dir in FaceDir::ALL {
                        let [nx, ny, nz] = dir.normal();
                        if self.neighbor_voxel(
                            x as i32 + nx,
                            y as i32 + ny,
                            z as i32 + nz,
                            neighbors,
                        ) != AIR_ID
                        {
                            continue;
                        }
                        let corners = dir.corners();
                        let positions = [
                            base + Vec3::from_array(corners[0]),
                            base + Vec3::from_array(corners[1]),
                            base + Vec3::from_array(corners[2]),
                            base + Vec3::from_array(corners[3]),
                        ];
                        quads.push(FaceQuad {
                            voxel,
                            dir,
                            positions,
                            normal: dir.normal_vec3(),
                            uvs,
                            cell: [x as u8, y as u8, z as u8],
                        });
                    }
                }
            }
        }
        quads
    }

    fn neighbor_voxel(&self, x: i32, y: i32, z: i32, neighbors: ChunkNeighbors<'_>) -> VoxelId {
        let max = CHUNK_SIZE as i32;
        if x < 0 {
            return neighbors
                .neg_x
                .and_then(|c| c.get(CHUNK_SIZE - 1, y as usize, z as usize))
                .unwrap_or(AIR_ID);
        }
        if x >= max {
            return neighbors
                .pos_x
                .and_then(|c| c.get(0, y as usize, z as usize))
                .unwrap_or(AIR_ID);
        }
        if y < 0 {
            return neighbors
                .neg_y
                .and_then(|c| c.get(x as usize, CHUNK_SIZE - 1, z as usize))
                .unwrap_or(AIR_ID);
        }
        if y >= max {
            return neighbors
                .pos_y
                .and_then(|c| c.get(x as usize, 0, z as usize))
                .unwrap_or(AIR_ID);
        }
        if z < 0 {
            return neighbors
                .neg_z
                .and_then(|c| c.get(x as usize, y as usize, CHUNK_SIZE - 1))
                .unwrap_or(AIR_ID);
        }
        if z >= max {
            return neighbors
                .pos_z
                .and_then(|c| c.get(x as usize, y as usize, 0))
                .unwrap_or(AIR_ID);
        }
        self.voxels[x as usize + z as usize * CHUNK_SIZE + y as usize * CHUNK_SIZE * CHUNK_SIZE]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_registers_air_and_interns_ids() {
        let mut palette = VoxelPalette::new();
        assert_eq!(palette.id_of("air"), Some(AIR_ID));
        assert_eq!(palette.name_of(AIR_ID), Some("air"));
        assert_eq!(palette.len(), 1);

        let stone = palette.intern("stone").unwrap();
        let dirt = palette.intern("dirt").unwrap();
        assert_eq!(stone, 1);
        assert_eq!(dirt, 2);
        assert_eq!(palette.intern("stone").unwrap(), stone);
        assert_eq!(palette.name_of(dirt), Some("dirt"));
        assert_eq!(palette.name_of(99), None);
        assert_eq!(palette.len(), 3);
    }

    #[test]
    fn get_set_and_bounds_checking() {
        let mut chunk = VoxelChunk::new();
        assert!(chunk.is_empty());
        assert_eq!(chunk.solid_count(), 0);

        chunk.set(3, 5, 7, 42).unwrap();
        assert_eq!(chunk.get(3, 5, 7), Some(42));
        assert_eq!(chunk.solid_count(), 1);
        assert!(!chunk.is_empty());
        assert!(!chunk.is_full());

        assert_eq!(
            chunk.set(CHUNK_SIZE, 0, 0, 1),
            Err(VoxelError::OutOfBounds {
                x: CHUNK_SIZE,
                y: 0,
                z: 0
            })
        );
        assert_eq!(chunk.get(0, CHUNK_SIZE, 0), None);
    }

    #[test]
    fn single_voxel_emits_six_outward_quads() {
        let mut chunk = VoxelChunk::new();
        chunk.set(4, 4, 4, 1).unwrap();

        let quads = chunk.emit_quads();
        assert_eq!(quads.len(), 6);
        for quad in &quads {
            assert_eq!(quad.voxel, 1);
            assert_eq!(quad.cell, [4, 4, 4]);
            let e1 = quad.positions[1] - quad.positions[0];
            let e2 = quad.positions[2] - quad.positions[0];
            let winding_normal = e1.cross(e2).normalize();
            assert!(
                (winding_normal - quad.normal).length() < 1e-5,
                "winding normal {winding_normal:?} != face normal {:?} for {:?}",
                quad.normal,
                quad.dir
            );
        }
    }

    #[test]
    fn adjacent_voxels_cull_shared_face() {
        let mut chunk = VoxelChunk::new();
        chunk.set(4, 4, 4, 1).unwrap();
        chunk.set(5, 4, 4, 2).unwrap();

        let quads = chunk.emit_quads();
        assert_eq!(quads.len(), 10);
        assert!(
            !quads
                .iter()
                .any(|q| q.cell == [4, 4, 4] && q.dir == FaceDir::PosX)
        );
        assert!(
            !quads
                .iter()
                .any(|q| q.cell == [5, 4, 4] && q.dir == FaceDir::NegX)
        );
    }

    #[test]
    fn full_chunk_emits_only_outer_shell() {
        let chunk = VoxelChunk::filled(1);
        assert!(chunk.is_full());
        // 6 faces * 16 * 16 = 1536 quads
        let quads = chunk.emit_quads();
        assert_eq!(quads.len(), 6 * CHUNK_SIZE * CHUNK_SIZE);
    }

    #[test]
    fn neighbor_chunks_cull_boundary_faces() {
        let center = VoxelChunk::filled(1);
        let neighbor = VoxelChunk::filled(2);

        let quads = center.emit_quads_with_neighbors(ChunkNeighbors {
            pos_x: Some(&neighbor),
            neg_x: Some(&neighbor),
            pos_y: Some(&neighbor),
            neg_y: Some(&neighbor),
            pos_z: Some(&neighbor),
            neg_z: Some(&neighbor),
        });
        assert!(quads.is_empty());

        let one_side = center.emit_quads_with_neighbors(ChunkNeighbors {
            pos_x: Some(&neighbor),
            ..ChunkNeighbors::default()
        });
        assert_eq!(one_side.len(), 5 * CHUNK_SIZE * CHUNK_SIZE);
    }

    #[test]
    fn rle_roundtrip_empty_full_and_mixed() {
        let empty = VoxelChunk::new();
        let runs = empty.encode_rle();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].value, AIR_ID);
        assert_eq!(usize::from(runs[0].count), CHUNK_VOLUME);
        assert_eq!(VoxelChunk::decode_rle(&runs).unwrap(), empty);

        let full = VoxelChunk::filled(7);
        let runs = full.encode_rle();
        assert_eq!(runs.len(), 1);
        assert_eq!(VoxelChunk::decode_rle(&runs).unwrap(), full);

        let mut mixed = VoxelChunk::new();
        for y in 0..8 {
            for z in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    let id = if y < 6 { 1 } else { 2 };
                    mixed.set(x, y, z, id).unwrap();
                }
            }
        }
        mixed.set(1, 9, 2, 3).unwrap();
        mixed.set(15, 15, 15, 9).unwrap();

        let encoded = mixed.encode_rle();
        assert!(encoded.len() < 10);
        let decoded = VoxelChunk::decode_rle(&encoded).unwrap();
        assert_eq!(decoded, mixed);
    }

    #[test]
    fn rle_rejects_invalid_streams() {
        assert_eq!(
            VoxelChunk::decode_rle(&[RleRun { value: 0, count: 0 }]),
            Err(VoxelError::RleEmptyRun)
        );
        assert_eq!(
            VoxelChunk::decode_rle(&[RleRun {
                value: 1,
                count: 100
            }]),
            Err(VoxelError::RleLengthMismatch {
                expected: CHUNK_VOLUME,
                actual: 100
            })
        );
        assert_eq!(
            VoxelChunk::decode_rle(&[
                RleRun {
                    value: 1,
                    count: CHUNK_VOLUME as u16
                },
                RleRun { value: 2, count: 1 }
            ]),
            Err(VoxelError::RleLengthMismatch {
                expected: CHUNK_VOLUME,
                actual: CHUNK_VOLUME + 1
            })
        );
    }

    #[test]
    fn offset_translates_quad_positions() {
        let mut chunk = VoxelChunk::new();
        chunk.set(0, 0, 0, 1).unwrap();
        let origin = Vec3::new(16.0, 32.0, -16.0);
        let quads = chunk.emit_quads_with_offset(origin, ChunkNeighbors::default());
        assert_eq!(quads.len(), 6);
        for quad in &quads {
            for pos in quad.positions {
                assert!(pos.x >= 16.0 && pos.x <= 17.0);
                assert!(pos.y >= 32.0 && pos.y <= 33.0);
                assert!(pos.z >= -16.0 && pos.z <= -15.0);
            }
        }
    }

    #[test]
    fn serde_roundtrip_for_chunk_and_palette() {
        let mut palette = VoxelPalette::new();
        let grass = palette.intern("grass").unwrap();
        let mut chunk = VoxelChunk::new();
        chunk.set(2, 3, 4, grass).unwrap();

        let pal_json = serde_json::to_string(&palette).unwrap();
        let pal_back: VoxelPalette = serde_json::from_str(&pal_json).unwrap();
        assert_eq!(pal_back, palette);

        let chunk_json = serde_json::to_string(&chunk).unwrap();
        let chunk_back: VoxelChunk = serde_json::from_str(&chunk_json).unwrap();
        assert_eq!(chunk_back, chunk);
    }
}
