//! Chunked binary asset transfer with FNV-1a integrity verification and out-of-order reassembly.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Default payload size (in bytes) for each chunk produced by [`split_into_chunks`].
pub const DEFAULT_CHUNK_SIZE: usize = 64 * 1024;

const FNV1A_64_OFFSET_BASIS: u64 = 0xCBF2_9CE4_8422_2325;
const FNV1A_64_PRIME: u64 = 0x0100_0000_01B3;

/// Computes the 64-bit FNV-1a checksum of `bytes`.
///
/// Matches the checksum algorithm used by `cairn_tools::pak`.
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV1A_64_OFFSET_BASIS;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(FNV1A_64_PRIME);
    }
    hash
}

/// Transfer metadata describing a chunked asset payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetTransferMeta {
    pub asset_id: String,
    pub total_bytes: u64,
    pub chunk_size: usize,
    pub total_chunks: u32,
    /// FNV-1a 64-bit checksum of the full reassembled asset.
    pub checksum: u64,
}

/// A single self-verifying chunk of an [`AssetTransfer`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetChunk {
    pub asset_id: String,
    pub index: u32,
    pub total_chunks: u32,
    /// FNV-1a 64-bit checksum of `data`.
    pub checksum: u64,
    pub data: Vec<u8>,
}

impl AssetChunk {
    /// Returns `true` if the chunk payload matches its recorded FNV-1a checksum.
    pub fn verify_checksum(&self) -> bool {
        fnv1a_64(&self.data) == self.checksum
    }
}

/// A complete asset split into indexed chunks with metadata for transport and reassembly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetTransfer {
    pub meta: AssetTransferMeta,
    pub chunks: Vec<AssetChunk>,
}

impl AssetTransfer {
    /// Splits `data` into chunks of at most `chunk_size` bytes.
    ///
    /// A `chunk_size` of `0` is clamped to `1`.
    pub fn split(asset_id: impl Into<String>, data: &[u8], chunk_size: usize) -> Self {
        split_into_chunks(asset_id, data, chunk_size)
    }

    /// Creates a new [`AssetChunkAssembler`] initialized with this transfer's metadata.
    pub fn assembler(&self) -> AssetChunkAssembler {
        AssetChunkAssembler::new(self.meta.clone())
    }
}

/// Splits `data` into an [`AssetTransfer`] with chunks of at most `chunk_size` bytes.
///
/// An empty payload produces `0` chunks with `total_bytes == 0` and the FNV-1a checksum of `&[]`.
/// A `chunk_size` of `0` is clamped to `1`.
pub fn split_into_chunks(
    asset_id: impl Into<String>,
    data: &[u8],
    chunk_size: usize,
) -> AssetTransfer {
    let asset_id = asset_id.into();
    let effective_chunk_size = chunk_size.max(1);
    let total_bytes = data.len() as u64;
    let total_checksum = fnv1a_64(data);

    let chunk_slices: Vec<&[u8]> = if data.is_empty() {
        Vec::new()
    } else {
        data.chunks(effective_chunk_size).collect()
    };
    let total_chunks = chunk_slices.len() as u32;

    let chunks = chunk_slices
        .into_iter()
        .enumerate()
        .map(|(idx, slice)| AssetChunk {
            asset_id: asset_id.clone(),
            index: idx as u32,
            total_chunks,
            checksum: fnv1a_64(slice),
            data: slice.to_vec(),
        })
        .collect();

    AssetTransfer {
        meta: AssetTransferMeta {
            asset_id,
            total_bytes,
            chunk_size: effective_chunk_size,
            total_chunks,
            checksum: total_checksum,
        },
        chunks,
    }
}

/// Outcome of inserting an [`AssetChunk`] into an [`AssetChunkAssembler`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkInsertStatus {
    /// Chunk was verified and stored; more chunks are still needed.
    Accepted {
        index: u32,
        received: u32,
        total: u32,
    },
    /// Chunk index was already received and verified; ignored idempotently.
    Duplicate { index: u32 },
    /// Chunk was verified and stored, and all chunks have now been received.
    Complete { total_bytes: u64, checksum: u64 },
}

/// Errors produced during chunk insertion or asset reassembly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetTransferError {
    AssetIdMismatch {
        expected: String,
        got: String,
    },
    InvalidChunkCount {
        expected: u32,
        got: u32,
    },
    ChunkIndexOutOfRange {
        index: u32,
        total_chunks: u32,
    },
    ChunkChecksumMismatch {
        index: u32,
        expected: u64,
        actual: u64,
    },
    Incomplete {
        received: u32,
        total_chunks: u32,
    },
    TotalSizeMismatch {
        expected: u64,
        actual: u64,
    },
    AssetChecksumMismatch {
        expected: u64,
        actual: u64,
    },
}

