use super::*;
use crate::{
    voxel_chunk::AIR_ID,
    voxel_terrain::{STONE, base_voxel},
    voxel_world::VoxelWorld,
};
use std::{
    fs,
    path::PathBuf,
    sync::{
        Barrier,
        atomic::{AtomicU64, Ordering},
    },
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "cairn-voxel-journal-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> PathBuf {
        self.0.join("world.journal")
    }

    fn create(&self) -> WorldJournal {
        WorldJournal::create(self.path(), VoxelWorld::new(17).snapshot()).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.path());
        let _ = fs::remove_dir(&self.0);
    }
}

fn edit(position: [i32; 3], value: u16) -> VoxelEdit {
    VoxelEdit { position, value }
}

#[test]
fn replay_matches_sparse_snapshot_at_each_revision_and_after_restart() {
    let dir = Scratch::new();
    let seed = u64::MAX;
    let far = [i32::MIN, i32::MAX, -17];
    let pit = [-1, -100, 16];
    let mut world = VoxelWorld::new(seed);
    world.set_voxel(far, u16::MAX);
    let base = world.snapshot();
    let first = {
        let mut journal = WorldJournal::create(dir.path(), base.clone()).unwrap();
        let changes = [edit(pit, AIR_ID), edit([20, 100, -1], 401)];
        assert_eq!(journal.commit(0, &changes).unwrap(), 1);
        for e in changes {
            world.set_voxel(e.position, e.value);
        }
        assert_eq!(journal.runtime().snapshot(), world.snapshot());
        journal.checkpoint()
    };
    let mut resumed = WorldJournal::open(dir.path()).unwrap();
    assert_eq!(resumed.checkpoint(), first);
    let restores = [far, pit].map(|p| edit(p, base_voxel(seed, p)));
    assert_eq!(resumed.commit(1, &restores).unwrap(), 2);
    for e in restores {
        world.set_voxel(e.position, e.value);
    }
    assert_eq!(world.snapshot().edits.len(), 1);
    assert_eq!(
        WorldJournal::replay(dir.path(), Some(0)).unwrap().world,
        base
    );
    assert_eq!(WorldJournal::replay(dir.path(), Some(1)).unwrap(), first);
    let latest = WorldJournal::replay(dir.path(), None).unwrap();
    assert_eq!(latest.world, world.snapshot());
    assert_eq!(latest, resumed.checkpoint());
    assert_eq!(
        VoxelWorld::from_snapshot(latest.world)
            .unwrap()
            .resident_len(),
        0
    );
    assert!(matches!(
        WorldJournal::replay(dir.path(), Some(3)),
        Err(JournalError::RevisionUnavailable(3))
    ));
}

#[test]
fn no_ops_conflicts_and_invalid_batches_leave_disk_and_world_unchanged() {
    let dir = Scratch::new();
    let mut journal = dir.create();
    let unchanged = edit([-1, 80, 0], AIR_ID);
    let before = fs::read(dir.path()).unwrap();
    assert_eq!(journal.commit(0, &[]).unwrap(), 0);
    assert_eq!(journal.commit(0, &[unchanged]).unwrap(), 0);
    assert!(matches!(
        journal.commit(1, &[edit([0; 3], 7)]),
        Err(JournalError::RevisionMismatch {
            expected: 1,
            actual: 0
        })
    ));
    assert!(matches!(
        journal.commit(0, &[unchanged, edit(unchanged.position, 99)]),
        Err(JournalError::World(WorldError::DuplicateEdit(_)))
    ));
    assert!(matches!(
        journal.commit(0, &vec![unchanged; MAX_BATCH_EDITS + 1]),
        Err(JournalError::TooLarge)
    ));
    assert_eq!(fs::read(dir.path()).unwrap(), before);
    assert!(journal.runtime().snapshot().edits.is_empty());
    assert_eq!(journal.revision(), 0);
}

#[test]
fn unordered_independent_edits_have_canonical_bytes_and_skip_no_ops() {
    let a = Scratch::new();
    let b = Scratch::new();
    let x = edit([i32::MAX, -64, 0], 9);
    let y = edit([-16, 100, 0], 13);
    a.create()
        .commit(0, &[x, edit([9, 80, 3], AIR_ID), y])
        .unwrap();
    b.create().commit(0, &[y, x]).unwrap();
    assert_eq!(fs::read(a.path()).unwrap(), fs::read(b.path()).unwrap());
    assert_eq!(
        WorldJournal::replay(a.path(), None)
            .unwrap()
            .world
            .edits
            .len(),
        2
    );
}

