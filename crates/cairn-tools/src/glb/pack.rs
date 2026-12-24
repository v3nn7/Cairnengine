use super::{Container, Report, check, image, validate};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{
    Value, json,
    value::{RawValue, to_raw_value},
};
use std::{
    collections::BTreeMap,
    fs::File,
    io::Read,
    path::{Component, Path},
};

// Preserve untouched JSON values (in particular extensions, extras and decimal
// numbers) verbatim. Only rewrite the three tables affected by embedding.
type Object = BTreeMap<String, Box<RawValue>>;
const LIMIT: usize = 512 * 1024 * 1024;

fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), "expected a regular file");
    ensure!(
        metadata.len() <= limit as u64,
        "exceeded 512 MiB packing budget"
    );
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "exceeded 512 MiB packing budget");
    Ok(bytes)
}

/// Read a single-buffer glTF or GLB. Returns the report and, only if valid,
/// a complete GLB ready to write. Existing self-contained GLBs pass through
/// byte for byte. I/O and conversion failures are returned as errors.
pub fn pack(source: &Path) -> Result<(Report, Option<Vec<u8>>)> {
    pack_observed(source, &mut |_, _| Ok(()))
}

// Record the exact bytes that produced the candidate, including local resources;
// the unchanged public pack() API does not pay for extra hashing.
pub(super) fn pack_observed(
    source: &Path,
    observe: &mut dyn FnMut(&Path, &[u8]) -> Result<()>,
) -> Result<(Report, Option<Vec<u8>>)> {
    let bytes = read(source, LIMIT)?;
    observe(source, &bytes)?;
    let binary = source
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("glb"));
    let glb = if binary {
        Container::parse(&bytes)?
    } else {
        ensure!(
            source
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("gltf")),
            "expected .gltf or .glb"
        );
        Container {
            json: &bytes,
            bin: None,
            trailing: &[],
        }
    };
    let mut root: Object = serde_json::from_slice(glb.json).context("glTF JSON")?;
    let [mut buffer]: [Object; 1] =
        serde_json::from_str(root.get("buffers").context("missing buffers")?.get())
            .context("expected one glTF buffer")?;
    let mut images: Vec<Object> = root
        .get("images")
        .map(|a| serde_json::from_str(a.get()))
        .transpose()?
        .unwrap_or_default();
    let external_images = images.iter().any(|i| i.contains_key("uri"));
    if binary && !buffer.contains_key("uri") && !external_images {
        return Ok(validated(bytes));
    }

    let folder = source
        .canonicalize()?
        .parent()
        .context("missing source directory")?
        .to_owned();
    let length: usize = serde_json::from_str(
        buffer
            .get("byteLength")
            .context("missing buffer length")?
            .get(),
    )?;
    let mut bin = match (glb.bin, buffer.remove("uri")) {
        (Some(bin), None) => {
            validate::buffer_length(bin, length)?;
            bin.to_owned()
        }
        (None, Some(uri)) => {
            let data = resource(&folder, &uri, LIMIT, false, observe).context("buffers[0].uri")?;
            ensure!(
                data.len() == length,
                "buffers[0].byteLength does not match the external buffer"
            );
            data
        }
        _ => bail!("expected either a BIN chunk or one buffer URI"),
    };
    if external_images {
        let mut views: Vec<Box<RawValue>> = root
            .get("bufferViews")
            .map(|a| serde_json::from_str(a.get()))
            .transpose()?
            .unwrap_or_default();
        // Appending new data must never make a bad reference appear valid.
        for (i, view) in views.iter().enumerate() {
            let view: Value = serde_json::from_str(view.get())?;
            validate::view(&view, length).with_context(|| format!("bufferViews[{i}]"))?;
        }
        let original_count = views.len();
        for (i, img) in images.iter_mut().enumerate() {
            let Some(uri) = img.remove("uri") else {
                let id: usize = serde_json::from_str(
                    img.get("bufferView")
                        .with_context(|| format!("images[{i}] has no source"))?
                        .get(),
                )?;
                ensure!(id < original_count, "images[{i}].bufferView out of range");
                continue;
            };
            ensure!(
                !img.contains_key("bufferView"),
                "images[{i}] mixes URI and bufferView"
            );
            pad(&mut bin, 0);
            let data = resource(&folder, &uri, LIMIT - bin.len(), true, observe)
                .with_context(|| format!("images[{i}].uri"))?;
            let (mime, _, _) = image::inspect(&data).with_context(|| format!("images[{i}]"))?;
            if let Some(declared) = img.get("mimeType") {
                ensure!(
                    serde_json::from_str::<String>(declared.get())? == mime,
                    "images[{i}].mimeType disagrees with bytes"
                );
            }
            img.insert("mimeType".into(), to_raw_value(mime)?);
            img.insert("bufferView".into(), to_raw_value(&views.len())?);
            views.push(to_raw_value(
                &json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": data.len()}),
            )?);
            bin.extend_from_slice(&data);
        }
        root.insert("images".into(), to_raw_value(&images)?);
        root.insert("bufferViews".into(), to_raw_value(&views)?);
        buffer.insert("byteLength".into(), to_raw_value(&bin.len())?);
    }
    root.insert("buffers".into(), to_raw_value(&[buffer])?);
    Ok(validated(encode(
        serde_json::to_vec(&root)?,
        bin,
        glb.trailing,
    )?))
}