impl fmt::Display for AssetTransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AssetIdMismatch { expected, got } => {
                write!(f, "asset id mismatch: expected '{expected}', got '{got}'")
            }
            Self::InvalidChunkCount { expected, got } => {
                write!(f, "chunk count mismatch: expected {expected}, got {got}")
            }
            Self::ChunkIndexOutOfRange {
                index,
                total_chunks,
            } => write!(
                f,
                "chunk index {index} out of range for {total_chunks} total chunks"
            ),
            Self::ChunkChecksumMismatch {
                index,
                expected,
                actual,
            } => write!(
                f,
                "chunk {index} FNV-1a checksum mismatch: expected {expected:#018x}, got {actual:#018x}"
            ),
            Self::Incomplete {
                received,
                total_chunks,
            } => write!(
                f,
                "asset transfer incomplete: received {received}/{total_chunks} chunks"
            ),
            Self::TotalSizeMismatch { expected, actual } => {
                write!(
                    f,
                    "assembled asset size mismatch: expected {expected} bytes, got {actual} bytes"
                )
            }
            Self::AssetChecksumMismatch { expected, actual } => write!(
                f,
                "assembled asset FNV-1a checksum mismatch: expected {expected:#018x}, got {actual:#018x}"
            ),
        }
    }
}

impl std::error::Error for AssetTransferError {}

/// Reassembles an asset from verified chunks that may arrive in any order.
#[derive(Debug, Clone)]
pub struct AssetChunkAssembler {
    meta: AssetTransferMeta,
    chunks: BTreeMap<u32, Vec<u8>>,
    received_bytes: u64,
}

impl AssetChunkAssembler {
    /// Creates a new assembler expecting the chunks described by `meta`.
    pub fn new(meta: AssetTransferMeta) -> Self {
        Self {
            meta,
            chunks: BTreeMap::new(),
            received_bytes: 0,
        }
    }

    /// Returns the transfer metadata this assembler validates against.
    pub fn meta(&self) -> &AssetTransferMeta {
        &self.meta
    }

    /// Returns the number of unique verified chunks received so far.
    pub fn received_chunks(&self) -> usize {
        self.chunks.len()
    }

    /// Returns the total number of chunks expected for this transfer.
    pub fn total_chunks(&self) -> usize {
        self.meta.total_chunks as usize
    }

    /// Returns the total number of unique payload bytes received so far.
    pub fn received_bytes(&self) -> u64 {
        self.received_bytes
    }

    /// Returns `true` when all expected chunks have been received.
    pub fn is_complete(&self) -> bool {
        self.chunks.len() == self.meta.total_chunks as usize
    }

    /// Returns the transfer progress ratio in `0.0..=1.0`.
    ///
    /// Returns `1.0` for empty transfers (`total_chunks == 0`).
    pub fn progress(&self) -> f32 {
        if self.meta.total_chunks == 0 {
            return 1.0;
        }
        (self.chunks.len() as f32 / self.meta.total_chunks as f32).clamp(0.0, 1.0)
    }

    /// Returns the missing chunk indices in ascending order.
    pub fn missing_indices(&self) -> Vec<u32> {
        (0..self.meta.total_chunks)
            .filter(|idx| !self.chunks.contains_key(idx))
            .collect()
    }

    /// Validates and inserts a chunk, supporting out-of-order and duplicate delivery.
    pub fn insert_chunk(
        &mut self,
        chunk: AssetChunk,
    ) -> Result<ChunkInsertStatus, AssetTransferError> {
        if chunk.asset_id != self.meta.asset_id {
            return Err(AssetTransferError::AssetIdMismatch {
                expected: self.meta.asset_id.clone(),
                got: chunk.asset_id,
            });
        }
        if chunk.total_chunks != self.meta.total_chunks {
            return Err(AssetTransferError::InvalidChunkCount {
                expected: self.meta.total_chunks,
                got: chunk.total_chunks,
            });
        }
        if chunk.index >= self.meta.total_chunks {
            return Err(AssetTransferError::ChunkIndexOutOfRange {
                index: chunk.index,
                total_chunks: self.meta.total_chunks,
            });
        }

        let actual_checksum = fnv1a_64(&chunk.data);
        if actual_checksum != chunk.checksum {
            return Err(AssetTransferError::ChunkChecksumMismatch {
                index: chunk.index,
                expected: chunk.checksum,
                actual: actual_checksum,
            });
        }

        if self.chunks.contains_key(&chunk.index) {
            return Ok(ChunkInsertStatus::Duplicate { index: chunk.index });
        }

        self.received_bytes += chunk.data.len() as u64;
        self.chunks.insert(chunk.index, chunk.data);

        let received = self.chunks.len() as u32;
        if received == self.meta.total_chunks {
            Ok(ChunkInsertStatus::Complete {
                total_bytes: self.meta.total_bytes,
                checksum: self.meta.checksum,
            })
        } else {
            Ok(ChunkInsertStatus::Accepted {
                index: chunk.index,
                received,
                total: self.meta.total_chunks,
            })
        }
    }

