use super::{Container, check, image::TINY_PNG, pack::encode};
use serde_json::{Value, json};

fn model() -> Value {
    json!({
        "asset":{"version":"2.0"},
        "buffers":[{"byteLength":60+TINY_PNG.len()}],
        "bufferViews":[
            {"buffer":0,"byteLength":36},
            {"buffer":0,"byteOffset":36,"byteLength":24},
            {"buffer":0,"byteOffset":60,"byteLength":TINY_PNG.len()}
        ],
        "accessors":[
            {"bufferView":0,"type":"VEC3","componentType":5126,"count":3},
            {"bufferView":1,"type":"VEC2","componentType":5126,"count":3}
        ],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"material":0}]}],
        "materials":[{"name":"Stone","pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}],
        "textures":[{"source":0,"sampler":0}],
        "images":[{"bufferView":2,"mimeType":"image/png"}],
        "samplers":[{}]
    })
}

fn glb(doc: Value) -> Vec<u8> {
    let mut bin = vec![0; 60];
    bin[12..16].copy_from_slice(&1f32.to_le_bytes());
    bin[28..32].copy_from_slice(&1f32.to_le_bytes());
    bin.extend_from_slice(TINY_PNG);
    encode(serde_json::to_vec(&doc).unwrap(), bin, &[]).unwrap()
}

#[test]
fn shared_images_count_once_and_report_color_space_conflicts() {
    let mut doc = model();
    doc["materials"][0]["normalTexture"] = json!({"index":0,"scale":0.8});
    let report = check(&glb(doc));
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(report.triangles, 1);
    assert_eq!(report.rgba8_bytes, 4);
    assert_eq!(report.materials[0].maps.len(), 2);
    assert_eq!(report.materials[0].normal_scale, 0.8);
    assert_eq!(report.materials[0].metallic_factor, 1.);
    assert!(report.warnings[0].contains("sRGB"));
}

#[test]
fn identical_encoded_image_range_is_accounted_once() {
    let mut doc = model();
    let image = doc["images"][0].clone();
    doc["images"].as_array_mut().unwrap().push(image);
    doc["textures"]
        .as_array_mut()
        .unwrap()
        .push(json!({"source":1}));
    doc["materials"][0]["normalTexture"] = json!({"index":1});
    let report = check(&glb(doc));
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(report.rgba8_bytes, 4);
    assert_eq!(report.images.len(), 2);
    assert!(report.warnings.iter().any(|w| w.contains("sRGB")));
}

#[test]
fn collects_independent_errors_with_locations() {
    let mut doc = model();
    let p = &mut doc["materials"][0]["pbrMetallicRoughness"];
    p["baseColorFactor"] = json!([1, 2, 0, 0]);
    p["roughnessFactor"] = json!(-0.1);
    p["metallicFactor"] = json!("1");
    p["baseColorTexture"]["texCoord"] = json!(1);
    p["metallicRoughnessTexture"] = json!({"index":4});
    doc["materials"][0]["normalTexture"] = json!({"index":0,"scale":"invalid"});
    doc["images"][0]["mimeType"] = json!("image/jpeg");
    doc["samplers"][0]["wrapS"] = json!(0);
    doc["meshes"][0]["primitives"][0]["attributes"]
        .as_object_mut()
        .unwrap()
        .remove("TEXCOORD_0");
    let errors = check(&glb(doc)).errors.join("\n");
    for field in [
        "baseColorFactor",
        "roughnessFactor",
        "metallicFactor",
        "texCoord",
        "metallicRoughnessTexture.index",
        "normalTexture.scale",
        "images[0]",
        "samplers[0].wrapS",
        "needs TEXCOORD_0",
    ] {
        assert!(errors.contains(field), "{field} missing in {errors}");
    }
}

#[test]
fn rejects_out_of_bounds_resources_and_invalid_uv_data() {
    for (pointer, value, reason) in [
        (
            "/bufferViews/2/byteOffset",
            json!(u64::MAX),
            "bufferViews[2]",
        ),
        ("/buffers/0/byteLength", json!(127), "nonzero BIN padding"),
        ("/textures/0/source", json!(9), "source"),
        ("/textures/0/sampler", json!(7), "sampler"),
        ("/images/0", json!({"uri":"file.png"}), "URI"),
        ("/accessors/1/count", json!(2), "count differs"),
        ("/accessors/1/count", json!(u64::MAX), "accessor count"),
        ("/accessors/1/componentType", json!(5123), "normalization"),
        (
            "/meshes/0/primitives/0/material",
            json!(1),
            "material index",
        ),
    ] {
        let mut doc = model();
        *doc.pointer_mut(pointer).unwrap() = value;
        let report = check(&glb(doc));
        assert!(
            report.errors.iter().any(|e| e.contains(reason)),
            "{pointer}: {report:?}"
        );
    }
}

#[test]
fn rejects_truncated_and_duplicate_chunks_and_keeps_extension_chunks() {
    let bytes = glb(model());
    for n in 0..bytes.len() {
        assert!(Container::parse(&bytes[..n]).is_err());
    }
    for tag in [b"JSON", b"BIN\0", b"CSTM"] {
        let mut extended = bytes.clone();
        extended.extend_from_slice(&0u32.to_le_bytes());
        extended.extend_from_slice(tag);
        let size = extended.len() as u32;
        extended[8..12].copy_from_slice(&size.to_le_bytes());
        if tag == b"CSTM" {
            let parts = Container::parse(&extended).unwrap();
            assert_eq!(
                encode(
                    parts.json.to_vec(),
                    parts.bin.unwrap().to_vec(),
                    parts.trailing
                )
                .unwrap(),
                extended
            );
        } else {
            assert!(Container::parse(&extended).is_err());
        }
    }
}
