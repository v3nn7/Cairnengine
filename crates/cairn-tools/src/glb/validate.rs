use super::{Container, Image, Map, Material, Report, digest, image};
use anyhow::{Context, Result, bail, ensure};
use cairn_base::texture_import_budget as texture_budget;
use serde_json::Value;
use std::ops::Range;

fn index(value: &Value) -> Option<usize> {
    value.as_u64()?.try_into().ok()
}

fn reference(value: &Value, count: usize) -> Option<usize> {
    index(value).filter(|&i| i < count)
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

pub(super) fn buffer_length(bin: &[u8], length: usize) -> Result<()> {
    ensure!(
        length > 0 && length <= bin.len() && bin.len() - length <= 3,
        "buffers[0].byteLength must match BIN except for up to three padding bytes"
    );
    ensure!(bin[length..].iter().all(|&b| b == 0), "nonzero BIN padding");
    Ok(())
}

pub(super) fn view(v: &Value, length: usize) -> Result<Range<usize>> {
    ensure!(index(&v["buffer"]) == Some(0), "expected buffer 0");
    let start = v
        .get("byteOffset")
        .map_or(Some(0), index)
        .context("invalid byteOffset")?;
    let size = index(&v["byteLength"]).context("missing or invalid byteLength")?;
    let end = start.checked_add(size).context("byte range overflow")?;
    ensure!(size > 0 && end <= length, "range outside declared buffer");
    if let Some(stride) = v.get("byteStride") {
        ensure!(
            index(stride).is_some_and(|n| (4..=252).contains(&n) && n % 4 == 0),
            "invalid byteStride"
        );
    }
    Ok(start..end)
}

pub(super) fn inspect(glb: Container<'_>, out: &mut Report) -> Result<()> {
    let doc: Value = serde_json::from_slice(glb.json).context("invalid glTF JSON")?;
    ensure!(
        doc["asset"]["version"] == "2.0",
        "expected asset.version 2.0"
    );
    for field in [
        "bufferViews",
        "accessors",
        "meshes",
        "materials",
        "images",
        "textures",
        "samplers",
        "extensionsRequired",
        "extensionsUsed",
    ] {
        if doc.get(field).is_some_and(|v| !v.is_array()) {
            out.errors.push(format!("{field} must be an array"));
        }
    }
    if !array(&doc["extensionsRequired"]).is_empty() {
        out.errors.push(format!(
            "extensionsRequired unsupported by static importer: {}",
            doc["extensionsRequired"]
        ));
    }
    for field in ["extensionsUsed", "skins", "animations", "cameras"] {
        if !array(&doc[field]).is_empty() {
            out.warnings.push(format!("static import ignores {field}"));
        }
    }

    let [buffer] = array(&doc["buffers"]) else {
        bail!("portable GLB requires a single embedded buffer");
    };
    ensure!(
        buffer.get("uri").is_none(),
        "buffers[0].uri is external or inline, use pack to embed it"
    );
    let bin = glb.bin.context("missing GLB BIN chunk")?;
    let length =
        index(&buffer["byteLength"]).context("missing or invalid buffers[0].byteLength")?;
    buffer_length(bin, length)?;
    let views = array(&doc["bufferViews"]);
    let ranges: Vec<_> = views
        .iter()
        .enumerate()
        .map(|(i, v)| {
            view(v, length)
                .map_err(|e| out.errors.push(format!("bufferViews[{i}]: {e}")))
                .ok()
        })
        .collect();
    // An image view must not double as vertex/index data. In particular,
    // embedding an external image can introduce a new index that was dangling
    // in the source. Accepting it would reinterpret PNG/JPEG bytes as geometry.
    let mut image_views = vec![false; views.len()];
    for (i, img) in array(&doc["images"]).iter().enumerate() {
        if let Some(id) = reference(&img["bufferView"], views.len()) {
            image_views[id] = true;
        }
        let mut info = Image {
            name: img["name"].as_str().unwrap_or_default().into(),
            ..Image::default()
        };
        match inspect_image(img, bin, views, &ranges, &mut info) {
            Ok(start) => {
                info.byte_offset = Some(out.bytes - glb.trailing.len() - bin.len() + start)
            }
            Err(e) => out.errors.push(format!("images[{i}]: {e}")),
        }
        out.images.push(info);
    }
    for (i, accessor) in array(&doc["accessors"]).iter().enumerate() {
        if let Some(id) = reference(&accessor["bufferView"], views.len())
            && image_views[id]
        {
            out.errors.push(format!(
                "accessors[{i}].bufferView {id} is reserved for an image"
            ));
        }
    }
    let samplers = array(&doc["samplers"]);
    for (i, sampler) in samplers.iter().enumerate() {
        if !sampler.is_object() {
            out.errors.push(format!("samplers[{i}] must be an object"));
        }
        for key in ["wrapS", "wrapT", "minFilter", "magFilter"] {
            let Some(val) = sampler.get(key) else {
                continue;
            };
            let valid = match key {
                "wrapS" | "wrapT" => matches!(index(val), Some(33071 | 33648 | 10497)),
                "magFilter" => matches!(index(val), Some(9728 | 9729)),
                _ => matches!(index(val), Some(9728 | 9729 | 9984..=9987)),
            };
            if !valid {
                out.errors.push(format!("samplers[{i}].{key} is invalid"));
            }
        }
    }
    let textures = array(&doc["textures"]);
    out.textures = textures.len();
    for (i, texture) in textures.iter().enumerate() {
        if reference(&texture["source"], out.images.len()).is_none() {
            out.errors
                .push(format!("textures[{i}].source must reference an image"));
        }
        if texture
            .get("sampler")
            .is_some_and(|s| reference(s, samplers.len()).is_none())
        {
            out.errors.push(format!(
                "textures[{i}].sampler does not reference a sampler"
            ));
        }
    }
    let mut uses = vec![0u8; out.images.len()];
    for (i, mat) in array(&doc["materials"]).iter().enumerate() {
        let material = inspect_material(i, mat, textures, &mut uses, out);
        out.materials.push(material);
    }
    // Identical embedded ranges share storage even if multiple texture or image
    // records reference them. Keep rgba8_bytes as original unique source bytes.
    // The shared sizing policy is deliberately conservative here: preflight
    // checks all material definitions, while runtime imports the active scene.
    use std::collections::BTreeMap;
    let mut unique = BTreeMap::<(usize, usize, usize, &str), (usize, u8)>::new();
    for (i, (&flags, img)) in uses.iter().zip(&out.images).enumerate() {
        if flags == 0 || img.width == 0 || img.height == 0 {
            continue;
        }
        let source_key = (
            img.byte_offset.unwrap_or(usize::MAX),
            img.bytes,
            if img.byte_offset.is_some() { 0 } else { i },
            img.mime.as_str(),
        );
        unique
            .entry(source_key)
            .and_modify(|(_, f)| *f |= flags)
            .or_insert((i, flags));
    }
    let mut sources = Vec::with_capacity(unique.len());
    for &(i, flags) in unique.values() {
        let img = &out.images[i];
        if flags == 3 {
            out.warnings.push(format!(
                "images[{i}] is shared between sRGB and linear maps, check the channel assignments"
            ));
        }
        out.rgba8_bytes = out
            .rgba8_bytes
            .saturating_add(u64::from(img.width) * u64::from(img.height) * 4);
        sources.push(texture_budget::Source {
            width: img.width,
            height: img.height,
            variants: flags.count_ones() as u8,
        });
    }
    match texture_budget::plan(&sources) {
        Ok(plan) => {
            let count = plan.shifts.iter().filter(|&&s| s != 0).count();
            if count > 0 {
                out.warnings.push(format!(
                    "Texture budget: up to {count} source image(s) will be reduced during static import to fit 256 MiB including mipmaps (planned {} MiB); original asset unchanged",
                    plan.rgba8_with_mips.div_ceil(1 << 20)
                ));
            }
        }
        Err(err) => out.errors.push(format!("texture budget: {err}")),
    }
    let meshes = array(&doc["meshes"]);
    out.meshes = meshes.len();
    for (i, mesh) in meshes.iter().enumerate() {
        let primitives = array(&mesh["primitives"]);
        if primitives.is_empty() {
            out.errors.push(format!("meshes[{i}] has no primitives"));
        }
        out.primitives += primitives.len();
        for (j, prim) in primitives.iter().enumerate() {
            let at = format!("meshes[{i}].primitives[{j}]");
            if let Err(e) = primitive(&doc, prim, out, &at, &ranges, bin) {
                out.errors.push(format!("{at}: {e:#}"));
            }
        }
    }
    if out.triangles == 0 {
        out.errors.push("no supported triangles in meshes".into());
    }
    Ok(())
}

fn inspect_image(
    img: &Value,
    bin: &[u8],
    views: &[Value],
    ranges: &[Option<Range<usize>>],
    info: &mut Image,
) -> Result<usize> {
    if img.get("uri").is_some() {
        ensure!(
            img.get("bufferView").is_none(),
            "image mixes URI and bufferView"
        );
        bail!("URI images are skipped by Cairn, use pack to embed the image");
    }
    let id = reference(&img["bufferView"], views.len()).context("invalid image bufferView")?;
    let range = ranges[id].clone().context("invalid image byte range")?;
    ensure!(
        views[id].get("byteStride").is_none(),
        "image bufferView cannot be strided"
    );
    let bytes = &bin[range.clone()];
    info.bytes = bytes.len();
    info.sha256 = digest(bytes);
    let (mime, width, height) = image::inspect(bytes)?;
    ensure!(
        width <= texture_budget::MAX_EDGE && height <= texture_budget::MAX_EDGE,
        "{width}x{height} exceeds the 8192px limit"
    );
    info.mime = mime.into();
    info.width = width;
    info.height = height;
    ensure!(
        img["mimeType"] == mime,
        "mimeType must be {mime} for this image"
    );
    Ok(range.start)
}

fn number(value: &Value) -> Option<f32> {
    Some(value.as_f64()? as f32).filter(|v| v.is_finite())
}

fn factor<const N: usize>(
    value: Option<&Value>,
    default: [f32; N],
    at: &str,
    out: &mut Report,
) -> [f32; N] {
    let Some(value) = value else { return default };
    let values = if N == 1 {
        std::slice::from_ref(value)
    } else {
        array(value)
    };
    if values.len() != N
        || !values
            .iter()
            .all(|v| v.as_f64().is_some_and(|v| (0.0..=1.0).contains(&v)))
    {
        out.errors
            .push(format!("{at} must have {N} numeric component(s) in 0..1"));
        return default;
    }
    std::array::from_fn(|i| number(&values[i]).unwrap())
}

fn inspect_material(
    i: usize,
    mat: &Value,
    textures: &[Value],
    uses: &mut [u8],
    out: &mut Report,
) -> Material {
    let at = format!("materials[{i}]");
    let pbr = &mat["pbrMetallicRoughness"];
    if !mat.is_object() || (mat.get("pbrMetallicRoughness").is_some() && !pbr.is_object()) {
        out.errors
            .push(format!("{at} and its pbrMetallicRoughness must be objects"));
    }
    let p = format!("{at}.pbrMetallicRoughness");
    let mut material = Material {
        name: mat["name"].as_str().unwrap_or_default().into(),
        base_color_factor: factor(
            pbr.get("baseColorFactor"),
            [1.; 4],
            &format!("{p}.baseColorFactor"),
            out,
        ),
        metallic_factor: factor(
            pbr.get("metallicFactor"),
            [1.],
            &format!("{p}.metallicFactor"),
            out,
        )[0],
        roughness_factor: factor(
            pbr.get("roughnessFactor"),
            [1.],
            &format!("{p}.roughnessFactor"),
            out,
        )[0],
        normal_scale: 1.,
        maps: Vec::new(),
    };
    if let Some(scale) = mat["normalTexture"].get("scale") {
        if let Some(n) = number(scale) {
            material.normal_scale = n;
        } else {
            out.errors
                .push(format!("{at}.normalTexture.scale must be finite"));
        }
    }
    let emission = factor(
        mat.get("emissiveFactor"),
        [0.; 3],
        &format!("{at}.emissiveFactor"),
        out,
    );
    if mat
        .get("alphaMode")
        .is_some_and(|v| !matches!(v.as_str(), Some("OPAQUE" | "MASK" | "BLEND")))
    {
        out.errors
            .push(format!("{at}.alphaMode must be OPAQUE, MASK or BLEND"));
    }
    if mat.get("doubleSided").is_some_and(|v| !v.is_boolean()) {
        out.errors.push(format!("{at}.doubleSided must be boolean"));
    }
    if mat
        .get("alphaCutoff")
        .is_some_and(|v| number(v).is_none_or(|n| n < 0.))
    {
        out.errors.push(format!(
            "{at}.alphaCutoff must be a finite non-negative number"
        ));
    }
    factor(
        mat["occlusionTexture"].get("strength"),
        [1.],
        &format!("{at}.occlusionTexture.strength"),
        out,
    );
    if mat["doubleSided"] == true
        || matches!(mat["alphaMode"].as_str(), Some("MASK"))
        || emission != [0.; 3]
    {
        out.warnings.push(format!(
            "{at}: static import ignores alpha MASK, double-sided and emissive settings"
        ));
    }
    for (parent, key, srgb, supported) in [
        (pbr, "baseColorTexture", true, true),
        (pbr, "metallicRoughnessTexture", false, true),
        (mat, "normalTexture", false, true),
        (mat, "occlusionTexture", false, false),
        (mat, "emissiveTexture", true, false),
    ] {
        let Some(info) = parent.get(key) else {
            continue;
        };
        let path = if matches!(key, "baseColorTexture" | "metallicRoughnessTexture") {
            format!("{p}.{key}")
        } else {
            format!("{at}.{key}")
        };
        if !supported {
            out.warnings
                .push(format!("{path} ignored by the static importer"));
        }
        if info.get("texCoord").is_some_and(|v| index(v) != Some(0)) {
            out.errors
                .push(format!("{path}.texCoord requires TEXCOORD_0"));
        }
        if info["extensions"].get("KHR_texture_transform").is_some() {
            out.warnings
                .push(format!("{path} texture transform is ignored"));
        }
        let Some(texture) = reference(&info["index"], textures.len()) else {
            out.errors
                .push(format!("{path}.index must reference a texture"));
            continue;
        };
        if let Some(image) = reference(&textures[texture]["source"], uses.len()) {
            if supported {
                uses[image] |= if srgb { 1 } else { 2 };
            }
            material.maps.push(Map {
                slot: key,
                color_space: if srgb { "sRGB" } else { "linear" },
                texture,
                image,
            });
        }
    }
    material
}

fn primitive(
    doc: &Value,
    prim: &Value,
    out: &mut Report,
    at: &str,
    ranges: &[Option<Range<usize>>],
    bin: &[u8],
) -> Result<()> {
    if prim.get("mode").is_some_and(|m| index(m) != Some(4)) {
        out.warnings
            .push(format!("{at} skipped, only TRIANGLES are supported"));
        return Ok(());
    }
    if prim.get("targets").is_some() {
        out.warnings
            .push(format!("{at} morph targets ignored by static import"));
    }
    let attrs = &prim["attributes"];
    if let Some(id) = prim.get("material") {
        let id = reference(id, out.materials.len()).context("invalid material index")?;
        if out.materials[id].maps.iter().any(|m| {
            matches!(
                m.slot,
                "normalTexture" | "baseColorTexture" | "metallicRoughnessTexture"
            )
        }) && attrs.get("TEXCOORD_0").is_none()
        {
            out.errors
                .push(format!("{at}: material {id} needs TEXCOORD_0"));
        }
    }
    let read = |id: &Value, role: &str| {
        accessor(doc, id, role, ranges, bin).with_context(|| role.to_owned())
    };
    let vertices = read(&attrs["POSITION"], "POSITION")?.count;
    for key in ["NORMAL", "TANGENT", "TEXCOORD_0"] {
        if let Some(id) = attrs.get(key) {
            ensure!(
                read(id, key)?.count == vertices,
                "{key} count differs from POSITION"
            );
        }
    }
    let count = if let Some(id) = prim.get("indices") {
        let indices = read(id, "indices")?;
        for data in indices.data.chunks(indices.step).take(indices.count) {
            let mut raw = [0; 4];
            raw[..indices.width].copy_from_slice(&data[..indices.width]);
            ensure!(
                (u32::from_le_bytes(raw) as usize) < vertices,
                "index outside POSITION"
            );
        }
        indices.count
    } else {
        vertices
    };
    ensure!(count.is_multiple_of(3), "incomplete TRIANGLES primitive");
    out.triangles += (count / 3) as u64;
    Ok(())
}

struct Accessor<'a> {
    data: &'a [u8],
    count: usize,
    width: usize,
    step: usize,
}