    /// Reassembles the full asset payload and verifies total byte length and FNV-1a checksum.
    pub fn assemble(&self) -> Result<Vec<u8>, AssetTransferError> {
        if !self.is_complete() {
            return Err(AssetTransferError::Incomplete {
                received: self.chunks.len() as u32,
                total_chunks: self.meta.total_chunks,
            });
        }

        let mut output = Vec::with_capacity(self.meta.total_bytes as usize);
        for chunk in self.chunks.values() {
            output.extend_from_slice(chunk);
        }
        Self::verify_assembled(&self.meta, output)
    }

    /// Consumes the assembler, reassembles the asset payload, and verifies size and FNV-1a checksum.
    pub fn into_bytes(self) -> Result<Vec<u8>, AssetTransferError> {
        if !self.is_complete() {
            return Err(AssetTransferError::Incomplete {
                received: self.chunks.len() as u32,
                total_chunks: self.meta.total_chunks,
            });
        }

        let mut output = Vec::with_capacity(self.meta.total_bytes as usize);
        for chunk in self.chunks.into_values() {
            output.extend_from_slice(&chunk);
        }
        Self::verify_assembled(&self.meta, output)
    }

    fn verify_assembled(
        meta: &AssetTransferMeta,
        output: Vec<u8>,
    ) -> Result<Vec<u8>, AssetTransferError> {
        let actual_size = output.len() as u64;
        if actual_size != meta.total_bytes {
            return Err(AssetTransferError::TotalSizeMismatch {
                expected: meta.total_bytes,
                actual: actual_size,
            });
        }
        let actual_checksum = fnv1a_64(&output);
        if actual_checksum != meta.checksum {
            return Err(AssetTransferError::AssetChecksumMismatch {
                expected: meta.checksum,
                actual: actual_checksum,
            });
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv1a_64_matches_known_vectors() {
        assert_eq!(fnv1a_64(b""), 0xCBF2_9CE4_8422_2325);
        assert_eq!(fnv1a_64(b"a"), 0xAF63_DC4C_8601_EC8C);
        assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_F739_67E8);
    }

    #[test]
    fn split_and_reassemble_out_of_order_with_progress() {
        let payload: Vec<u8> = (0..100).map(|i| (i * 7 % 256) as u8).collect();
        let transfer = split_into_chunks("textures/albedo.bin", &payload, 24);

        assert_eq!(transfer.meta.total_bytes, 100);
        assert_eq!(transfer.meta.total_chunks, 5);
        assert_eq!(transfer.chunks.len(), 5);
        assert!(transfer.chunks.iter().all(|c| c.verify_checksum()));

        let mut assembler = transfer.assembler();
        assert!(!assembler.is_complete());
        assert_eq!(assembler.progress(), 0.0);
        assert_eq!(assembler.missing_indices(), vec![0, 1, 2, 3, 4]);

        let order = [4, 1, 3, 0, 2];
        for (step, &idx) in order.iter().enumerate() {
            let status = assembler
                .insert_chunk(transfer.chunks[idx].clone())
                .unwrap();
            let expected_received = (step + 1) as u32;
            let expected_progress = expected_received as f32 / 5.0;
            assert!((assembler.progress() - expected_progress).abs() < f32::EPSILON);

            if expected_received == 5 {
                assert_eq!(
                    status,
                    ChunkInsertStatus::Complete {
                        total_bytes: 100,
                        checksum: fnv1a_64(&payload),
                    }
                );
            } else {
                assert_eq!(
                    status,
                    ChunkInsertStatus::Accepted {
                        index: idx as u32,
                        received: expected_received,
                        total: 5,
                    }
                );
            }
        }

        assert!(assembler.is_complete());
        assert!(assembler.missing_indices().is_empty());
        assert_eq!(assembler.received_bytes(), 100);
        assert_eq!(assembler.assemble().unwrap(), payload);
        assert_eq!(assembler.into_bytes().unwrap(), payload);
    }

    #[test]
    fn duplicate_chunk_is_ignored_idempotently() {
        let payload = b"hello world from cairn engine";
        let transfer = split_into_chunks("msg", payload, 10);
        let mut assembler = AssetChunkAssembler::new(transfer.meta.clone());

        assert_eq!(
            assembler.insert_chunk(transfer.chunks[0].clone()).unwrap(),
            ChunkInsertStatus::Accepted {
                index: 0,
                received: 1,
                total: 3,
            }
        );
        assert_eq!(
            assembler.insert_chunk(transfer.chunks[0].clone()).unwrap(),
            ChunkInsertStatus::Duplicate { index: 0 }
        );
        assert_eq!(assembler.received_chunks(), 1);
        assert_eq!(assembler.received_bytes(), 10);
    }

    #[test]
    fn rejects_corrupted_chunk_and_mismatched_metadata() {
        let payload = b"integrity-check-payload";
        let transfer = split_into_chunks("asset-a", payload, 8);
        let mut assembler = transfer.assembler();

        let mut bad_data = transfer.chunks[0].clone();
        bad_data.data[0] ^= 0xFF;
        assert!(matches!(
            assembler.insert_chunk(bad_data),
            Err(AssetTransferError::ChunkChecksumMismatch { index: 0, .. })
        ));

        let mut wrong_id = transfer.chunks[0].clone();
        wrong_id.asset_id = "asset-b".to_string();
        assert!(matches!(
            assembler.insert_chunk(wrong_id),
            Err(AssetTransferError::AssetIdMismatch { .. })
        ));

        let mut wrong_total = transfer.chunks[0].clone();
        wrong_total.total_chunks = 99;
        assert!(matches!(
            assembler.insert_chunk(wrong_total),
            Err(AssetTransferError::InvalidChunkCount {
                expected: 3,
                got: 99
            })
        ));

        let mut oob = transfer.chunks[0].clone();
        oob.index = 3;
        assert!(matches!(
            assembler.insert_chunk(oob),
            Err(AssetTransferError::ChunkIndexOutOfRange {
                index: 3,
                total_chunks: 3
            })
        ));
    }

    #[test]
    fn assemble_fails_when_incomplete_or_final_checksum_mismatches() {
        let payload = b"abcdef";
        let transfer = split_into_chunks("mesh", payload, 3);
        let mut assembler = transfer.assembler();
        assembler.insert_chunk(transfer.chunks[0].clone()).unwrap();

        assert_eq!(
            assembler.assemble(),
            Err(AssetTransferError::Incomplete {
                received: 1,
                total_chunks: 2
            })
        );

        let mut bad_meta = transfer.meta.clone();
        bad_meta.checksum ^= 1;
        let mut bad_assembler = AssetChunkAssembler::new(bad_meta);
        for chunk in transfer.chunks {
            bad_assembler.insert_chunk(chunk).unwrap();
        }
        assert!(matches!(
            bad_assembler.assemble(),
            Err(AssetTransferError::AssetChecksumMismatch { .. })
        ));
    }

    #[test]
    fn empty_asset_and_zero_chunk_size_are_handled() {
        let empty = split_into_chunks("empty", &[], 0);
        assert_eq!(empty.meta.chunk_size, 1);
        assert_eq!(empty.meta.total_bytes, 0);
        assert_eq!(empty.meta.total_chunks, 0);
        assert!(empty.chunks.is_empty());

        let assembler = empty.assembler();
        assert!(assembler.is_complete());
        assert_eq!(assembler.progress(), 1.0);
        assert!(assembler.missing_indices().is_empty());
        assert_eq!(assembler.assemble().unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn json_round_trip_preserves_transfer() {
        let payload = b"round-trip-serialization-test";
        let transfer = AssetTransfer::split("scene/main.json", payload, 8);
        let json = serde_json::to_string(&transfer).unwrap();
        let decoded: AssetTransfer = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, transfer);

        let mut assembler = decoded.assembler();
        for chunk in decoded.chunks.into_iter().rev() {
            assembler.insert_chunk(chunk).unwrap();
        }
        assert_eq!(assembler.into_bytes().unwrap(), payload);
    }
}
