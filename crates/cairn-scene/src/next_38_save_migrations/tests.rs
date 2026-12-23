use super::*;
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use ReadPolicy::{AllowLegacy, RequireChecksum};

// Older scenes did not need material controls, hierarchy, a sky, or animation.
const OLD: &str = r#"{
    "name":"Legacy",
    "entities":[
        {"id":41,"name":"Box","position":[0,0,0],"scale":[1,1,1],
         "rotation_deg":[0,0,0],"color":[1,1,1],"mesh":"Cube","visible":true},
        {"id":7,"name":"Child","parent_id":41,"position":[0,1,0],"scale":[1,1,1],
         "rotation_deg":[0,0,0],"color":[1,0,0],"mesh":"Plane","visible":false}
    ],
    "sun_direction":[0,-1,0],"sun_color":[1,1,1],"ambient_color":[0.1,0.2,0.3]
}"#;

#[test]
fn v1_reference_checksum_covers_little_endian_version_and_sorted_payload() {
    let bytes = br#"{"schema_version":1,"checksum":"bbb37adc4fb98528","ambient_color":[0,0,0],"entities":[],"name":"A","next_id":1,"sun_color":[1,1,1],"sun_direction":[0,-1,0]}"#;
    let loaded = decode(bytes, RequireChecksum).unwrap();
    assert_eq!(loaded.scene.name, "A");
    assert_eq!(loaded.source, Source::VerifiedV1);
}

#[test]
fn duplicate_keys_are_rejected_even_when_rebuilding_a_missing_counter() {
    for duplicate in [
        OLD.replacen(r#""name":"Legacy""#, r#""name":"Other","name":"Legacy""#, 1),
        OLD.replacen(r#""id":41"#, r#""id":5,"id":41"#, 1),
    ] {
        assert!(decode(duplicate.as_bytes(), AllowLegacy).is_err());
    }
}

fn old_value() -> Value {
    serde_json::from_str(OLD).unwrap()
}

fn decode_value(value: &Value) -> Result<LoadedScene> {
    decode(&serde_json::to_vec(value)?, AllowLegacy)
}

#[test]
fn legacy_defaults_and_missing_allocator_migrate_once() {
    assert!(decode(OLD.as_bytes(), RequireChecksum).is_err());
    let mut loaded = decode(OLD.as_bytes(), AllowLegacy).unwrap();
    assert_eq!(
        loaded.source,
        Source::Legacy {
            rebuilt_next_id: true
        }
    );
    assert_eq!(loaded.scene.sky_color, Scene::default_demo().sky_color);
    assert!(loaded.scene.play_timeline.is_none());
    assert!(loaded.scene.entities[0].has_mesh_renderer);
    assert_eq!(loaded.scene.entities[1].parent_id, Some(41));
    assert_eq!(loaded.scene.add_empty("New", None), 42);
    let bytes = encode(&loaded.scene).unwrap();
    let read = decode(&bytes, RequireChecksum).unwrap();
    assert_eq!(read.source, Source::VerifiedV1);
    assert_eq!(encode(&read.scene).unwrap(), bytes);
}

#[test]
fn retained_high_water_mark_is_exact_even_above_json_double_precision() {
    let mut old = old_value();
    let high = (1_u64 << 53) + 71;
    old["next_id"] = high.into();
    let loaded = decode_value(&old).unwrap();
    assert_eq!(
        loaded.source,
        Source::Legacy {
            rebuilt_next_id: false
        }
    );
    let mut again = decode(&encode(&loaded.scene).unwrap(), RequireChecksum).unwrap();
    assert_eq!(again.scene.add_empty("No reuse", None), high);
}

#[test]
fn old_reader_can_open_v1_and_integrity_is_independent_of_layout() {
    let mut scene = Scene::default_demo();
    scene.name = "Łuk ☀ \"checksum\"".into();
    scene.entities[0].extra_components.push("custom".into());
    let bytes = encode(&scene).unwrap();
    let original = serde_json::to_vec(&scene).unwrap();
    let old: Scene = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(serde_json::to_vec(&old).unwrap(), original);
    let crlf = String::from_utf8(bytes).unwrap().replace('\n', "\r\n");
    let loaded = decode(crlf.as_bytes(), RequireChecksum).unwrap();
    assert_eq!(serde_json::to_vec(&loaded.scene).unwrap(), original);
    let reordered: Value = serde_json::from_str(&crlf).unwrap();
    assert_eq!(decode_value(&reordered).unwrap().source, Source::VerifiedV1);
}

#[test]
fn syntactically_valid_changes_are_detected_before_accepting_a_scene() {
    let bytes = encode(&Scene::default_demo()).unwrap();
    let original: Value = serde_json::from_slice(&bytes).unwrap();
    for key in ["name", "checksum", "unknown_extension"] {
        let mut changed = original.clone();
        changed[key] = json!("damaged");
        let err = decode_value(&changed).unwrap_err();
        assert!(err.to_string().contains("checksum mismatch"), "{err:#}");
    }
    let mut changed = original;
    changed["entities"][0]["position"][1] = json!(0.125);
    assert!(decode_value(&changed).is_err());
    assert!(decode(&bytes[..bytes.len() - 1], AllowLegacy).is_err());
}

#[test]
fn malformed_or_unsupported_metadata_cannot_fall_back_to_legacy() {
    for fields in [
        r#""schema_version":1,"#,
        r#""checksum":"0123456789abcdef","#,
        r#""schema_version":0,"#,
        r#""schema_version":null,"#,
        r#""checksum":null,"#,
        r#""schema_version":"1","#,
        r#""schema_version":2,"checksum":"future","#,
        r#""schema_version":1,"schema_version":1,"checksum":"repeat","#,
        r#""next_id":null,"#,
        r#""next_id":50,"next_id":51,"#,
    ] {
        let bytes = OLD.replacen('{', &format!("{{{fields}"), 1);
        assert!(decode(bytes.as_bytes(), AllowLegacy).is_err(), "{fields}");
    }
    assert!(decode(b"[]", AllowLegacy).is_err());
    assert!(decode(b"{}", AllowLegacy).is_err());
    assert!(check_size(MAX_SAVE_BYTES + 1).is_err());
}

#[test]
fn reject_invalid_ids_parents_clips_and_numeric_overflow() {
    for invalid in [0, 7, 41, u64::MAX] {
        let mut old = old_value();
        old["next_id"] = invalid.into();
        assert!(decode_value(&old).is_err());
    }
    for id in [7, u64::MAX - 1, u64::MAX] {
        let mut old = old_value();
        old["entities"][0]["id"] = id.into();
        assert!(decode_value(&old).is_err());
    }
    for parent in [7, 41, 100] {
        let mut old = old_value();
        old["entities"][0]["parent_id"] = parent.into();
        assert!(decode_value(&old).is_err());
    }
    let mut old = old_value();
    old["play_timeline"] = json!({"duration":0});
    assert!(decode_value(&old).is_err());
    old["play_timeline"] = json!({"duration":2,"position_tracks":[]});
    assert!(decode_value(&old).unwrap().scene.play_timeline.is_some());
    old["sun_color"][1] = json!(1e99);
    assert!(decode_value(&old).is_err());
}

// Only clean up a directory created exclusively by this test invocation.
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "cairn-scene-migrate-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir.join("test.cairn"))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_dir(self.0.parent().unwrap());
    }
}

