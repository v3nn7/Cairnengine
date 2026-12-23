//! A file contains a fixed preamble, one snapshot frame and zero or more edit frames.
//! Each frame is LE revision:u64, JSON length:u32, JSON bytes, chained CRC-32:u32.

use super::{FORMAT_VERSION, JournalError, MAX_BATCH_EDITS, Result, apply};
use crate::{
    voxel_runtime::TerrainRuntime,
    voxel_world::{VoxelEdit, VoxelWorldSave},
};
use std::{
    fs::{self, File},
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

const MAGIC: &[u8; 8] = b"CVOXJRNL";
const PREAMBLE: u64 = 10;
const MAX_SNAPSHOT_BYTES: usize = 64 * 1024 * 1024;
const MAX_BATCH_BYTES: usize = 6 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(super) struct Head {
    pub revision: u64,
    end: u64,
    crc: u32,
}

impl Head {
    fn next(self) -> Result<u64> {
        self.revision
            .checked_add(1)
            .ok_or(JournalError::RevisionOverflow)
    }
}

struct Lock<'a>(&'a File);

impl Drop for Lock<'_> {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// CRC-32/ISO-HDLC, extended from the preceding frame's checksum.
fn crc32(previous: u32, bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < table.len() {
            let mut v = i as u32;
            let mut bit = 0;
            while bit < 8 {
                v = if v & 1 == 0 {
                    v >> 1
                } else {
                    (v >> 1) ^ 0xedb8_8320
                };
                bit += 1;
            }
            table[i] = v;
            i += 1;
        }
        table
    };
    let mut crc = !previous;
    for &byte in bytes {
        crc = (crc >> 8) ^ TABLE[((crc as u8) ^ byte) as usize];
    }
    !crc
}

fn limit(previous: Option<Head>) -> usize {
    if previous.is_some() {
        MAX_BATCH_BYTES
    } else {
        MAX_SNAPSHOT_BYTES
    }
}

fn frame(
    previous: Option<Head>,
    revision: u64,
    data: &(impl serde::Serialize + ?Sized),
) -> Result<(Head, Vec<u8>)> {
    let mut bytes = vec![0; 12];
    serde_json::to_writer(&mut bytes, data)?;
    let length = bytes.len() - 12;
    if length > limit(previous) {
        return Err(JournalError::TooLarge);
    }
    bytes[..8].copy_from_slice(&revision.to_le_bytes());
    bytes[8..12].copy_from_slice(&(length as u32).to_le_bytes());
    let crc = crc32(previous.map_or(0, |p| p.crc), &bytes);
    bytes.extend_from_slice(&crc.to_le_bytes());
    let end = previous.map_or(PREAMBLE, |p| p.end) + bytes.len() as u64;
    Ok((Head { revision, end, crc }, bytes))
}

pub(super) fn create(path: &Path, revision: u64, world: &VoxelWorldSave) -> Result<(File, Head)> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let (head, bytes) = frame(None, revision, world)?;
    let (tmp, mut file) = loop {
        let serial = SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_file_name(format!(".cairn-voxel-{}-{serial}.tmp", std::process::id()));
        if tmp == path {
            continue;
        }
        match File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    };
    // Publish only a synced, complete checkpoint. Linking also prevents an
    // existing destination from being replaced by a competing creator.
    let publish = (|| -> io::Result<()> {
        file.write_all(MAGIC)?;
        file.write_all(&FORMAT_VERSION.to_le_bytes())?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::hard_link(&tmp, path)
    })();
    let _ = fs::remove_file(tmp);
    publish?;
    #[cfg(unix)]
    {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        File::open(parent)?.sync_all()?;
    }
    Ok((file, head))
}

pub(super) fn append(mut file: &File, head: Head, batch: &[VoxelEdit]) -> Result<Head> {
    // Encode before locking. Other readers can still replay the preceding revision.
    let pending = if batch.is_empty() {
        None
    } else {
        Some(frame(Some(head), head.next()?, batch)?)
    };
    file.lock()?;
    let _guard = Lock(file);
    // The journal never replaces or truncates committed records. An old handle
    // must reopen if a different writer has extended the same file.
    if file.metadata()?.len() != head.end {
        return Err(JournalError::StaleWriter);
    }
    file.seek(SeekFrom::End(-4))?;
    let mut seal = [0; 4];
    file.read_exact(&mut seal)?;
    if u32::from_le_bytes(seal) != head.crc {
        return Err(JournalError::StaleWriter);
    }
    let Some((next, bytes)) = pending else {
        return Ok(head);
    };
    if let Err(write) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
        if let Err(rollback) = file.set_len(head.end).and_then(|()| file.sync_all()) {
            return Err(JournalError::UncertainCommit { write, rollback });
        }
        return Err(write.into());
    }
    Ok(next)
}