#[test]
fn checkpoint_rotation_preserves_revision_and_handles_exhaustion() {
    let dir = Scratch::new();
    let rotated = Scratch::new();
    let base = Checkpoint {
        revision: u64::MAX - 1,
        world: VoxelWorld::new(12).snapshot(),
    };
    let mut journal = WorldJournal::create(dir.path(), base).unwrap();
    let p = [3, 100, 3];
    journal.commit(u64::MAX - 1, &[edit(p, 22)]).unwrap();
    let mut next = WorldJournal::create(rotated.path(), journal.checkpoint()).unwrap();
    assert_eq!(next.revision(), u64::MAX);
    assert_eq!(next.commit(u64::MAX, &[edit(p, 22)]).unwrap(), u64::MAX);
    assert!(matches!(
        next.commit(u64::MAX, &[edit(p, 23)]),
        Err(JournalError::RevisionOverflow)
    ));
    assert!(matches!(
        WorldJournal::replay(rotated.path(), Some(u64::MAX - 1)),
        Err(JournalError::RevisionUnavailable(_))
    ));
    assert_eq!(
        WorldJournal::replay(rotated.path(), None).unwrap(),
        journal.checkpoint()
    );
}

#[test]
fn invalid_snapshots_and_create_collisions_do_not_replace_saves() {
    let dir = Scratch::new();
    let mut bad = VoxelWorld::new(4).snapshot();
    bad.generator_version += 1;
    assert!(matches!(
        WorldJournal::create(dir.path(), bad),
        Err(JournalError::World(WorldError::UnsupportedGenerator(_)))
    ));
    let mut bad = VoxelWorld::new(4).snapshot();
    bad.edits = vec![edit([0; 3], 44); 2];
    assert!(matches!(
        WorldJournal::create(dir.path(), bad),
        Err(JournalError::World(WorldError::DuplicateEdit(_)))
    ));
    assert!(!dir.path().exists());
    let journal = dir.create();
    assert!(WorldJournal::create(dir.path(), VoxelWorld::new(555).snapshot()).is_err());
    assert_eq!(
        WorldJournal::replay(dir.path(), None).unwrap(),
        journal.checkpoint()
    );
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[test]
fn a_torn_tail_fails_closed_but_an_explicit_prefix_can_be_recovered() {
    let dir = Scratch::new();
    let mut journal = dir.create();
    let p = [-2, 90, -12];
    journal.commit(0, &[edit(p, 10)]).unwrap();
    let good = journal.checkpoint();
    let boundary = fs::metadata(dir.path()).unwrap().len() as usize;
    journal
        .commit(1, &[edit(p, 11), edit([1, 80, 0], 7)])
        .unwrap();
    drop(journal);
    let full = fs::read(dir.path()).unwrap();
    for cut in [
        0,
        9,
        10,
        13,
        boundary - 1,
        boundary + 1,
        boundary + 12,
        full.len() - 1,
    ] {
        fs::write(dir.path(), &full[..cut]).unwrap();
        assert!(matches!(
            WorldJournal::open(dir.path()),
            Err(JournalError::Truncated { .. })
        ));
        if cut > boundary {
            assert!(matches!(
                WorldJournal::replay(dir.path(), None),
                Err(JournalError::Truncated { last_good: Some(1) })
            ));
            assert_eq!(WorldJournal::replay(dir.path(), Some(1)).unwrap(), good);
        }
        assert_eq!(fs::read(dir.path()).unwrap(), full[..cut]);
    }
}

#[test]
fn damaged_header_oversize_and_valid_json_bit_flip_are_rejected() {
    let dir = Scratch::new();
    dir.create().commit(0, &[edit([0, 100, 0], 98)]).unwrap();
    let full = fs::read(dir.path()).unwrap();
    let mut damaged = full.clone();
    damaged[0] ^= 1;
    fs::write(dir.path(), &damaged).unwrap();
    assert!(matches!(
        WorldJournal::open(dir.path()),
        Err(JournalError::BadMagic)
    ));
    let mut damaged = full.clone();
    damaged[8..10].copy_from_slice(&(FORMAT_VERSION + 1).to_le_bytes());
    fs::write(dir.path(), &damaged).unwrap();
    assert!(matches!(
        WorldJournal::open(dir.path()),
        Err(JournalError::UnsupportedFormat(_))
    ));
    let mut damaged = full.clone();
    damaged[18..22].copy_from_slice(&u32::MAX.to_le_bytes());
    fs::write(dir.path(), &damaged).unwrap();
    assert!(matches!(
        WorldJournal::open(dir.path()),
        Err(JournalError::TooLarge)
    ));
    let mut damaged = full;
    let index = damaged.windows(2).rposition(|w| w == b"98").unwrap();
    damaged[index] = b'8';
    fs::write(dir.path(), damaged).unwrap();
    assert!(matches!(
        WorldJournal::replay(dir.path(), None),
        Err(JournalError::Checksum(1))
    ));
}

#[test]
fn resident_face_edits_invalidate_exactly_two_cooked_chunks() {
    let dir = Scratch::new();
    let mut journal = dir.create();
    let focus = [0, -10, 0];
    let p = [15, -153, 6];
    assert_eq!(journal.tick(focus, 1, 0, 9, 9).unwrap().replaced.len(), 9);
    assert_eq!(journal.runtime().world().voxel(p), STONE);
    journal.commit(0, &[edit(p, AIR_ID)]).unwrap();
    assert_eq!(journal.runtime().world().resident_len(), 9);
    assert_eq!(journal.runtime().world().dirty_len(), 2);
    let frame = journal.tick(focus, 1, 0, 0, 2).unwrap();
    let chunks: Vec<_> = frame.replaced.iter().map(|c| c.coord).collect();
    assert_eq!(chunks, [focus, [1, -10, 0]]);
    assert_eq!(journal.revision(), 1);
    let loaded = WorldJournal::open(dir.path()).unwrap();
    assert_eq!(loaded.runtime().world().voxel(p), AIR_ID);
    assert_eq!(loaded.runtime().world().resident_len(), 0);
}

#[test]
fn stale_writer_cannot_overwrite_or_accept_no_op_against_old_head() {
    let dir = Scratch::new();
    let mut owner = dir.create();
    let mut stale = WorldJournal::open(dir.path()).unwrap();
    let prior = stale.checkpoint();
    owner.commit(0, &[edit([-1, 80, 2], 8)]).unwrap();
    assert!(matches!(
        stale.commit(0, &[edit([0, 80, 2], 9)]),
        Err(JournalError::StaleWriter)
    ));
    assert!(matches!(
        stale.commit(0, &[]),
        Err(JournalError::StaleWriter)
    ));
    assert_eq!(stale.checkpoint(), prior);
    assert_eq!(
        WorldJournal::replay(dir.path(), None).unwrap(),
        owner.checkpoint()
    );
}

#[test]
fn concurrent_readers_only_observe_whole_batches() {
    let dir = Scratch::new();
    let mut journal = dir.create();
    let barrier = Barrier::new(2);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            barrier.wait();
            for revision in 1..=8 {
                let changes = [[0, 90, 0], [-17, 90, 0]].map(|p| edit(p, revision as u16));
                journal.commit(revision - 1, &changes).unwrap();
            }
        });
        barrier.wait();
        for _ in 0..16 {
            let view = WorldJournal::replay(dir.path(), None).unwrap();
            assert_eq!(
                view.world.edits.len(),
                if view.revision == 0 { 0 } else { 2 }
            );
            assert!(
                view.world
                    .edits
                    .iter()
                    .all(|e| u64::from(e.value) == view.revision)
            );
        }
    });
    assert_eq!(WorldJournal::open(dir.path()).unwrap().revision(), 8);
}

#[test]
fn failed_append_keeps_the_live_world_and_disk_at_the_previous_revision() {
    let dir = Scratch::new();
    let mut journal = dir.create();
    journal.tick([0, 5, 0], 0, 0, 1, 1).unwrap();
    let checkpoint = journal.checkpoint();
    let before = fs::read(dir.path()).unwrap();

    // A read-only handle forces a real filesystem failure without changing permissions.
    journal.file = File::open(dir.path()).unwrap();
    assert!(journal.commit(0, &[edit([1, 85, 3], 42)]).is_err());
    assert_eq!(journal.checkpoint(), checkpoint);
    assert_eq!(journal.runtime().world().dirty_len(), 0);
    assert_eq!(fs::read(dir.path()).unwrap(), before);
    assert_eq!(
        WorldJournal::open(dir.path()).unwrap().checkpoint(),
        checkpoint
    );
}
