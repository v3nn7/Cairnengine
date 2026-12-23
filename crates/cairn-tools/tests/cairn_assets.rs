use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

// A 1 x 1 RGB PNG. Its unaligned length exercises GLB chunk padding.
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0,
    0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 16, 57, 240, 10, 0, 2, 170,
    1, 191, 78, 163, 81, 28, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("cairn-assets-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let fixture = Self(dir);
        let model = fixture.0.join("model");
        fs::create_dir(&model).unwrap();
        let vertices = [
            0_f32, 0., 0., 1., 0., 0., 0., 1., 0., // POSITION
            0., 0., 1., 0., 0., 1., // TEXCOORD_0
        ];
        let bytes: Vec<_> = vertices.into_iter().flat_map(f32::to_le_bytes).collect();
        let doc = json!({
            "asset": {"version": "2.0"},
            "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}]}],
            "buffers": [{"uri": "mesh.bin", "byteLength": bytes.len()}],
            "bufferViews": [{"buffer": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 24}],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,0,0], "max": [1,1,0]},
                {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"}
            ],
            "materials": [{"pbrMetallicRoughness": {"roughnessFactor": 0.125, "baseColorTexture": {"index": 0}}}],
            "textures": [{"source": 0}],
            "images": [{"uri": "color.png", "extras": {"credit": "artist"}}]
        });
        fs::write(model.join("mesh.bin"), bytes).unwrap();
        fs::write(model.join("color.png"), PNG).unwrap();
        fs::write(model.join("source.gltf"), doc.to_string()).unwrap();
        fixture
    }

    fn run(&self, args: &[&str], success: bool) -> Output {
        let result = Command::new(env!("CARGO_BIN_EXE_cairn-assets"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            result.status.success(),
            success,
            "{args:?} returned {result:?}"
        );
        result
    }

    fn pack(&self, target: &str) -> Vec<u8> {
        self.run(&["pack", "model/source.gltf", target], true);
        fs::read(self.0.join(target)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn packs_reproducibly_and_retains_pixels_geometry_and_metadata() {
    let fixture = Fixture::new("pack");
    let original = fs::read(fixture.0.join("model/source.gltf")).unwrap();
    let glb = fixture.pack("one.glb");
    assert_eq!(glb, fixture.pack("two.glb"));
    assert_eq!(
        original,
        fs::read(fixture.0.join("model/source.gltf")).unwrap()
    );
    assert_eq!(&glb[..4], b"glTF");
    let json_end = 20 + u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let doc: Value = serde_json::from_slice(&glb[20..json_end]).unwrap();
    let image = &doc["images"][0];
    assert_eq!(image["extras"]["credit"], "artist");
    assert_eq!(image["mimeType"], "image/png");
    assert!(image.get("uri").is_none() && doc["buffers"][0].get("uri").is_none());
    let bin = &glb[json_end + 8..];
    assert!(bin.starts_with(&fs::read(fixture.0.join("model/mesh.bin")).unwrap()));
    let view = &doc["bufferViews"][image["bufferView"].as_u64().unwrap() as usize];
    let offset = view["byteOffset"].as_u64().unwrap() as usize;
    assert_eq!(view["byteLength"].as_u64().unwrap() as usize, PNG.len());
    assert_eq!(&bin[offset..offset + PNG.len()], PNG);
    fixture.run(&["check", "one.glb"], true);
    fixture.run(&["pack", "one.glb", "copy.glb"], true);
    assert_eq!(glb, fs::read(fixture.0.join("copy.glb")).unwrap());
}

#[test]
fn exports_exact_image_bytes_to_a_new_folder_only() {
    let fixture = Fixture::new("maps");
    let source = fixture.0.join("model/source.gltf");
    let mut doc: Value = serde_json::from_slice(&fs::read(&source).unwrap()).unwrap();
    doc["images"][0]["name"] = json!("../unsafe");
    fs::write(source, doc.to_string()).unwrap();
    fixture.pack("test.glb");
    let args = ["maps", "test.glb", "maps", "--json"];
    let result = fixture.run(&args, true);
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    let filename = report["assets"][0]["exported"][0].as_str().unwrap();
    assert_eq!(filename, "000-___unsafe.png");
    fixture.run(&args, false);
    assert_eq!(
        fs::read(fixture.0.join("maps").join(filename)).unwrap(),
        PNG
    );
}

#[test]
fn embedding_a_texture_cannot_turn_a_dangling_uv_reference_into_image_data() {
    let fixture = Fixture::new("invalid-view");
    let path = fixture.0.join("model/source.gltf");
    let mut doc: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    doc["accessors"][1] = json!({
        "bufferView":2, "componentType":5121, "normalized":true, "count":3, "type":"VEC2"
    });
    fs::write(path, doc.to_string()).unwrap();
    let result = fixture.run(
        &["pack", "model/source.gltf", "invalid.glb", "--json"],
        false,
    );
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(
        report["assets"][0]["errors"][0]
            .as_str()
            .unwrap()
            .contains("accessors[1]")
    );
    assert!(!fixture.0.join("invalid.glb").exists());
}

#[test]
fn refuses_existing_files_including_the_input() {
    let fixture = Fixture::new("existing");
    let source = fixture.pack("one.glb");
    fs::write(fixture.0.join("existing.glb"), b"keep me").unwrap();
    for target in ["one.glb", "existing.glb"] {
        fixture.run(&["pack", "one.glb", target], false);
    }
    assert_eq!(source, fs::read(fixture.0.join("one.glb")).unwrap());
    assert_eq!(
        fs::read(fixture.0.join("existing.glb")).unwrap(),
        b"keep me"
    );
}

#[test]
fn rejects_a_readable_texture_outside_the_source_directory() {
    let fixture = Fixture::new("traversal");
    let path = fixture.0.join("model/source.gltf");
    let doc = fs::read_to_string(&path).unwrap();
    fs::write(fixture.0.join("outside.png"), PNG).unwrap();
    for uri in [
        "../outside.png",
        "%2e%2e%2foutside.png",
        "https://example.invalid/outside.png",
        "data:image/png;base64,YWJj!",
    ] {
        fs::write(&path, doc.replace("color.png", uri)).unwrap();
        fixture.run(&["pack", "model/source.gltf", "result.glb"], false);
        assert!(!fixture.0.join("result.glb").exists());
    }
}

#[test]
fn strict_mode_stops_before_writing_and_preserves_raw_extras_on_success() {
    let fixture = Fixture::new("data-uri");
    let path = fixture.0.join("model/source.gltf");
    let arbitrary_number = "123456789012345678901234567890";
    let doc = fs::read_to_string(&path).unwrap()
        .replace("color.png","data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")
        .replace("\"artist\"", arbitrary_number)
        .replace("\"pbrMetallicRoughness\"", "\"doubleSided\":true,\"pbrMetallicRoughness\"");
    fs::write(&path, &doc).unwrap();
    let result = fixture.run(
        &[
            "pack",
            "model/source.gltf",
            "strict.glb",
            "--strict",
            "--json",
        ],
        false,
    );
    assert_eq!(result.status.code(), Some(1));
    assert!(!fixture.0.join("strict.glb").exists());
    let output = fixture.pack("normal.glb");
    let json_end = 20 + u32::from_le_bytes(output[12..16].try_into().unwrap()) as usize;
    let json = std::str::from_utf8(&output[20..json_end]).unwrap();
    assert!(json.contains(arbitrary_number));
    assert!(!json.contains("base64"));
    assert_eq!(fs::read_to_string(path).unwrap(), doc);
}

#[test]
fn reports_pbr_errors_and_valid_models_in_stable_path_order() {
    let fixture = Fixture::new("batch");
    let mut glb = fixture.pack("z.glb");
    // Keep all lengths intact while setting roughness above 1.
    let factor = glb.windows(5).position(|w| w == b"0.125").unwrap();
    glb[factor] = b'2';
    fs::write(fixture.0.join("model/bad.glb"), glb).unwrap();
    let args = ["check", ".", "--json"];
    let result = fixture.run(&args, false);
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(result.stdout, fixture.run(&args, false).stdout);
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    let assets = report["assets"].as_array().unwrap();
    assert_eq!(assets.len(), 2);
    assert_eq!(assets[0]["path"], "model/bad.glb");
    assert!(!assets[0]["errors"].as_array().unwrap().is_empty());
    assert_eq!(assets[1]["path"], "z.glb");
    assert_eq!(assets[1]["errors"], json!([]));
}