fn accessor<'a>(
    doc: &Value,
    id: &Value,
    role: &str,
    ranges: &[Option<Range<usize>>],
    bin: &'a [u8],
) -> Result<Accessor<'a>> {
    let list = array(&doc["accessors"]);
    let a = &list[reference(id, list.len()).context("missing or invalid accessor")?];
    ensure!(a.get("sparse").is_none(), "sparse accessor unsupported");
    let count = index(&a["count"])
        .filter(|n| (1..=12_000_000).contains(n))
        .context("invalid accessor count")?;
    let i = reference(&a["bufferView"], ranges.len()).context("invalid bufferView")?;
    let range = ranges[i].clone().context("invalid bufferView range")?;
    let start = a
        .get("byteOffset")
        .map_or(Some(0), index)
        .context("invalid byteOffset")?;
    let data = bin[range].get(start..).context("invalid accessor offset")?;
    let component = index(&a["componentType"]).context("invalid componentType")?;
    let normalized = a
        .get("normalized")
        .map_or(Some(false), Value::as_bool)
        .context("invalid normalized flag")?;
    let (kind, width) = match (role, component, normalized) {
        ("indices", 5121, false) => ("SCALAR", 1),
        ("indices", 5123, false) => ("SCALAR", 2),
        ("indices", 5125, false) => ("SCALAR", 4),
        ("TEXCOORD_0", 5121, true) => ("VEC2", 2),
        ("TEXCOORD_0", 5123, true) => ("VEC2", 4),
        ("TEXCOORD_0", 5126, false) => ("VEC2", 8),
        ("TANGENT", 5126, false) => ("VEC4", 16),
        ("POSITION" | "NORMAL", 5126, false) => ("VEC3", 12),
        _ => bail!("unsupported component type or normalization"),
    };
    ensure!(a["type"] == kind, "expected {kind}");
    let step = index(&doc["bufferViews"][i]["byteStride"]).unwrap_or(width);
    ensure!(
        step >= width && (count - 1) * step + width <= data.len(),
        "accessor exceeds bufferView"
    );
    if component == 5126 {
        for item in data.chunks(step).take(count) {
            let values = item[..width].as_chunks::<4>().0;
            ensure!(
                values.iter().all(|&b| f32::from_le_bytes(b).is_finite()),
                "non-finite attribute"
            );
            if role == "TANGENT" {
                ensure!(
                    f32::from_le_bytes(values[3]).abs() == 1.,
                    "invalid tangent handedness"
                );
            }
        }
    }
    Ok(Accessor {
        data,
        count,
        width,
        step,
    })
}