fn read_frame(
    reader: &mut impl Read,
    size: u64,
    previous: Option<Head>,
) -> Result<(Head, Vec<u8>)> {
    let incomplete = || JournalError::Truncated {
        last_good: previous.map(|p| p.revision),
    };
    let start = previous.map_or(PREAMBLE, |p| p.end);
    if size.saturating_sub(start) < 16 {
        return Err(incomplete());
    }
    let mut header = [0; 12];
    reader.read_exact(&mut header)?;
    let revision = u64::from_le_bytes(header[..8].try_into().unwrap());
    let length = u32::from_le_bytes(header[8..].try_into().unwrap()) as usize;
    if length > limit(previous) {
        return Err(JournalError::TooLarge);
    }
    let end = start + 16 + length as u64;
    if end > size {
        return Err(incomplete());
    }
    let mut payload = vec![0; length];
    reader.read_exact(&mut payload)?;
    let mut seal = [0; 4];
    reader.read_exact(&mut seal)?;
    let crc = crc32(crc32(previous.map_or(0, |p| p.crc), &header), &payload);
    if u32::from_le_bytes(seal) != crc {
        return Err(JournalError::Checksum(revision));
    }
    if let Some(previous) = previous {
        let expected = previous.next()?;
        if revision != expected {
            return Err(JournalError::RevisionMismatch {
                expected,
                actual: revision,
            });
        }
    }
    Ok((Head { revision, end, crc }, payload))
}

pub(super) fn read(file: &File, through: Option<u64>) -> Result<(TerrainRuntime, Head)> {
    file.lock_shared()?;
    let _guard = Lock(file);
    let size = file.metadata()?.len();
    if size < PREAMBLE {
        return Err(JournalError::Truncated { last_good: None });
    }
    decode(BufReader::new(file), size, through)
}

fn decode(
    mut reader: impl Read,
    size: u64,
    through: Option<u64>,
) -> Result<(TerrainRuntime, Head)> {
    let mut magic = [0; 8];
    let mut version = [0; 2];
    reader.read_exact(&mut magic)?;
    reader.read_exact(&mut version)?;
    if &magic != MAGIC {
        return Err(JournalError::BadMagic);
    }
    let version = u16::from_le_bytes(version);
    if version != FORMAT_VERSION {
        return Err(JournalError::UnsupportedFormat(version));
    }

    let (mut head, payload) = read_frame(&mut reader, size, None)?;
    let mut runtime = TerrainRuntime::from_snapshot(serde_json::from_slice(&payload)?)?;
    drop(payload);
    if let Some(v) = through
        && v < head.revision
    {
        return Err(JournalError::RevisionUnavailable(v));
    }
    while head.end < size && through != Some(head.revision) {
        let (next, payload) = read_frame(&mut reader, size, Some(head))?;
        let edits: Vec<VoxelEdit> = serde_json::from_slice(&payload)?;
        if edits.is_empty()
            || edits.len() > MAX_BATCH_EDITS
            || edits.windows(2).any(|w| w[0].position >= w[1].position)
            || edits
                .iter()
                .any(|e| runtime.world().voxel(e.position) == e.value)
        {
            return Err(JournalError::InvalidBatch(next.revision));
        }
        apply(&mut runtime, &edits);
        head = next;
    }
    if let Some(v) = through
        && v != head.revision
    {
        return Err(JournalError::RevisionUnavailable(v));
    }
    Ok((runtime, head))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_reference_and_split_input_agree() {
        assert_eq!(crc32(0, b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(crc32(0, b"1234"), b"56789"), 0xcbf4_3926);
    }

    #[test]
    fn valid_checksums_do_not_permit_gaps_duplicates_or_reordering() {
        let previous = Head {
            revision: 3,
            end: 100,
            crc: 42,
        };
        for revision in [2, 3, 5] {
            let (next, bytes) = frame(Some(previous), revision, &[1]).unwrap();
            assert!(matches!(
                read_frame(&mut bytes.as_slice(), next.end, Some(previous)),
                Err(JournalError::RevisionMismatch { expected: 4, actual }) if actual == revision
            ));
        }
    }

    #[test]
    fn correctly_sealed_but_invalid_edits_do_not_replay() {
        let save = TerrainRuntime::new(12).snapshot();
        let (checkpoint, first) = frame(None, 7, &save).unwrap();
        let edit = VoxelEdit {
            position: [0, 80, 1],
            value: 99,
        };
        for invalid in [
            vec![],
            vec![edit, edit],
            vec![VoxelEdit { value: 0, ..edit }],
            vec![
                edit,
                VoxelEdit {
                    position: [-1, 90, 1],
                    ..edit
                },
            ],
        ] {
            let (last, body) = frame(Some(checkpoint), 8, &invalid).unwrap();
            let bytes = [
                MAGIC.as_slice(),
                &FORMAT_VERSION.to_le_bytes(),
                &first,
                &body,
            ]
            .concat();
            assert!(matches!(
                decode(bytes.as_slice(), last.end, None),
                Err(JournalError::InvalidBatch(8))
            ));
        }
    }
}
