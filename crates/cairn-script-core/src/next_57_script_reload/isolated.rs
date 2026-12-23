//! Standalone rustc --test root. Compile the real contract sources, avoiding
//! any change to lib.rs and avoiding a second copy of their definitions.
#[path = "mod.rs"]
pub mod next_57_script_reload;
#[path = "../script_host.rs"]
pub mod script_host;
#[path = "../scripting.rs"]
pub mod scripting;

#[cfg(windows)]
#[test]
fn next_57_native_sdk_dll_transaction() {
    use next_57_script_reload::{NativeDll, ScriptSlot, Stage, StatePolicy};
    use scripting::{CAIRN_SCRIPT_ABI_VERSION, ScriptTickContext};
    use std::{env, fs};

    let dir = env::current_exe().unwrap().parent().unwrap().to_owned();
    let artifact = dir.join("script.dll");
    let mut slot = ScriptSlot::<NativeDll>::new(&artifact);
    let mut frame = [11, 22].map(|entity_id| ScriptTickContext {
        abi_version: CAIRN_SCRIPT_ABI_VERSION,
        entity_id,
        dt: 1.0,
        elapsed: 0.0,
        position: [0.0; 3],
        rotation_deg: [0.0; 3],
        scale: [1.0; 3],
    });

    for step in 1..=9 {
        let (version, expected_generation, expected_x) = match step {
            1..=3 => ("v1.dll", 1, step),
            4..=6 => ("v2.dll", 2, 3 + (step - 3) * 2),
            7 => ("v1.dll", 2, 11), // NaN from entity 22 must reject both new instances.
            8 => ("v2.dll", 2, 13), // Restored on disk, same bytes as the live DLL.
            _ => ("v1.dll", 3, 14), // Retry now succeeds.
        };
        fs::copy(dir.join(version), &artifact).unwrap();
        for ctx in &mut frame {
            ctx.elapsed = step as f32;
        }

        let previous = slot.fingerprint();
        // SAFETY: the two test images were built locally from fixture.rs
        // with the real SDK. No external images are read by the test.
        let result = unsafe { slot.try_reload_dll(&frame, StatePolicy::Preserve) };
        let (event, deltas) = match result {
            Ok(Some(commit)) => {
                assert!(matches!(step, 1 | 4 | 9));
                assert_eq!(
                    commit.restored,
                    if step == 1 { vec![] } else { vec![11, 22] }
                );
                assert_eq!(commit.generation, expected_generation);
                ("commit", commit.deltas)
            }
            other => {
                let event = match other {
                    Err(error) => {
                        assert_eq!(
                            (step, error.stage, error.entity),
                            (7, Stage::Update, Some(22))
                        );
                        "rollback"
                    }
                    Ok(None) => {
                        assert!(matches!(step, 2 | 3 | 5 | 6 | 8));
                        "tick"
                    }
                    _ => unreachable!(),
                };
                assert_eq!(slot.fingerprint(), previous);
                (
                    event,
                    frame
                        .iter()
                        .map(|&ctx| (ctx.entity_id, slot.update(ctx).unwrap()))
                        .collect(),
                )
            }
        };
        assert_eq!(slot.generation(), expected_generation);
        assert_eq!(deltas.len(), 2);
        for ((id, delta), ctx) in deltas.into_iter().zip(&mut frame) {
            assert_eq!(id, ctx.entity_id);
            ctx.position[0] += delta.position_offset[0];
            assert_eq!(ctx.position[0], expected_x as f32);
            // The fixture returns the private DLL tick counter as a Y rotation.
            assert_eq!(delta.rotation_offset_deg[1], step as f32);
            ctx.rotation_deg[1] += delta.rotation_offset_deg[1];
            println!(
                "TRACE,{step},{id},{event},{},{},{}",
                slot.generation(),
                ctx.position[0],
                delta.rotation_offset_deg[1]
            );
        }
    }
    drop(slot);
    assert!(!fs::read_dir(&dir).unwrap().any(|f| {
        f.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".cairn57_")
    }));
}

#[cfg(windows)]
#[test]
fn next_57_native_rejects_broken_image_short_export_and_restore_error() {
    use next_57_script_reload::{NativeDll, ScriptSlot, Stage, StatePolicy};
    use scripting::{CAIRN_SCRIPT_ABI_VERSION, ScriptTickContext};
    use std::{env, fs};

    let dir = env::current_exe().unwrap().parent().unwrap().to_owned();
    let artifact = dir.join("reject.dll");
    for (entity_id, expected) in [(33, Stage::Save), (44, Stage::Restore), (55, Stage::Load)] {
        let ctx = ScriptTickContext {
            abi_version: CAIRN_SCRIPT_ABI_VERSION,
            entity_id,
            dt: 1.0,
            elapsed: 1.0,
            position: [0.0; 3],
            rotation_deg: [0.0; 3],
            scale: [1.0; 3],
        };
        fs::copy(dir.join("v1.dll"), &artifact).unwrap();
        let mut slot = ScriptSlot::<NativeDll>::new(&artifact);
        // SAFETY: locally built SDK fixture, no third-party modules.
        let initial = unsafe { slot.try_reload_dll(&[ctx], StatePolicy::Preserve) }
            .unwrap()
            .unwrap();
        assert_eq!(initial.deltas[0].1.rotation_offset_deg[1], 1.0);
        let fingerprint = slot.fingerprint();
        if expected == Stage::Load {
            fs::write(&artifact, b"incomplete build").unwrap();
        } else {
            fs::copy(dir.join("v2.dll"), &artifact).unwrap();
        }
        // SAFETY: local fixture or a deliberately non-executable byte string.
        let error = unsafe { slot.try_reload_dll(&[ctx], StatePolicy::Preserve) }.unwrap_err();
        assert_eq!((error.stage, error.entity), (expected, Some(entity_id)));
        assert_eq!(slot.fingerprint(), fingerprint);
        assert_eq!(slot.generation(), 1);
        let second = slot.update(ctx).unwrap();
        assert_eq!(second.position_offset[0], 1.0);
        assert_eq!(second.rotation_offset_deg[1], 2.0);
    }
}
