//! Procedural content: terrain landscapes, cities, dungeons, and voxel chunks.

pub mod landscape;
pub mod procedural_city;
pub mod procedural_dungeon;
pub mod voxel_chunk;
pub mod voxel_glb;
pub mod voxel_runtime;
pub mod voxel_terrain;
pub mod voxel_world;

pub use landscape::Landscape;

pub mod next_13_biome_world;
pub mod next_14_hydrology;
pub mod next_15_shallow_water;
pub mod next_16_water_lod;
pub mod next_18_voxel_structure;
pub mod next_19_structural_support;
pub mod next_20_world_journal;
pub mod next_21_poi_placement;
pub mod next_22_terrain_distance;
pub mod world_simulation;
