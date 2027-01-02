//! One bounded worker cooks endpoint-preserving LODs; render thread never waits.
use crate::{gltf_import::ImportedMesh, next_02_mesh_lod::IndexLods};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
/// Models that may wait. A level loads them faster than one worker simplifies them.
const QUEUE: usize = 32;
pub(crate) struct Cook {
    jobs: SyncSender<(String, u64, ImportedMesh)>,
    results: Receiver<(String, u64, IndexLods)>,
}
impl Cook {
    pub fn new() -> Option<Self> {
        let (jobs, rx) = sync_channel::<(String, u64, ImportedMesh)>(QUEUE);
        let (tx, results) = sync_channel(2);
        std::thread::Builder::new()
            .name("Cairn bounded mesh LOD cook".into())
            .spawn(move || {
                while let Ok((path, rev, mesh)) = rx.recv() {
                    if let Ok(lods) = IndexLods::cook(&mesh)
                        && (lods.ranges.level_count() > 1 || lods.ranges.has_clusters())
                        && tx.send((path, rev, lods)).is_err()
                    {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self { jobs, results })
    }
    pub fn submit(&self, path: &str, revision: u64, mut mesh: ImportedMesh) {
        // Workers only need existing geometry streams. Never retain textures or full source GLB.
        mesh.images.clear();
        let _ = self.jobs.try_send((path.into(), revision, mesh));
    }
    pub fn pop(&self) -> Option<(String, u64, IndexLods)> {
        self.results.try_recv().ok()
    }
}
