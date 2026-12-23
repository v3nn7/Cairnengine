//! Versioned write-ahead journal for the CPU terrain runtime.
//!
//! One durable revision per non-empty batch. A reader stages a fresh runtime under
//! a shared file lock. It returns only after validating the entire requested prefix.
//! See README.md for the on-disk contract, checkpoint rotation and error recovery.

mod storage;
#[cfg(test)]
mod tests;

use crate::{
    voxel_runtime::{TerrainFrame, TerrainRuntime},
    voxel_world::{ChunkPos, VoxelEdit, VoxelWorldSave, WorldError},
};
use std::{error::Error, fmt, fs::File, io, path::Path};

/// Independent of the terrain generator and of transient chunk payload versions.
pub const FORMAT_VERSION: u16 = 1;
pub const MAX_BATCH_EDITS: usize = 65_536;

/// A normal sparse save plus its durable revision. A plain save starts at revision zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub revision: u64,
    pub world: VoxelWorldSave,
}

impl From<VoxelWorldSave> for Checkpoint {
    fn from(world: VoxelWorldSave) -> Self {
        Self { revision: 0, world }
    }
}

#[derive(Debug)]
pub enum JournalError {
    Io(io::Error),
    Json(serde_json::Error),
    World(WorldError),
    BadMagic,
    UnsupportedFormat(u16),
    TooLarge,
    Truncated {
        last_good: Option<u64>,
    },
    Checksum(u64),
    InvalidBatch(u64),
    RevisionMismatch {
        expected: u64,
        actual: u64,
    },
    RevisionUnavailable(u64),
    RevisionOverflow,
    StaleWriter,
    /// Both the append and rollback failed. Reopen and inspect before retrying.
    UncertainCommit {
        write: io::Error,
        rollback: io::Error,
    },
}

impl fmt::Display for JournalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::Json(e) => e.fmt(f),
            Self::World(e) => e.fmt(f),
            Self::BadMagic => write!(f, "unrecognized voxel journal"),
            Self::UnsupportedFormat(v) => write!(f, "unsupported voxel journal format {v}"),
            Self::TooLarge => write!(f, "voxel journal record exceeds its size limit"),
            Self::Truncated { last_good } => {
                write!(f, "incomplete voxel journal after {last_good:?}")
            }
            Self::Checksum(v) => write!(f, "checksum mismatch at voxel revision {v}"),
            Self::InvalidBatch(v) => write!(f, "invalid voxel batch at revision {v}"),
            Self::RevisionMismatch { expected, actual } => {
                write!(f, "expected voxel revision {expected}, got {actual}")
            }
            Self::RevisionUnavailable(v) => write!(f, "voxel revision {v} is unavailable"),
            Self::RevisionOverflow => write!(f, "voxel journal revision exhausted"),
            Self::StaleWriter => write!(f, "voxel journal changed on disk, reopen before editing"),
            Self::UncertainCommit { write, rollback } => {
                write!(
                    f,
                    "voxel journal write failed ({write}) and rollback failed ({rollback})"
                )
            }
        }
    }
}

impl Error for JournalError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Json(e) => Some(e),
            Self::World(e) => Some(e),
            Self::UncertainCommit { write, .. } => Some(write),
            _ => None,
        }
    }
}

impl From<io::Error> for JournalError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<serde_json::Error> for JournalError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}
impl From<WorldError> for JournalError {
    fn from(error: WorldError) -> Self {
        Self::World(error)
    }
}

type Result<T> = std::result::Result<T, JournalError>;

/// The runtime stays encapsulated so logical edits cannot bypass the journal.
pub struct WorldJournal {
    file: File,
    head: storage::Head,
    runtime: TerrainRuntime,
}

impl WorldJournal {
    /// Create a new file in an existing directory. Never replace an existing save.
    /// Pass a VoxelWorld::snapshot() or rotate a journal using its checkpoint().
    pub fn create(path: impl AsRef<Path>, base: impl Into<Checkpoint>) -> Result<Self> {
        let Checkpoint { revision, world } = base.into();
        let runtime = TerrainRuntime::from_snapshot(world)?;
        let (file, head) = storage::create(path.as_ref(), revision, &runtime.snapshot())?;
        Ok(Self {
            file,
            head,
            runtime,
        })
    }

    /// Verify and replay through EOF before exposing an editable runtime.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let file = File::options().read(true).write(true).open(path)?;
        let (runtime, head) = storage::read(&file, None)?;
        Ok(Self {
            file,
            head,
            runtime,
        })
    }

    /// Read-only replay. None requires a clean EOF. Some(v) verifies exactly
    /// through revision v, so a damaged later tail cannot hide a good checkpoint.
    pub fn replay(path: impl AsRef<Path>, through: Option<u64>) -> Result<Checkpoint> {
        let (runtime, head) = storage::read(&File::open(path)?, through)?;
        Ok(Checkpoint {
            revision: head.revision,
            world: runtime.snapshot(),
        })
    }

    #[must_use]
    pub fn revision(&self) -> u64 {
        self.head.revision
    }

    #[must_use]
    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            revision: self.revision(),
            world: self.runtime.snapshot(),
        }
    }

    #[must_use]
    pub fn runtime(&self) -> &TerrainRuntime {
        &self.runtime
    }

    /// Keep the normal streaming and cooking budgets, resident chunks and dirty queue.
    pub fn tick(
        &mut self,
        focus: ChunkPos,
        horizontal: u8,
        vertical: u8,
        stream_budget: usize,
        cook_budget: usize,
    ) -> std::result::Result<TerrainFrame, WorldError> {
        self.runtime
            .tick(focus, horizontal, vertical, stream_budget, cook_budget)
    }

    /// Reject duplicate coordinates, skip unchanged cells and commit the rest
    /// together. Returns the unchanged revision for an empty or all-no-op batch.
    /// A successful sync precedes every live edit, even on resident chunk borders.
    pub fn commit(&mut self, expected: u64, edits: &[VoxelEdit]) -> Result<u64> {
        if expected != self.revision() {
            return Err(JournalError::RevisionMismatch {
                expected,
                actual: self.revision(),
            });
        }
        if edits.len() > MAX_BATCH_EDITS {
            return Err(JournalError::TooLarge);
        }
        let mut batch = edits.to_vec();
        batch.sort_unstable_by_key(|edit| edit.position);
        if let Some(pair) = batch
            .windows(2)
            .find(|pair| pair[0].position == pair[1].position)
        {
            return Err(WorldError::DuplicateEdit(pair[0].position).into());
        }
        batch.retain(|edit| self.runtime.world().voxel(edit.position) != edit.value);
        self.head = storage::append(&self.file, self.head, &batch)?;
        apply(&mut self.runtime, &batch);
        Ok(self.revision())
    }
}

fn apply(runtime: &mut TerrainRuntime, edits: &[VoxelEdit]) {
    for edit in edits {
        runtime.set_voxel(edit.position, edit.value);
    }
}