#[test]
fn failed_load_preserves_live_scene_and_migration_does_not_edit_the_file() {
    let file = Scratch::new();
    let path = &file.0;
    let mut live = Scene::default_demo();
    let original = encode(&live).unwrap();
    assert!(load_into(path, &mut live, AllowLegacy).is_err());
    let damaged = String::from_utf8(original.clone())
        .unwrap()
        .replace("Main Scene", "Edited Scene");
    assert_ne!(damaged.as_bytes(), original);
    for bad in [
        b"{broken".as_slice(),
        OLD.as_bytes(),
        &original[..25],
        damaged.as_bytes(),
    ] {
        fs::write(path, bad).unwrap();
        assert!(load_into(path, &mut live, RequireChecksum).is_err());
        assert_eq!(encode(&live).unwrap(), original);
        assert_eq!(fs::read(path).unwrap(), bad);
    }
    fs::write(path, OLD).unwrap();
    let source = load_into(path, &mut live, AllowLegacy).unwrap();
    assert_eq!(
        source,
        Source::Legacy {
            rebuilt_next_id: true
        }
    );
    assert_eq!(live.name, "Legacy");
    assert_eq!(fs::read(path).unwrap(), OLD.as_bytes());
    save(path, &live).unwrap();
    assert_eq!(
        load(path, RequireChecksum).unwrap().source,
        Source::VerifiedV1
    );
}

#[test]
fn open_reader_keeps_its_generation_across_atomic_replacement() {
    let file = Scratch::new();
    let path = &file.0;
    let mut scene = Scene::default_demo();
    scene.name = "Before".into();
    save(path, &scene).unwrap();
    let reader = File::open(path).unwrap();
    scene.name = "After".into();
    save(path, &scene).unwrap();
    assert_eq!(
        decode(&read_generation(reader).unwrap(), RequireChecksum)
            .unwrap()
            .scene
            .name,
        "Before"
    );
    assert_eq!(load(path, RequireChecksum).unwrap().scene.name, "After");
}

#[test]
fn invalid_saves_leave_the_previous_generation_intact() {
    let file = Scratch::new();
    let path = &file.0;
    let mut scene = Scene::default_demo();
    save(path, &scene).unwrap();
    let before = fs::read(path).unwrap();
    scene.entities[0].position.x = f32::NAN;
    assert!(save(path, &scene).is_err());
    scene.entities[0].position.x = 0.;
    scene.entities[0].parent_id = Some(scene.entities[0].id);
    assert!(save(path, &scene).is_err());
    assert_eq!(fs::read(path).unwrap(), before);
    scene.entities[0].parent_id = None;
    scene.name = "Replacement".into();
    save(path, &scene).unwrap();
    assert_eq!(
        load(path, RequireChecksum).unwrap().scene.name,
        "Replacement"
    );
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}