fn validated(bytes: Vec<u8>) -> (Report, Option<Vec<u8>>) {
    let report = check(&bytes);
    let ok = report.errors.is_empty();
    (report, ok.then_some(bytes))
}

fn pad(data: &mut Vec<u8>, byte: u8) {
    data.resize(data.len().next_multiple_of(4), byte);
}

pub(super) fn encode(mut json: Vec<u8>, mut bin: Vec<u8>, trailing: &[u8]) -> Result<Vec<u8>> {
    pad(&mut json, b' ');
    pad(&mut bin, 0);
    let len = 28 + json.len() + bin.len() + trailing.len();
    let len = u32::try_from(len).context("GLB exceeds 32-bit length")?;
    let mut out = Vec::with_capacity(len as usize);
    out.extend_from_slice(b"glTF\x02\x00\x00\x00");
    out.extend_from_slice(&len.to_le_bytes());
    for (tag, data) in [(b"JSON", json), (b"BIN\0", bin)] {
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(&data);
    }
    out.extend_from_slice(trailing);
    Ok(out)
}

fn resource(
    root: &Path,
    raw: &RawValue,
    limit: usize,
    image: bool,
    observe: &mut dyn FnMut(&Path, &[u8]) -> Result<()>,
) -> Result<Vec<u8>> {
    let uri: String = serde_json::from_str(raw.get())?;
    if let Some(data) = uri.strip_prefix("data:") {
        let (mime, encoded) = data
            .split_once(";base64,")
            .context("expected a base64 data URI")?;
        let bytes = base64(encoded, limit)?;
        if image {
            ensure!(
                image::inspect(&bytes)?.0 == mime,
                "data URI MIME disagrees with image"
            );
        } else {
            ensure!(
                matches!(mime, "application/octet-stream" | "application/gltf-buffer"),
                "unsupported buffer data URI"
            );
        }
        return Ok(bytes);
    }
    ensure!(
        !uri.contains(['?', '#']),
        "URI query or fragment is unsupported"
    );
    let mut input = uri.bytes();
    let mut path = Vec::new();
    while let Some(b) = input.next() {
        let decoded = if b == b'%' {
            let mut hex = || {
                input
                    .next()
                    .and_then(|c| (c as char).to_digit(16))
                    .context("invalid percent escape")
            };
            (hex()? * 16 + hex()?) as u8
        } else {
            b
        };
        path.push(decoded);
    }
    let path = std::str::from_utf8(&path)?;
    ensure!(
        !path.contains([':', '\\', '\0'])
            && Path::new(path)
                .components()
                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir)),
        "use a relative resource path below the input directory"
    );
    let resolved = root
        .join(path)
        .canonicalize()
        .with_context(|| format!("cannot resolve {path:?}"))?;
    ensure!(
        resolved.starts_with(root) && resolved.is_file(),
        "resource must be a file inside the input directory"
    );
    let bytes = read(&resolved, limit)?;
    observe(&root.join(path), &bytes)?;
    Ok(bytes)
}

fn base64(encoded: &str, limit: usize) -> Result<Vec<u8>> {
    let invalid = "invalid base64 data URI";
    ensure!(encoded.len().is_multiple_of(4), "{invalid}");
    let body = encoded.trim_end_matches('=');
    ensure!(encoded.len() - body.len() <= 2, "{invalid}");
    let len = body.len() / 4 * 3 + (body.len() % 4 * 6 / 8);
    ensure!(len <= limit, "exceeded 512 MiB packing budget");
    let mut bytes = Vec::with_capacity(len);
    let (mut acc, mut bits) = (0u16, 0);
    for b in body.bytes() {
        let digit = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => bail!("{invalid}"),
        };
        acc = (acc << 6) | u16::from(digit);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((acc >> bits) as u8);
        }
    }
    ensure!(acc & ((1 << bits) - 1) == 0, "{invalid}");
    Ok(bytes)
}
