use super::*;
use std::cell::{Cell, RefCell};
use std::fs;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

struct Image(PathBuf);

impl Image {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let index = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("reload57_{}_{index}.bin", std::process::id()));
        File::create_new(&path).unwrap();
        let image = Self(path);
        image.write(b"v1");
        image
    }

    fn write(&self, bytes: &[u8]) {
        fs::write(&self.0, bytes).unwrap();
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn context(entity_id: u64) -> ScriptTickContext {
    ScriptTickContext {
        abi_version: CAIRN_SCRIPT_ABI_VERSION,
        entity_id,
        dt: 0.5,
        elapsed: 8.0,
        position: [1.0; 3],
        rotation_deg: [20.0; 3],
        scale: [1.0; 3],
    }
}

thread_local! {
    static EVENTS: RefCell<Vec<(&'static str, u64)>> = const { RefCell::new(Vec::new()) };
}
fn events() -> Vec<(&'static str, u64)> {
    EVENTS.take()
}
extern "C" fn start(id: u64) {
    EVENTS.with_borrow_mut(|log| log.push(("start", id)));
}
extern "C" fn old_destroy(id: u64) {
    EVENTS.with_borrow_mut(|log| log.push(("old drop", id)));
}
extern "C" fn new_destroy(id: u64) {
    EVENTS.with_borrow_mut(|log| log.push(("new drop", id)));
}
extern "C" fn old_tick(ctx: ScriptTickContext) -> ScriptTransformDelta {
    ScriptTransformDelta {
        position_offset: [ctx.dt, ctx.elapsed, ctx.position[0]],
        ..Default::default()
    }
}
extern "C" fn new_tick(ctx: ScriptTickContext) -> ScriptTransformDelta {
    ScriptTransformDelta {
        position_offset: [2.0 * ctx.dt, ctx.elapsed, ctx.position[0]],
        ..Default::default()
    }
}

struct Probe {
    table: ScriptVTable,
    layout: Option<StateLayout>,
    value: Rc<Cell<u64>>,
    fail_save: bool,
    fail_restore: bool,
}

impl Probe {
    fn new(id: u64, image: &[u8]) -> Self {
        let old = image == b"v1";
        Self {
            table: ScriptVTable {
                abi_version: CAIRN_SCRIPT_ABI_VERSION,
                on_start: Some(start),
                on_update: Some(if old { old_tick } else { new_tick }),
                on_destroy: Some(if old { old_destroy } else { new_destroy }),
            },
            layout: Some(StateLayout {
                schema: 3,
                bytes: 8,
            }),
            value: Rc::new(Cell::new(if old { id * 10 } else { 0 })),
            fail_save: false,
            fail_restore: false,
        }
    }
}

impl Module for Probe {
    fn vtable(&self) -> &ScriptVTable {
        &self.table
    }
    fn layout(&self) -> Option<StateLayout> {
        self.layout
    }
    fn save(&self, _: u64, out: &mut [u8]) -> Result<(), String> {
        if self.fail_save {
            return Err("export failed".into());
        }
        out.copy_from_slice(&self.value.get().to_le_bytes());
        Ok(())
    }
    fn restore(&mut self, _: u64, bytes: &[u8]) -> Result<(), String> {
        self.value
            .set(u64::from_le_bytes(bytes.try_into().unwrap()));
        if self.fail_restore {
            return Err("import rejected".into());
        }
        Ok(())
    }
}

fn ready() -> (Image, ScriptSlot<Probe>, [ScriptTickContext; 2]) {
    events();
    let image = Image::new();
    let frame = [context(11), context(22)];
    let mut slot = ScriptSlot::new(&image.0);
    let first = slot
        .try_reload(&frame, StatePolicy::Preserve, |id, image| {
            Ok(Probe::new(id, image))
        })
        .unwrap()
        .unwrap();
    assert_eq!(first.generation, 1);
    assert_eq!(events(), [("start", 11), ("start", 22)]);
    image.write(b"v2");
    (image, slot, frame)
}

#[test]
fn commits_all_instances_by_id_and_retires_only_after_start() {
    let (image, mut slot, mut frame) = ready();
    frame.reverse();
    let mut values = Vec::new();
    let commit = slot
        .try_reload(&frame, StatePolicy::Preserve, |id, bytes| {
            let next = Probe::new(id, bytes);
            values.push(next.value.clone());
            Ok(next)
        })
        .unwrap()
        .unwrap();
    assert_eq!(commit.restored, [22, 11]);
    assert!(commit.reset.is_empty());
    assert_eq!(
        values.iter().map(|value| value.get()).collect::<Vec<_>>(),
        [220, 110]
    );
    assert_eq!(commit.deltas[0].1.position_offset, [1.0, 8.0, 1.0]);
    assert_eq!(commit.generation, 2);
    assert_eq!(
        events(),
        [
            ("start", 22),
            ("start", 11),
            ("old drop", 11),
            ("old drop", 22)
        ]
    );

    image.write(b"v2");
    assert!(
        slot.try_reload(&frame, StatePolicy::Preserve, |_, _| panic!(
            "unchanged image"
        ))
        .unwrap()
        .is_none()
    );
    assert_eq!(slot.generation(), 2);
    assert!(slot.detach(11));
    assert!(!slot.detach(11));
    assert_eq!(slot.update(context(11)).unwrap_err().stage, Stage::Bindings);
    drop(slot);
    assert_eq!(events(), [("new drop", 11), ("new drop", 22)]);
}

#[test]
fn failed_restore_of_second_entity_discards_started_candidates_and_retries_same_bytes() {
    let (_image, mut slot, frame) = ready();
    let before = slot.fingerprint();
    let error = slot
        .try_reload(&frame, StatePolicy::ResetIncompatible, |id, bytes| {
            let mut next = Probe::new(id, bytes);
            next.fail_restore = id == 22;
            Ok(next)
        })
        .unwrap_err();
    assert_eq!((error.stage, error.entity), (Stage::Restore, Some(22)));
    assert_eq!(
        events(),
        [
            ("start", 11),
            ("start", 22),
            ("new drop", 22),
            ("new drop", 11)
        ]
    );
    assert_eq!(slot.generation(), 1);
    assert_eq!(slot.fingerprint(), before);
    for ctx in frame {
        assert_eq!(slot.update(ctx).unwrap().position_offset, [0.5, 8.0, 1.0]);
    }
    let retry = slot
        .try_reload(&frame, StatePolicy::Preserve, |id, bytes| {
            Ok(Probe::new(id, bytes))
        })
        .unwrap()
        .unwrap();
    assert_eq!(retry.restored, [11, 22]);
    assert_eq!(retry.generation, 2);
}

#[test]
fn failed_export_never_silently_resets_the_instance() {
    let image = Image::new();
    let mut slot = ScriptSlot::new(&image.0);
    let frame = [context(33)];
    let _first = slot
        .try_reload(&frame, StatePolicy::Preserve, |id, bytes| {
            let mut old = Probe::new(id, bytes);
            old.fail_save = true;
            Ok(old)
        })
        .unwrap()
        .unwrap();
    image.write(b"v2");
    let error = slot
        .try_reload(&frame, StatePolicy::ResetIncompatible, |id, bytes| {
            Ok(Probe::new(id, bytes))
        })
        .unwrap_err();
    assert_eq!((error.stage, error.entity), (Stage::Save, Some(33)));
    assert_eq!(slot.generation(), 1);
    assert_eq!(slot.update(frame[0]).unwrap().position_offset[0], 0.5);
}

#[test]
fn incompatible_state_requires_explicit_reset_and_only_affects_its_owner() {
    let (_image, mut slot, frame) = ready();
    for layout in [
        None,
        Some(StateLayout {
            schema: 4,
            bytes: 8,
        }),
        Some(StateLayout {
            schema: 3,
            bytes: 4,
        }),
    ] {
        let error = slot
            .try_reload(&frame, StatePolicy::Preserve, |id, bytes| {
                let mut next = Probe::new(id, bytes);
                if id == 22 {
                    next.layout = layout;
                }
                Ok(next)
            })
            .unwrap_err();
        assert_eq!(
            (error.stage, error.entity),
            (Stage::Compatibility, Some(22))
        );
        assert_eq!(slot.generation(), 1);
        assert!(events().is_empty());
    }
    let accepted = slot
        .try_reload(&frame, StatePolicy::ResetIncompatible, |id, bytes| {
            let mut next = Probe::new(id, bytes);
            if id == 22 {
                next.layout = None;
            }
            Ok(next)
        })
        .unwrap()
        .unwrap();
    assert_eq!(accepted.restored, [11]);
    assert_eq!(accepted.reset, [22]);
}

#[test]
fn loader_or_contract_failure_happens_before_any_start() {
    let (_image, mut slot, frame) = ready();
    let before = slot.fingerprint();
    for fault in 0..6 {
        let err = slot
            .try_reload(&frame, StatePolicy::Preserve, |id, bytes| {
                let mut next = Probe::new(id, bytes);
                if id == 22 {
                    match fault {
                        0 => return Err("unresolved symbol".into()),
                        1 => next.table.abi_version += 1,
                        2 => next.table.on_update = None,
                        3 => next.layout.as_mut().unwrap().schema = 0,
                        4 => next.layout.as_mut().unwrap().bytes = 0,
                        _ => next.layout.as_mut().unwrap().bytes = MAX_STATE_BYTES + 1,
                    }
                }
                Ok(next)
            })
            .unwrap_err();
        assert_eq!(err.entity, Some(22));
        assert_eq!(
            err.stage,
            if fault == 0 {
                Stage::Load
            } else {
                Stage::Validate
            }
        );
        assert!(events().is_empty());
        assert_eq!(slot.fingerprint(), before);
        assert_eq!(slot.generation(), 1);
    }
}

#[test]
fn empty_or_partial_frames_duplicates_and_invalid_inputs_do_not_touch_live_bindings() {
    let (_image, mut slot, [a, b]) = ready();
    let reject = |_: u64, _: &[u8]| -> Result<Probe, String> { panic!("must not load") };
    for frame in [&[][..], &[a], &[a, a]] {
        assert_eq!(
            slot.try_reload(frame, StatePolicy::Preserve, reject)
                .unwrap_err()
                .stage,
            Stage::Bindings
        );
    }
    for bad in [
        ScriptTickContext { dt: -1.0, ..b },
        ScriptTickContext {
            abi_version: 0,
            ..b
        },
        ScriptTickContext {
            scale: [f32::NAN; 3],
            ..b
        },
        ScriptTickContext {
            elapsed: f32::INFINITY,
            ..b
        },
    ] {
        assert_eq!(
            slot.try_reload(&[a, bad], StatePolicy::Preserve, reject)
                .unwrap_err()
                .stage,
            Stage::Context
        );
        assert_eq!(slot.update(bad).unwrap_err().stage, Stage::Context);
    }
    assert!(events().is_empty());
    assert!(slot.update(b).is_ok());
}

#[test]
fn missing_empty_or_superseded_artifact_keeps_live_code() {
    let (image, mut slot, frame) = ready();
    let before = slot.fingerprint();
    image.write(b"");
    assert_eq!(
        slot.try_reload(&frame, StatePolicy::Preserve, |_, _| unreachable!())
            .unwrap_err()
            .stage,
        Stage::Read
    );
    image.write(b"v2");
    let error = slot
        .try_reload(&frame, StatePolicy::Preserve, |id, bytes| {
            if id == 11 {
                image.write(b"v3");
            }
            assert_eq!(bytes, b"v2");
            Ok(Probe::new(id, bytes))
        })
        .unwrap_err();
    assert_eq!(error.stage, Stage::Commit);
    drop(image);
    assert_eq!(
        slot.try_reload(&frame, StatePolicy::Preserve, |_, _| unreachable!())
            .unwrap_err()
            .stage,
        Stage::Read
    );
    assert_eq!(slot.generation(), 1);
    assert_eq!(slot.fingerprint(), before);
    assert_eq!(slot.update(frame[0]).unwrap().position_offset[0], 0.5);
}

#[test]
fn finite_delta_that_would_overflow_transform_aborts_first_load() {
    extern "C" fn overflow(_: ScriptTickContext) -> ScriptTransformDelta {
        ScriptTransformDelta {
            scale_mul: [2.0; 3],
            ..Default::default()
        }
    }
    let image = Image::new();
    let mut slot = ScriptSlot::new(&image.0);
    let ctx = ScriptTickContext {
        scale: [f32::MAX; 3],
        ..context(3)
    };
    let error = slot
        .try_reload(&[ctx], StatePolicy::Preserve, |_, _| {
            Ok(ScriptVTable {
                abi_version: CAIRN_SCRIPT_ABI_VERSION,
                on_start: None,
                on_update: Some(overflow),
                on_destroy: None,
            })
        })
        .unwrap_err();
    assert_eq!((error.stage, error.entity), (Stage::Update, Some(3)));
    assert_eq!(slot.generation(), 0);
    assert_eq!(slot.fingerprint(), None);
}

#[test]
fn ordinary_sdk_vtables_need_no_state_exports_and_keep_the_play_context() {
    let image = Image::new();
    let frame = [context(1)];
    let mut slot = ScriptSlot::new(&image.0);
    let load = |id, bytes: &[u8]| Ok(Probe::new(id, bytes).table);
    let first = slot
        .try_reload(&frame, StatePolicy::Preserve, load)
        .unwrap()
        .unwrap();
    assert_eq!(first.deltas[0].1.position_offset, [0.5, 8.0, 1.0]);
    image.write(b"v2");
    let next = ScriptTickContext {
        elapsed: 8.5,
        position: [1.5, 9.0, 2.0],
        ..frame[0]
    };
    let commit = slot
        .try_reload(&[next], StatePolicy::Preserve, load)
        .unwrap()
        .unwrap();
    assert_eq!(commit.deltas[0].1.position_offset, [1.0, 8.5, 1.5]);
    assert!(commit.restored.is_empty() && commit.reset.is_empty());
}
