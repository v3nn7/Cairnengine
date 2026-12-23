//! Ordered local gameplay transactions for a streamed world's authored timeline.
//! Structures retain identity for this session; a voxel journal alone is not an ownership database.
use super::EditConfig;
use anyhow::{Context, Result, anyhow, ensure};
use cairn_procedural::{
    next_18_voxel_structure::{Footing, Structure},
    next_20_world_journal::MAX_BATCH_EDITS,
    voxel_world::VoxelEdit,
    world_simulation::{EditResult, WorldSimulation},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, num::NonZeroU64};

type Cell = [i32; 3];
const MAX_EVENTS: usize = 4096;
const MAX_PIECE_CELLS: usize = 4096;
const MAX_LIVE_CELLS: usize = 65_536;

#[derive(Default, Copy, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Contact {
    #[default]
    Base,
    EveryColumn,
    Free,
}
impl From<Contact> for Footing {
    fn from(contact: Contact) -> Self {
        match contact {
            Contact::Base => Self::Base,
            Contact::EveryColumn => Self::EveryColumn,
            Contact::Free => Self::Free,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Place {
        piece: Structure,
        #[serde(default)]
        footing: Contact,
    },
    Replace {
        piece: Structure,
        #[serde(default)]
        footing: Contact,
    },
    Remove,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PieceEvent {
    #[serde(default)]
    frame: u32,
    id: NonZeroU64,
    action: Action,
}

struct Owned {
    piece: Structure,
    cells: Vec<Cell>,
}

#[derive(Default)]
struct FrameEdits {
    voxels: Vec<VoxelEdit>,
    pieces: Vec<PieceEvent>,
}

#[derive(Default)]
pub(super) struct Timeline {
    pending: BTreeMap<u32, FrameEdits>,
    pieces: BTreeMap<NonZeroU64, Owned>,
    // Raw edits may not claim or silently invalidate a placed piece, even when the material matches.
    owners: BTreeMap<Cell, NonZeroU64>,
    applied: Vec<Value>,
}

impl Timeline {
    pub(super) fn new(
        voxels: Vec<EditConfig>,
        pieces: Vec<PieceEvent>,
        frames: u32,
    ) -> Result<Self> {
        ensure!(pieces.len() <= MAX_EVENTS, "too many structure events");
        ensure!(
            voxels.len() <= MAX_BATCH_EDITS,
            "too many authored voxel edits"
        );
        let mut res = Self::default();
        for edit in voxels {
            ensure!(edit.frame < frames, "edit frame is outside simulation");
            res.pending
                .entry(edit.frame)
                .or_default()
                .voxels
                .push(VoxelEdit {
                    position: edit.position,
                    value: edit.value,
                });
        }
        for event in pieces {
            ensure!(
                event.frame < frames,
                "structure frame is outside simulation"
            );
            if let Action::Place { piece, .. } | Action::Replace { piece, .. } = &event.action {
                ensure!(
                    piece.footprint()?.cells.len() <= MAX_PIECE_CELLS,
                    "structure exceeds {MAX_PIECE_CELLS} cells"
                );
            }
            res.pending
                .entry(event.frame)
                .or_default()
                .pieces
                .push(event);
        }
        ensure!(
            res.pending.len() <= MAX_EVENTS,
            "too many distinct edit frames"
        );
        Ok(res)
    }

    /// An individual operation publishes its ownership changes only after the same successful
    /// journal/terrain transaction as water, collision, POI and support. Raw edits precede
    /// ordered structure events on one frame. No unsupported cluster is implicitly deleted.
    pub(super) fn apply(&mut self, world: &mut WorldSimulation, frame: u32) -> Result<()> {
        let Some(edits) = self.pending.remove(&frame) else {
            return Ok(());
        };
        if !edits.voxels.is_empty() {
            for e in &edits.voxels {
                ensure!(
                    !self.owners.contains_key(&e.position),
                    "voxel {:?} belongs to a structure; replace or remove its ID first",
                    e.position
                );
            }
            let tx = world
                .edit(world.revision(), &edits.voxels)
                .map_err(|e| anyhow!("voxel edit at frame {frame}: {e}"))?;
            self.record(frame, "voxel_edit", None, tx);
        }
        for PieceEvent { id, action, .. } in edits.pieces {
            let old = self.pieces.get(&id);
            let (op, next, contact) = match action {
                Action::Place { piece, footing } => {
                    ensure!(old.is_none(), "structure {id} already exists");
                    ("place", Some(piece), footing)
                }
                Action::Replace { piece, footing } => {
                    ensure!(old.is_some(), "cannot replace unknown structure {id}");
                    ("replace", Some(piece), footing)
                }
                Action::Remove => {
                    ensure!(old.is_some(), "cannot remove unknown structure {id}");
                    ("remove", None, Contact::Free)
                }
            };
            let cells = next
                .as_ref()
                .map(Structure::footprint)
                .transpose()?
                .map(|p| p.cells.into_keys().collect::<Vec<_>>())
                .unwrap_or_default();
            ensure!(
                self.owners.len() - old.map_or(0, |p| p.cells.len()) + cells.len()
                    <= MAX_LIVE_CELLS,
                "live structure cell capacity exceeded"
            );
            for c in &cells {
                ensure!(
                    self.owners.get(c).is_none_or(|owner| *owner == id),
                    "cell {c:?} belongs to a different structure"
                );
            }
            let tx = world
                .replace_structure(
                    world.revision(),
                    old.map(|v| &v.piece),
                    next.as_ref(),
                    contact.into(),
                )
                .map_err(|e| anyhow!(e.to_string()))
                .with_context(|| format!("{op} structure {id} at frame {frame}"))?;
            if let Some(old) = self.pieces.remove(&id) {
                for c in old.cells {
                    self.owners.remove(&c);
                }
            }
            if let Some(piece) = next {
                for &c in &cells {
                    self.owners.insert(c, id);
                }
                self.pieces.insert(id, Owned { piece, cells });
            }
            self.record(frame, op, Some(id), tx);
        }
        Ok(())
    }

    fn record(&mut self, frame: u32, action: &str, id: Option<NonZeroU64>, tx: EditResult) {
        self.applied.push(json!({"frame":frame, "action":action, "id":id.map(NonZeroU64::get),
            "revision":tx.revision, "changed":tx.changed, "support_checked":tx.support.checked,
            "unsupported_clusters":tx.support.unsupported.len(),
            "unsupported_cells":tx.support.unsupported.iter().map(|c|c.members.len()).sum::<usize>(),
            "lost_support_clusters":tx.support.unsupported.iter().filter(|c|c.lost_support).count()}));
    }

    pub(super) fn report(self) -> Option<Value> {
        if self.applied.is_empty() {
            return None;
        }
        Some(
            json!({"transactions":self.applied, "active":self.pieces.iter().map(|(id,p)|
            json!({"id":id.get(),"anchor":p.piece.pose.anchor,"yaw":p.piece.pose.yaw,"cells":p.cells.len()})).collect::<Vec<_>>()}),
        )
    }
}
