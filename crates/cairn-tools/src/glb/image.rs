//! Bounded structural checks only. Pixel and entropy decoding belong to the importer.
use anyhow::{Context, Result, bail, ensure};

pub(super) fn inspect(data: &[u8]) -> Result<(&'static str, u32, u32)> {
    if let Some(bytes) = data.strip_prefix(b"\x89PNG\r\n\x1a\n") {
        let (w, h) = png(bytes)?;
        Ok(("image/png", w, h))
    } else if let Some(bytes) = data.strip_prefix(b"\xff\xd8") {
        let (w, h) = jpeg(bytes)?;
        Ok(("image/jpeg", w, h))
    } else {
        bail!("expected a PNG or JPEG signature")
    }
}

fn png_crc(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            let mut crc = i as u32;
            let mut bit = 0;
            while bit < 8 {
                crc = (crc >> 1) ^ if crc & 1 == 1 { 0xedb8_8320 } else { 0 };
                bit += 1;
            }
            table[i] = crc;
            i += 1;
        }
        table
    };
    !bytes.iter().fold(!0u32, |crc, &b| {
        (crc >> 8) ^ TABLE[(crc as u8 ^ b) as usize]
    })
}

fn png_chunk<'a>(bytes: &mut &'a [u8]) -> Result<(&'a [u8], &'a [u8])> {
    let len = u32::from_be_bytes(*bytes.first_chunk().context("missing PNG chunk length")?);
    ensure!(len <= i32::MAX as u32, "invalid PNG chunk length");
    let chunk = bytes
        .split_off(..len as usize + 12)
        .context("truncated PNG chunk")?;
    let (body, crc) = chunk[4..].split_at(len as usize + 4);
    ensure!(png_crc(body).to_be_bytes() == crc, "PNG chunk CRC mismatch");
    Ok(body.split_at(4))
}

fn png(mut bytes: &[u8]) -> Result<(u32, u32)> {
    let (tag, header) = png_chunk(&mut bytes)?;
    ensure!(tag == b"IHDR" && header.len() == 13, "invalid PNG IHDR");
    let width = u32::from_be_bytes(header[..4].try_into()?);
    let height = u32::from_be_bytes(header[4..8].try_into()?);
    ensure!(width > 0 && height > 0, "empty PNG");
    let color = header[9];
    let valid_depth = match color {
        0 => matches!(header[8], 1 | 2 | 4 | 8 | 16),
        2 | 4 | 6 => matches!(header[8], 8 | 16),
        3 => matches!(header[8], 1 | 2 | 4 | 8),
        _ => false,
    };
    ensure!(
        valid_depth && header[10..12] == [0, 0] && header[12] <= 1,
        "invalid PNG encoding"
    );
    let mut palette = false;
    let mut started = false;
    let mut has_data = false;
    let mut ended = false;
    loop {
        let (tag, payload) = png_chunk(&mut bytes)?;
        match tag {
            b"PLTE" => {
                ensure!(
                    !started
                        && !palette
                        && !matches!(color, 0 | 4)
                        && (3..=768).contains(&payload.len())
                        && payload.len().is_multiple_of(3),
                    "invalid PNG palette"
                );
                palette = true;
            }
            b"IDAT" => {
                ensure!(
                    !ended && (color != 3 || palette),
                    "invalid PNG IDAT order or missing palette"
                );
                started = true;
                has_data |= !payload.is_empty();
            }
            b"IEND" => {
                ensure!(
                    has_data && payload.is_empty() && bytes.is_empty(),
                    "invalid PNG end or missing data"
                );
                return Ok((width, height));
            }
            _ => {
                ensure!(tag[0].is_ascii_lowercase(), "unexpected critical PNG chunk");
                ended = started;
            }
        }
    }
}

fn jpeg(mut bytes: &[u8]) -> Result<(u32, u32)> {
    let mut size = None;
    let mut in_scan = false;
    let mut has_scan = false;
    let mut scan_data = false;
    loop {
        if in_scan {
            let n = bytes
                .iter()
                .position(|&b| b == 0xff)
                .context("missing JPEG EOI")?;
            scan_data |= n > 0;
            bytes = &bytes[n..];
        }
        ensure!(bytes.starts_with(&[0xff]), "expected JPEG marker");
        while bytes.starts_with(&[0xff]) {
            bytes = &bytes[1..];
        }
        let marker = *bytes.split_off_first().context("truncated JPEG marker")?;
        if in_scan {
            // Entropy data escapes 0xff with a zero and may include restart markers.
            match marker {
                0 => {
                    scan_data = true;
                    continue;
                }
                0xd0..=0xd7 => continue,
                _ => ensure!(scan_data, "empty JPEG scan"),
            }
            in_scan = false;
        }
        if marker == 0xd9 {
            ensure!(
                has_scan && bytes.is_empty(),
                "invalid JPEG end or missing scan"
            );
            return size.context("missing JPEG frame");
        }
        ensure!(
            !matches!(marker, 0 | 1 | 0xd0..=0xd8),
            "unexpected JPEG marker"
        );
        let len = u16::from_be_bytes(*bytes.first_chunk().context("missing JPEG segment length")?)
            as usize;
        ensure!(len >= 2, "invalid JPEG segment length");
        let segment = &bytes.split_off(..len).context("truncated JPEG segment")?[2..];
        match marker {
            0xc0..=0xc2 => {
                ensure!(
                    size.is_none()
                        && segment.len() >= 6
                        && segment[5] > 0
                        && segment.len() == 6 + 3 * segment[5] as usize,
                    "invalid JPEG frame"
                );
                let h = u16::from_be_bytes([segment[1], segment[2]]);
                let w = u16::from_be_bytes([segment[3], segment[4]]);
                ensure!(w > 0 && h > 0, "empty JPEG");
                size = Some((u32::from(w), u32::from(h)));
            }
            0xda => {
                ensure!(
                    size.is_some()
                        && !segment.is_empty()
                        && segment[0] > 0
                        && segment.len() == 4 + 2 * segment[0] as usize,
                    "invalid JPEG scan header"
                );
                has_scan = true;
                in_scan = true;
                scan_data = false;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
pub(super) const TINY_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4, 0,
    0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15, 0, 1, 5, 1, 1,
    39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_checks_crc_and_end() {
        assert_eq!(inspect(TINY_PNG).unwrap(), ("image/png", 1, 1));
        let mut corrupt = TINY_PNG.to_vec();
        corrupt[43] ^= 1;
        assert!(inspect(&corrupt).is_err());
        for n in 0..TINY_PNG.len() {
            assert!(inspect(&TINY_PNG[..n]).is_err());
        }
    }

    #[test]
    fn jpeg_checks_frame_scan_and_end() {
        // Structural fixture with a stuffed byte, restart marker and a second scan.
        let jpeg = [
            0xff, 0xd8, 0xff, 0xc2, 0, 11, 8, 0, 2, 0, 3, 1, 1, 0x11, 0, 0xff, 0xda, 0, 8, 1, 1, 0,
            0, 0, 0, 0xff, 0, 0xff, 0xd0, 23, 0xff, 0xda, 0, 8, 1, 1, 0, 1, 63, 0, 42, 0xff, 0xd9,
        ];
        assert_eq!(inspect(&jpeg).unwrap(), ("image/jpeg", 3, 2));
        for n in 0..jpeg.len() {
            assert!(inspect(&jpeg[..n]).is_err());
        }
    }
}
