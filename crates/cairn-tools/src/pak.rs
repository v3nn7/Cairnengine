//! Binary asset archive (`CAIRNPAK` v1) with TOC indexing and FNV-1a integrity verification.

use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const PAK_MAGIC: &[u8; 8] = b"CAIRNPAK";
const PAK_VERSION: u32 = 1;

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xCBF2_9CE4_8422_2325_u64;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01B3);
    }
    hash
}

#[derive(Debug, Clone, Default)]
pub struct PakArchive {
    entries: BTreeMap<String, Vec<u8>>,
}

impl PakArchive {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, virtual_path: impl Into<String>, data: Vec<u8>) {
        self.entries.insert(virtual_path.into(), data);
    }

    pub fn get(&self, virtual_path: &str) -> Option<&[u8]> {
        self.entries.get(virtual_path).map(|v| v.as_slice())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn list(&self) -> Vec<&str> {
        self.entries.keys().map(|s| s.as_str()).collect()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(PAK_MAGIC);
        out.extend_from_slice(&PAK_VERSION.to_le_bytes());
        out.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());

        for (name, data) in &self.entries {
            let name_bytes = name.as_bytes();
            let checksum = fnv1a_64(data);
            out.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(&(data.len() as u64).to_le_bytes());
            out.extend_from_slice(&checksum.to_le_bytes());
            out.extend_from_slice(data);
        }
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 16 || &bytes[0..8] != PAK_MAGIC {
            bail!("Invalid CAIRNPAK magic header");
        }
        let version = u32::from_le_bytes(bytes[8..12].try_into()?);
        if version != PAK_VERSION {
            bail!("Unsupported CAIRNPAK version: {version}");
        }
        let count = u32::from_le_bytes(bytes[12..16].try_into()?) as usize;
        let mut cursor = 16usize;
        let mut entries = BTreeMap::new();

        for _ in 0..count {
            if cursor + 4 > bytes.len() {
                bail!("Truncated CAIRNPAK entry name length");
            }
            let name_len = u32::from_le_bytes(bytes[cursor..cursor + 4].try_into()?) as usize;
            cursor += 4;
            if cursor + name_len + 16 > bytes.len() {
                bail!("Truncated CAIRNPAK entry header");
            }
            let name = String::from_utf8(bytes[cursor..cursor + name_len].to_vec())
                .context("Invalid UTF-8 path in CAIRNPAK")?;
            cursor += name_len;
            let data_len = u64::from_le_bytes(bytes[cursor..cursor + 8].try_into()?) as usize;
            cursor += 8;
            let expected_hash = u64::from_le_bytes(bytes[cursor..cursor + 8].try_into()?);
            cursor += 8;
            if cursor + data_len > bytes.len() {
                bail!("Truncated CAIRNPAK payload for '{name}'");
            }
            let payload = bytes[cursor..cursor + data_len].to_vec();
            cursor += data_len;
            let actual_hash = fnv1a_64(&payload);
            if actual_hash != expected_hash {
                bail!("Checksum mismatch in CAIRNPAK entry '{name}'");
            }
            entries.insert(name, payload);
        }
        Ok(Self { entries })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        cairn_base::atomic_write(path, &self.to_bytes())
            .with_context(|| format!("Failed to save PAK: {}", path.display()))
    }

    pub fn load(path: &Path) -> Result<Self> {
        let bytes =
            fs::read(path).with_context(|| format!("Failed to read PAK: {}", path.display()))?;
        Self::from_bytes(&bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pak_archive_roundtrips_and_detects_corruption() {
        let mut pak = PakArchive::new();
        pak.insert("shaders/main.wgsl", b"@fragment fn fs() {}".to_vec());
        pak.insert("scenes/main.cairn", b"{\"name\":\"Main\"}".to_vec());
        let mut raw = pak.to_bytes();

        let decoded = PakArchive::from_bytes(&raw).unwrap();
        assert_eq!(decoded.len(), 2);
        assert_eq!(
            decoded.get("shaders/main.wgsl"),
            Some(&b"@fragment fn fs() {}"[..])
        );

        // Flip a byte in payload to verify checksum rejection
        let last = raw.len() - 1;
        raw[last] ^= 0xFF;
        assert!(PakArchive::from_bytes(&raw).is_err());
    }
}
