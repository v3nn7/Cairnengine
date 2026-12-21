//! Encrypted asset (`.cepak`) and project (`.carin`) archive formats using
//! **cascaded double-AEAD**:
//! 1. Inner layer: **XChaCha20-Poly1305** (RFC 8439 + HChaCha20 192-bit nonce, 128-bit Poly1305 tag)
//! 2. Outer layer: **Miasma1024 AEAD** (`miasma1024 0.1.1`, 1024-bit block, 1024-bit key, 512-bit tag)
//!
//! Keys are derived via **PBKDF2-HMAC-SHA256** (domain-separated 256-bit + 1024-bit keys)
//! with OS CSPRNG random salt and nonces per container.

use miasma1024::{
    KEY_SIZE as MIASMA_KEY_LEN, Miasma1024Aead, NONCE_SIZE as MIASMA_NONCE_LEN,
    TAG_SIZE as MIASMA_TAG_LEN,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::Path;

/// Magic header for encrypted asset archives (`.cepak`, v3 XChaCha20-Poly1305 + Miasma1024).
pub const CEPAK_MAGIC: [u8; 6] = *b"CEPK\x03\x00";
/// Magic header for encrypted project + scripts archives (`.carin`, v3 XChaCha20-Poly1305 + Miasma1024).
pub const CARIN_MAGIC: [u8; 6] = *b"CRNP\x03\x00";
/// XChaCha20 nonce size in bytes (192-bit extended nonce, safe for random generation).
pub const NONCE_LEN: usize = 24;
/// Salt size in bytes for PBKDF2-HMAC-SHA256 key derivation.
pub const SALT_LEN: usize = 16;
/// Poly1305 authentication tag size in bytes.
pub const TAG_LEN: usize = 16;
/// PBKDF2-HMAC-SHA256 iteration count.
pub const KDF_ITERATIONS: u32 = 4096;

/// Errors returned when packing, unpacking, encrypting, or decrypting archives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CepakError {
    InvalidMagic,
    TruncatedContainer,
    AuthenticationFailed,
    Serialization(String),
    Io(String),
}

impl fmt::Display for CepakError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic => write!(f, "invalid archive magic header"),
            Self::TruncatedContainer => write!(f, "archive data is truncated"),
            Self::AuthenticationFailed => write!(f, "Poly1305 authentication tag mismatch"),
            Self::Serialization(msg) => write!(f, "serialization error: {msg}"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
        }
    }
}

impl std::error::Error for CepakError {}

// ---------------------------------------------------------------------------
// FIPS-197 AES-256 Block Cipher
// ---------------------------------------------------------------------------

const SBOX: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
    0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
    0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
    0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
    0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
    0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
    0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
    0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
    0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
    0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
    0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
    0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
    0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
    0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
    0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

const RCON: [u8; 8] = [0x00, 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40];

/// Expanded AES-256 round keys (15 rounds × 16 bytes = 240 bytes).
#[derive(Clone)]
pub struct Aes256 {
    round_keys: [[u8; 16]; 15],
}

impl Aes256 {
    /// Expands a 32-byte key into 15 AES-256 round keys per FIPS-197.
    pub fn new(key: &[u8; 32]) -> Self {
        let mut w = [[0u8; 4]; 60];
        for i in 0..8 {
            w[i].copy_from_slice(&key[i * 4..i * 4 + 4]);
        }
        for i in 8..60 {
            let mut temp = w[i - 1];
            if i % 8 == 0 {
                temp = [
                    SBOX[temp[1] as usize] ^ RCON[i / 8],
                    SBOX[temp[2] as usize],
                    SBOX[temp[3] as usize],
                    SBOX[temp[0] as usize],
                ];
            } else if i % 8 == 4 {
                temp = [
                    SBOX[temp[0] as usize],
                    SBOX[temp[1] as usize],
                    SBOX[temp[2] as usize],
                    SBOX[temp[3] as usize],
                ];
            }
            for b in 0..4 {
                w[i][b] = w[i - 8][b] ^ temp[b];
            }
        }
        let mut round_keys = [[0u8; 16]; 15];
        for r in 0..15 {
            for c in 0..4 {
                round_keys[r][c * 4..c * 4 + 4].copy_from_slice(&w[r * 4 + c]);
            }
        }
        Self { round_keys }
    }

    /// Encrypts a single 16-byte block in place.
    pub fn encrypt_block(&self, block: &mut [u8; 16]) {
        add_round_key(block, &self.round_keys[0]);
        for rk in &self.round_keys[1..14] {
            sub_bytes(block);
            shift_rows(block);
            mix_columns(block);
            add_round_key(block, rk);
        }
        sub_bytes(block);
        shift_rows(block);
        add_round_key(block, &self.round_keys[14]);
    }
}

#[inline]
fn add_round_key(s: &mut [u8; 16], rk: &[u8; 16]) {
    for i in 0..16 {
        s[i] ^= rk[i];
    }
}

#[inline]
fn sub_bytes(s: &mut [u8; 16]) {
    for b in s.iter_mut() {
        *b = SBOX[*b as usize];
    }
}

#[inline]
fn shift_rows(s: &mut [u8; 16]) {
    // Column-major 4x4 state
    let t = s[1];
    s[1] = s[5];
    s[5] = s[9];
    s[9] = s[13];
    s[13] = t;

    s.swap(2, 10);
    s.swap(6, 14);

    let t = s[15];
    s[15] = s[11];
    s[11] = s[7];
    s[7] = s[3];
    s[3] = t;
}

#[inline]
fn xtime(a: u8) -> u8 {
    (a << 1) ^ (((a >> 7) & 1) * 0x1b)
}

#[inline]
fn mix_columns(s: &mut [u8; 16]) {
    for c in 0..4 {
        let i = c * 4;
        let a0 = s[i];
        let a1 = s[i + 1];
        let a2 = s[i + 2];
        let a3 = s[i + 3];
        let tmp = a0 ^ a1 ^ a2 ^ a3;
        s[i] ^= tmp ^ xtime(a0 ^ a1);
        s[i + 1] ^= tmp ^ xtime(a1 ^ a2);
        s[i + 2] ^= tmp ^ xtime(a2 ^ a3);
        s[i + 3] ^= tmp ^ xtime(a3 ^ a0);
    }
}

/// Applies AES-256-CTR keystream XOR in place (symmetric encrypt/decrypt, 12-byte nonce).
pub fn aes256_ctr_xor(key: &[u8; 32], nonce: &[u8; 12], data: &mut [u8]) {
    let cipher = Aes256::new(key);
    let mut counter: u32 = 1;
    let mut block = [0u8; 16];
    for chunk in data.chunks_mut(16) {
        block[..12].copy_from_slice(nonce);
        block[12..].copy_from_slice(&counter.to_be_bytes());
        cipher.encrypt_block(&mut block);
        for (dst, ks) in chunk.iter_mut().zip(block.iter()) {
            *dst ^= *ks;
        }
        counter = counter.wrapping_add(1);
    }
}

// ---------------------------------------------------------------------------
// RFC-8439 ChaCha20 + HChaCha20 + XChaCha20-Poly1305 AEAD
// ---------------------------------------------------------------------------

const CHACHA_CONST: [u32; 4] = [0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574];

#[inline]
fn quarter_round(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] ^= s[a];
    s[d] = s[d].rotate_left(16);

    s[c] = s[c].wrapping_add(s[d]);
    s[b] ^= s[c];
    s[b] = s[b].rotate_left(12);

    s[a] = s[a].wrapping_add(s[b]);
    s[d] ^= s[a];
    s[d] = s[d].rotate_left(8);

    s[c] = s[c].wrapping_add(s[d]);
    s[b] ^= s[c];
    s[b] = s[b].rotate_left(7);
}

#[inline]
fn chacha_rounds(s: &mut [u32; 16]) {
    for _ in 0..10 {
        // Column rounds
        quarter_round(s, 0, 4, 8, 12);
        quarter_round(s, 1, 5, 9, 13);
        quarter_round(s, 2, 6, 10, 14);
        quarter_round(s, 3, 7, 11, 15);
        // Diagonal rounds
        quarter_round(s, 0, 5, 10, 15);
        quarter_round(s, 1, 6, 11, 12);
        quarter_round(s, 2, 7, 8, 13);
        quarter_round(s, 3, 4, 9, 14);
    }
}

#[inline]
fn load_le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// Computes a single 64-byte ChaCha20 keystream block per RFC 8439 §2.3.
pub fn chacha20_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let init = [
        CHACHA_CONST[0],
        CHACHA_CONST[1],
        CHACHA_CONST[2],
        CHACHA_CONST[3],
        load_le32(&key[0..4]),
        load_le32(&key[4..8]),
        load_le32(&key[8..12]),
        load_le32(&key[12..16]),
        load_le32(&key[16..20]),
        load_le32(&key[20..24]),
        load_le32(&key[24..28]),
        load_le32(&key[28..32]),
        counter,
        load_le32(&nonce[0..4]),
        load_le32(&nonce[4..8]),
        load_le32(&nonce[8..12]),
    ];
    let mut state = init;
    chacha_rounds(&mut state);
    let mut out = [0u8; 64];
    for i in 0..16 {
        let word = state[i].wrapping_add(init[i]);
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// Derives a 32-byte subkey using HChaCha20 (draft-irtf-cfrg-xchacha §2.2).
pub fn hchacha20(key: &[u8; 32], nonce16: &[u8; 16]) -> [u8; 32] {
    let mut state = [
        CHACHA_CONST[0],
        CHACHA_CONST[1],
        CHACHA_CONST[2],
        CHACHA_CONST[3],
        load_le32(&key[0..4]),
        load_le32(&key[4..8]),
        load_le32(&key[8..12]),
        load_le32(&key[12..16]),
        load_le32(&key[16..20]),
        load_le32(&key[20..24]),
        load_le32(&key[24..28]),
        load_le32(&key[28..32]),
        load_le32(&nonce16[0..4]),
        load_le32(&nonce16[4..8]),
        load_le32(&nonce16[8..12]),
        load_le32(&nonce16[12..16]),
    ];
    chacha_rounds(&mut state);
    let mut out = [0u8; 32];
    let words = [
        state[0], state[1], state[2], state[3], state[12], state[13], state[14], state[15],
    ];
    for (i, w) in words.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}

/// Applies ChaCha20 XOR stream cipher in place starting at `initial_counter`.
pub fn chacha20_xor(key: &[u8; 32], initial_counter: u32, nonce: &[u8; 12], data: &mut [u8]) {
    let mut counter = initial_counter;
    for chunk in data.chunks_mut(64) {
        let ks = chacha20_block(key, counter, nonce);
        for (dst, k) in chunk.iter_mut().zip(ks.iter()) {
            *dst ^= *k;
        }
        counter = counter.wrapping_add(1);
    }
}

fn poly1305_aead_tag(otk: &[u8; 32], aad: &[u8], ciphertext: &[u8]) -> [u8; TAG_LEN] {
    let pad_aad = (16 - (aad.len() % 16)) % 16;
    let pad_ct = (16 - (ciphertext.len() % 16)) % 16;
    let mut mac_data = Vec::with_capacity(aad.len() + pad_aad + ciphertext.len() + pad_ct + 16);
    mac_data.extend_from_slice(aad);
    mac_data.resize(mac_data.len() + pad_aad, 0);
    mac_data.extend_from_slice(ciphertext);
    mac_data.resize(mac_data.len() + pad_ct, 0);
    mac_data.extend_from_slice(&(aad.len() as u64).to_le_bytes());
    mac_data.extend_from_slice(&(ciphertext.len() as u64).to_le_bytes());
    poly1305_tag(otk, &mac_data)
}

/// Encrypts and authenticates `plaintext` with RFC-8439 ChaCha20-Poly1305 (12-byte nonce).
pub fn chacha20_poly1305_seal(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> (Vec<u8>, [u8; TAG_LEN]) {
    let block0 = chacha20_block(key, 0, nonce);
    let mut otk = [0u8; 32];
    otk.copy_from_slice(&block0[..32]);
    let mut ciphertext = plaintext.to_vec();
    chacha20_xor(key, 1, nonce, &mut ciphertext);
    let tag = poly1305_aead_tag(&otk, aad, &ciphertext);
    (ciphertext, tag)
}

/// Verifies (Poly1305) and decrypts `ciphertext` with RFC-8439 ChaCha20-Poly1305.
pub fn chacha20_poly1305_open(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    ciphertext: &[u8],
    tag: &[u8; TAG_LEN],
) -> Result<Vec<u8>, CepakError> {
    let block0 = chacha20_block(key, 0, nonce);
    let mut otk = [0u8; 32];
    otk.copy_from_slice(&block0[..32]);
    let expected = poly1305_aead_tag(&otk, aad, ciphertext);
    if !ct_eq_16(&expected, tag) {
        return Err(CepakError::AuthenticationFailed);
    }
    let mut plaintext = ciphertext.to_vec();
    chacha20_xor(key, 1, nonce, &mut plaintext);
    Ok(plaintext)
}

/// Derives subkey + 12-byte subnonce for XChaCha20-Poly1305.
#[inline]
fn xchacha_params(key: &[u8; 32], nonce24: &[u8; NONCE_LEN]) -> ([u8; 32], [u8; 12]) {
    let mut n16 = [0u8; 16];
    n16.copy_from_slice(&nonce24[..16]);
    let subkey = hchacha20(key, &n16);
    let mut subnonce = [0u8; 12];
    subnonce[4..12].copy_from_slice(&nonce24[16..24]);
    (subkey, subnonce)
}

/// Encrypts and authenticates `plaintext` with **XChaCha20-Poly1305** (24-byte nonce).
pub fn xchacha20_poly1305_seal(
    key: &[u8; 32],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    plaintext: &[u8],
) -> (Vec<u8>, [u8; TAG_LEN]) {
    let (subkey, subnonce) = xchacha_params(key, nonce);
    chacha20_poly1305_seal(&subkey, &subnonce, aad, plaintext)
}

/// Verifies (Poly1305) and decrypts `ciphertext` with **XChaCha20-Poly1305** (24-byte nonce).
pub fn xchacha20_poly1305_open(
    key: &[u8; 32],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    ciphertext: &[u8],
    tag: &[u8; TAG_LEN],
) -> Result<Vec<u8>, CepakError> {
    let (subkey, subnonce) = xchacha_params(key, nonce);
    chacha20_poly1305_open(&subkey, &subnonce, aad, ciphertext, tag)
}

// ---------------------------------------------------------------------------
// RFC-8439 Poly1305 One-Time Authenticator
// ---------------------------------------------------------------------------

/// Computes a 16-byte Poly1305 tag over `msg` using a 32-byte one-time key.
pub fn poly1305_tag(key: &[u8; 32], msg: &[u8]) -> [u8; TAG_LEN] {
    let mut r_bytes = [0u8; 16];
    r_bytes.copy_from_slice(&key[..16]);
    // Clamp r per RFC 8439 §2.5
    r_bytes[3] &= 15;
    r_bytes[7] &= 15;
    r_bytes[11] &= 15;
    r_bytes[15] &= 15;
    r_bytes[4] &= 252;
    r_bytes[8] &= 252;
    r_bytes[12] &= 252;

    let r0 = u32::from_le_bytes([r_bytes[0], r_bytes[1], r_bytes[2], r_bytes[3]]) as u64;
    let r1 = u32::from_le_bytes([r_bytes[4], r_bytes[5], r_bytes[6], r_bytes[7]]) as u64;
    let r2 = u32::from_le_bytes([r_bytes[8], r_bytes[9], r_bytes[10], r_bytes[11]]) as u64;
    let r3 = u32::from_le_bytes([r_bytes[12], r_bytes[13], r_bytes[14], r_bytes[15]]) as u64;

    // Represent 130-bit integer in radix 2^26 (5 limbs)
    let rr0 = r0 & 0x03ff_ffff;
    let rr1 = ((r0 >> 26) | (r1 << 6)) & 0x03ff_ffff;
    let rr2 = ((r1 >> 20) | (r2 << 12)) & 0x03ff_ffff;
    let rr3 = ((r2 >> 14) | (r3 << 18)) & 0x03ff_ffff;
    let rr4 = (r3 >> 8) & 0x03ff_ffff;

    let s1 = rr1 * 5;
    let s2 = rr2 * 5;
    let s3 = rr3 * 5;
    let s4 = rr4 * 5;

    let (mut h0, mut h1, mut h2, mut h3, mut h4) = (0u64, 0u64, 0u64, 0u64, 0u64);

    for chunk in msg.chunks(16) {
        let mut buf = [0u8; 17];
        buf[..chunk.len()].copy_from_slice(chunk);
        buf[chunk.len()] = 1;

        let t0 = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as u64;
        let t1 = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]) as u64;
        let t2 = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]) as u64;
        let t3 = u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]) as u64;
        let hi = buf[16] as u64;

        h0 += t0 & 0x03ff_ffff;
        h1 += ((t0 >> 26) | (t1 << 6)) & 0x03ff_ffff;
        h2 += ((t1 >> 20) | (t2 << 12)) & 0x03ff_ffff;
        h3 += ((t2 >> 14) | (t3 << 18)) & 0x03ff_ffff;
        h4 += (t3 >> 8) | (hi << 24);

        let d0 = h0 * rr0 + h1 * s4 + h2 * s3 + h3 * s2 + h4 * s1;
        let mut d1 = h0 * rr1 + h1 * rr0 + h2 * s4 + h3 * s3 + h4 * s2;
        let mut d2 = h0 * rr2 + h1 * rr1 + h2 * rr0 + h3 * s4 + h4 * s3;
        let mut d3 = h0 * rr3 + h1 * rr2 + h2 * rr1 + h3 * rr0 + h4 * s4;
        let mut d4 = h0 * rr4 + h1 * rr3 + h2 * rr2 + h3 * rr1 + h4 * rr0;

        let mut c = d0 >> 26;
        h0 = d0 & 0x03ff_ffff;
        d1 += c;
        c = d1 >> 26;
        h1 = d1 & 0x03ff_ffff;
        d2 += c;
        c = d2 >> 26;
        h2 = d2 & 0x03ff_ffff;
        d3 += c;
        c = d3 >> 26;
        h3 = d3 & 0x03ff_ffff;
        d4 += c;
        c = d4 >> 26;
        h4 = d4 & 0x03ff_ffff;
        h0 += c * 5;
        c = h0 >> 26;
        h0 &= 0x03ff_ffff;
        h1 += c;
    }

    // Final reduction mod 2^130 - 5
    let mut c = h1 >> 26;
    h1 &= 0x03ff_ffff;
    h2 += c;
    c = h2 >> 26;
    h2 &= 0x03ff_ffff;
    h3 += c;
    c = h3 >> 26;
    h3 &= 0x03ff_ffff;
    h4 += c;
    c = h4 >> 26;
    h4 &= 0x03ff_ffff;
    h0 += c * 5;
    c = h0 >> 26;
    h0 &= 0x03ff_ffff;
    h1 += c;

    let mut g0 = h0.wrapping_add(5);
    c = g0 >> 26;
    g0 &= 0x03ff_ffff;
    let mut g1 = h1.wrapping_add(c);
    c = g1 >> 26;
    g1 &= 0x03ff_ffff;
    let mut g2 = h2.wrapping_add(c);
    c = g2 >> 26;
    g2 &= 0x03ff_ffff;
    let mut g3 = h3.wrapping_add(c);
    c = g3 >> 26;
    g3 &= 0x03ff_ffff;
    let g4 = h4.wrapping_add(c).wrapping_sub(1 << 26);

    let mask = (g4 >> 63).wrapping_sub(1);
    g0 &= mask;
    g1 &= mask;
    g2 &= mask;
    g3 &= mask;
    let inv = !mask;
    h0 = (h0 & inv) | g0;
    h1 = (h1 & inv) | g1;
    h2 = (h2 & inv) | g2;
    h3 = (h3 & inv) | g3;

    // Pack limbs into 128-bit little-endian integer
    let mut f0 = ((h0) | (h1 << 26)) as u32 as u64;
    let mut f1 = ((h1 >> 6) | (h2 << 20)) as u32 as u64;
    let mut f2 = ((h2 >> 12) | (h3 << 14)) as u32 as u64;
    let mut f3 = ((h3 >> 18) | (h4 << 8)) as u32 as u64;

    let p0 = u32::from_le_bytes([key[16], key[17], key[18], key[19]]) as u64;
    let p1 = u32::from_le_bytes([key[20], key[21], key[22], key[23]]) as u64;
    let p2 = u32::from_le_bytes([key[24], key[25], key[26], key[27]]) as u64;
    let p3 = u32::from_le_bytes([key[28], key[29], key[30], key[31]]) as u64;

    f0 += p0;
    f1 += p1 + (f0 >> 32);
    f2 += p2 + (f1 >> 32);
    f3 += p3 + (f2 >> 32);

    let mut tag = [0u8; 16];
    tag[0..4].copy_from_slice(&(f0 as u32).to_le_bytes());
    tag[4..8].copy_from_slice(&(f1 as u32).to_le_bytes());
    tag[8..12].copy_from_slice(&(f2 as u32).to_le_bytes());
    tag[12..16].copy_from_slice(&(f3 as u32).to_le_bytes());
    tag
}

// ---------------------------------------------------------------------------
// SHA-256, HMAC-SHA256, PBKDF2-HMAC-SHA256, and OS CSPRNG
// ---------------------------------------------------------------------------

const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// Computes the FIPS 180-4 SHA-256 digest of `data`.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Computes RFC 2104 HMAC-SHA256.
pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k_block = [0u8; 64];
    if key.len() > 64 {
        let hashed = sha256(key);
        k_block[..32].copy_from_slice(&hashed);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = Vec::with_capacity(64 + msg.len());
    let mut opad = Vec::with_capacity(64 + 32);
    for b in &k_block {
        ipad.push(*b ^ 0x36);
        opad.push(*b ^ 0x5c);
    }
    ipad.extend_from_slice(msg);
    let inner = sha256(&ipad);
    opad.extend_from_slice(&inner);
    sha256(&opad)
}

/// Constant-time 16-byte tag equality check.
#[inline]
fn ct_eq_16(a: &[u8; 16], b: &[u8; 16]) -> bool {
    let mut diff = 0u8;
    for i in 0..16 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// Derives a 32-byte key from a passphrase and 16-byte salt using PBKDF2-HMAC-SHA256.
pub fn derive_key_from_passphrase(passphrase: &str, salt: &[u8; SALT_LEN]) -> [u8; 32] {
    let mut salt_block = [0u8; SALT_LEN + 4];
    salt_block[..SALT_LEN].copy_from_slice(salt);
    salt_block[SALT_LEN..].copy_from_slice(&1u32.to_be_bytes());

    let mut u = hmac_sha256(passphrase.as_bytes(), &salt_block);
    let mut dk = u;
    for _ in 1..KDF_ITERATIONS {
        u = hmac_sha256(passphrase.as_bytes(), &u);
        for i in 0..32 {
            dk[i] ^= u[i];
        }
    }
    dk
}

/// Fills `out` with cryptographically strong random bytes from the OS CSPRNG.
pub fn os_random_bytes(out: &mut [u8]) {
    #[cfg(windows)]
    {
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn SystemFunction036(random_buffer: *mut u8, random_buffer_length: u32) -> u8;
        }
        let ok = unsafe { SystemFunction036(out.as_mut_ptr(), out.len() as u32) };
        if ok != 0 {
            return;
        }
    }
    #[cfg(unix)]
    {
        use std::io::Read;
        if let Ok(mut f) = fs::File::open("/dev/urandom")
            && f.read_exact(out).is_ok()
        {
            return;
        }
    }
    // Fallback entropy mixer if OS RNG is unavailable
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut seed = Vec::with_capacity(32);
    seed.extend_from_slice(&now.to_le_bytes());
    seed.extend_from_slice(&(out.as_ptr() as usize).to_le_bytes());
    seed.extend_from_slice(&std::process::id().to_le_bytes());
    let mut digest = sha256(&seed);
    for (i, b) in out.iter_mut().enumerate() {
        if i > 0 && i % 32 == 0 {
            digest = sha256(&digest);
        }
        *b = digest[i % 32];
    }
}

/// Derives a 1024-bit (128-byte) domain-separated key for Miasma1024 AEAD from the master key.
pub fn derive_miasma_key(master_key: &[u8; 32], salt: &[u8; SALT_LEN]) -> [u8; MIASMA_KEY_LEN] {
    let mut out = [0u8; MIASMA_KEY_LEN];
    for block in 0u8..4 {
        let mut msg = [0u8; 1 + SALT_LEN + 20];
        msg[0] = block;
        msg[1..1 + SALT_LEN].copy_from_slice(salt);
        msg[1 + SALT_LEN..].copy_from_slice(b"CAIRN-MIASMA1024-V03");
        let chunk = hmac_sha256(master_key, &msg);
        out[block as usize * 32..(block as usize + 1) * 32].copy_from_slice(&chunk);
    }
    out
}

/// Encrypts and authenticates `plaintext` into:
/// `[magic(6) | salt(16) | xchacha_nonce(24) | miasma_nonce(16) | miasma_seal(xchacha_ct || poly_tag(16)) + miasma_tag(64)]`
/// using cascaded **XChaCha20-Poly1305** (inner) + **Miasma1024 AEAD** (outer).
pub fn seal_container(
    magic: [u8; 6],
    passphrase: &str,
    salt: [u8; SALT_LEN],
    plaintext: &[u8],
) -> Vec<u8> {
    let mut xnonce = [0u8; NONCE_LEN];
    let mut mnonce = [0u8; MIASMA_NONCE_LEN];
    os_random_bytes(&mut xnonce);
    os_random_bytes(&mut mnonce);
    seal_container_with_nonces(magic, passphrase, salt, xnonce, mnonce, plaintext)
}

/// Encrypts and authenticates `plaintext` with explicit nonces (for deterministic tests).
pub fn seal_container_with_nonces(
    magic: [u8; 6],
    passphrase: &str,
    salt: [u8; SALT_LEN],
    xnonce: [u8; NONCE_LEN],
    mnonce: [u8; MIASMA_NONCE_LEN],
    plaintext: &[u8],
) -> Vec<u8> {
    let master_key = derive_key_from_passphrase(passphrase, &salt);
    let miasma_key = derive_miasma_key(&master_key, &salt);

    let mut aad = [0u8; 6 + SALT_LEN + NONCE_LEN + MIASMA_NONCE_LEN];
    aad[..6].copy_from_slice(&magic);
    aad[6..6 + SALT_LEN].copy_from_slice(&salt);
    aad[6 + SALT_LEN..6 + SALT_LEN + NONCE_LEN].copy_from_slice(&xnonce);
    aad[6 + SALT_LEN + NONCE_LEN..].copy_from_slice(&mnonce);

    // Layer 1 (inner): XChaCha20-Poly1305
    let (inner_ct, poly_tag) = xchacha20_poly1305_seal(&master_key, &xnonce, &aad, plaintext);
    let mut inner_blob = Vec::with_capacity(inner_ct.len() + TAG_LEN);
    inner_blob.extend_from_slice(&inner_ct);
    inner_blob.extend_from_slice(&poly_tag);

    // Layer 2 (outer): Miasma1024 AEAD (1024-bit block/key, 512-bit tag)
    let outer_blob = Miasma1024Aead::new(&miasma_key).seal(&mnonce, &aad, &inner_blob);

    let mut out = Vec::with_capacity(aad.len() + outer_blob.len());
    out.extend_from_slice(&aad);
    out.extend_from_slice(&outer_blob);
    out
}

/// Authenticates and decrypts a cascaded **Miasma1024 + XChaCha20-Poly1305** container.
pub fn open_container(
    expected_magic: [u8; 6],
    passphrase: &str,
    container: &[u8],
) -> Result<Vec<u8>, CepakError> {
    let header_len = 6 + SALT_LEN + NONCE_LEN + MIASMA_NONCE_LEN;
    if container.len() < header_len + TAG_LEN + MIASMA_TAG_LEN {
        return Err(CepakError::TruncatedContainer);
    }
    if container[..6] != expected_magic {
        return Err(CepakError::InvalidMagic);
    }
    let aad = &container[..header_len];
    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&container[6..6 + SALT_LEN]);
    let mut xnonce = [0u8; NONCE_LEN];
    xnonce.copy_from_slice(&container[6 + SALT_LEN..6 + SALT_LEN + NONCE_LEN]);
    let mut mnonce = [0u8; MIASMA_NONCE_LEN];
    mnonce.copy_from_slice(&container[6 + SALT_LEN + NONCE_LEN..header_len]);

    let master_key = derive_key_from_passphrase(passphrase, &salt);
    let miasma_key = derive_miasma_key(&master_key, &salt);

    // Verify & unwrap outer Miasma1024 AEAD layer
    let inner_blob = Miasma1024Aead::new(&miasma_key)
        .open(&mnonce, aad, &container[header_len..])
        .map_err(|_| CepakError::AuthenticationFailed)?;
    if inner_blob.len() < TAG_LEN {
        return Err(CepakError::TruncatedContainer);
    }
    let poly_start = inner_blob.len() - TAG_LEN;
    let mut poly_tag = [0u8; TAG_LEN];
    poly_tag.copy_from_slice(&inner_blob[poly_start..]);

    // Verify & unwrap inner XChaCha20-Poly1305 layer
    xchacha20_poly1305_open(
        &master_key,
        &xnonce,
        aad,
        &inner_blob[..poly_start],
        &poly_tag,
    )
}

/// Returns the default worker thread count for parallel archive sealing and opening.
pub fn default_thread_count() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}

/// Encrypts each `(path, bytes)` entry concurrently across `threads` worker chunks using
/// `std::thread::scope` and `seal_container(CEPAK_MAGIC, ...)`.
///
/// Each entry receives its own fresh random salt and nonces from the OS CSPRNG.
/// The returned `Vec` preserves the exact input order.
pub fn seal_entries_parallel(
    entries: &[(String, Vec<u8>)],
    passphrase: &str,
    threads: usize,
) -> Vec<(String, Vec<u8>)> {
    if entries.is_empty() {
        return Vec::new();
    }

    let worker_count = threads.max(1).min(entries.len());
    if worker_count == 1 {
        return entries
            .iter()
            .map(|(path, bytes)| {
                let mut salt = [0u8; SALT_LEN];
                os_random_bytes(&mut salt);
                (
                    path.clone(),
                    seal_container(CEPAK_MAGIC, passphrase, salt, bytes),
                )
            })
            .collect();
    }

    let chunk_size = entries.len().div_ceil(worker_count);
    std::thread::scope(|scope| {
        let handles: Vec<_> = entries
            .chunks(chunk_size)
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|(path, bytes)| {
                            let mut salt = [0u8; SALT_LEN];
                            os_random_bytes(&mut salt);
                            (
                                path.clone(),
                                seal_container(CEPAK_MAGIC, passphrase, salt, bytes),
                            )
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();

        let mut out = Vec::with_capacity(entries.len());
        for handle in handles {
            out.extend(handle.join().expect("seal worker thread panicked"));
        }
        out
    })
}

/// Verifies and decrypts each `(path, container)` entry concurrently across `threads`
/// worker chunks using `std::thread::scope` and `open_container(CEPAK_MAGIC, ...)`.
///
/// Preserves the exact input order on success and returns the first error encountered
/// (in input order) if any entry fails verification or decryption.
pub fn open_entries_parallel(
    entries: &[(String, Vec<u8>)],
    passphrase: &str,
    threads: usize,
) -> Result<Vec<(String, Vec<u8>)>, CepakError> {
    if entries.is_empty() {
        return Ok(Vec::new());
    }

    let worker_count = threads.max(1).min(entries.len());
    if worker_count == 1 {
        return entries
            .iter()
            .map(|(path, container)| {
                let plaintext = open_container(CEPAK_MAGIC, passphrase, container)?;
                Ok((path.clone(), plaintext))
            })
            .collect();
    }

    let chunk_size = entries.len().div_ceil(worker_count);
    std::thread::scope(|scope| {
        let handles: Vec<_> = entries
            .chunks(chunk_size)
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|(path, container)| {
                            let plaintext = open_container(CEPAK_MAGIC, passphrase, container)?;
                            Ok((path.clone(), plaintext))
                        })
                        .collect::<Result<Vec<_>, CepakError>>()
                })
            })
            .collect();

        let mut out = Vec::with_capacity(entries.len());
        let mut first_err: Option<CepakError> = None;
        for handle in handles {
            match handle.join().expect("open worker thread panicked") {
                Ok(chunk_out) => {
                    if first_err.is_none() {
                        out.extend(chunk_out);
                    }
                }
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }
        match first_err {
            Some(err) => Err(err),
            None => Ok(out),
        }
    })
}

// ---------------------------------------------------------------------------
// High-Level Encrypted Archives: `.cepak` (Assets) & `.carin` (Project+Scripts)
// ---------------------------------------------------------------------------

/// Encrypted asset archive stored on disk as `.cepak`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CepakArchive {
    /// Virtual relative asset paths mapped to raw asset bytes.
    pub assets: BTreeMap<String, Vec<u8>>,
}

impl CepakArchive {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, path: impl Into<String>, bytes: Vec<u8>) {
        self.assets.insert(path.into().replace('\\', "/"), bytes);
    }

    pub fn pack_encrypted(&self, passphrase: &str) -> Result<Vec<u8>, CepakError> {
        let json =
            serde_json::to_vec(self).map_err(|e| CepakError::Serialization(e.to_string()))?;
        let mut salt = [0u8; SALT_LEN];
        os_random_bytes(&mut salt);
        Ok(seal_container(CEPAK_MAGIC, passphrase, salt, &json))
    }

    pub fn unpack_encrypted(bytes: &[u8], passphrase: &str) -> Result<Self, CepakError> {
        let json = open_container(CEPAK_MAGIC, passphrase, bytes)?;
        serde_json::from_slice(&json).map_err(|e| CepakError::Serialization(e.to_string()))
    }

    pub fn save_encrypted(&self, path: &Path, passphrase: &str) -> Result<usize, CepakError> {
        let data = self.pack_encrypted(passphrase)?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| CepakError::Io(e.to_string()))?;
        }
        fs::write(path, &data).map_err(|e| CepakError::Io(e.to_string()))?;
        Ok(data.len())
    }

    pub fn load_encrypted(path: &Path, passphrase: &str) -> Result<Self, CepakError> {
        let data = fs::read(path).map_err(|e| CepakError::Io(e.to_string()))?;
        Self::unpack_encrypted(&data, passphrase)
    }
}

/// Encrypted standalone project + scenes + Rust scripts bundle stored as `.carin`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CarinProjectBundle {
    pub project_name: String,
    pub engine_version: String,
    /// Serialized scene JSON payloads keyed by scene name.
    pub scenes: BTreeMap<String, String>,
    /// Rust script source files (`.rs`) keyed by relative path.
    pub scripts: BTreeMap<String, String>,
    /// Path to companion encrypted asset archive (e.g. `game_assets.cepak`).
    pub asset_pak: String,
}

impl CarinProjectBundle {
    pub fn pack_encrypted(&self, passphrase: &str) -> Result<Vec<u8>, CepakError> {
        let json =
            serde_json::to_vec(self).map_err(|e| CepakError::Serialization(e.to_string()))?;
        let mut salt = [0u8; SALT_LEN];
        os_random_bytes(&mut salt);
        Ok(seal_container(CARIN_MAGIC, passphrase, salt, &json))
    }

    pub fn unpack_encrypted(bytes: &[u8], passphrase: &str) -> Result<Self, CepakError> {
        let json = open_container(CARIN_MAGIC, passphrase, bytes)?;
        serde_json::from_slice(&json).map_err(|e| CepakError::Serialization(e.to_string()))
    }

    pub fn save_encrypted(&self, path: &Path, passphrase: &str) -> Result<usize, CepakError> {
        let data = self.pack_encrypted(passphrase)?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| CepakError::Io(e.to_string()))?;
        }
        fs::write(path, &data).map_err(|e| CepakError::Io(e.to_string()))?;
        Ok(data.len())
    }

    pub fn load_encrypted(path: &Path, passphrase: &str) -> Result<Self, CepakError> {
        let data = fs::read(path).map_err(|e| CepakError::Io(e.to_string()))?;
        Self::unpack_encrypted(&data, passphrase)
    }
}

/// Returns the version string of the `cairn_crypto` DLL crate.
pub fn crypto_dll_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// C-ABI probe entry point returning the container format / ABI version (`3`).
#[unsafe(no_mangle)]
pub extern "C" fn cairn_crypto_abi_version() -> u32 {
    3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes256_matches_fips197_test_vector() {
        let key: [u8; 32] = [
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
            0x0e, 0x0f, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b,
            0x1c, 0x1d, 0x1e, 0x1f,
        ];
        let mut block: [u8; 16] = [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ];
        let expected: [u8; 16] = [
            0x8e, 0xa2, 0xb7, 0xca, 0x51, 0x67, 0x45, 0xbf, 0xea, 0xfc, 0x49, 0x90, 0x4b, 0x49,
            0x60, 0x89,
        ];
        Aes256::new(&key).encrypt_block(&mut block);
        assert_eq!(block, expected);
    }

    #[test]
    fn cepak_and_carin_roundtrip_and_tamper_detection() {
        let mut pak = CepakArchive::new();
        pak.insert("textures\\hero.png", vec![137, 80, 78, 71, 13, 10, 26, 10]);
        pak.insert("shaders/sky.wgsl", b"@fragment fn main() {}".to_vec());
        let sealed = pak.pack_encrypted("super-secret-pass").unwrap();
        assert_eq!(&sealed[..6], &CEPAK_MAGIC);
        let opened = CepakArchive::unpack_encrypted(&sealed, "super-secret-pass").unwrap();
        assert_eq!(opened, pak);
        assert_eq!(
            CepakArchive::unpack_encrypted(&sealed, "wrong-pass"),
            Err(CepakError::AuthenticationFailed)
        );

        let mut tampered = sealed.clone();
        let mid = sealed.len() / 2;
        tampered[mid] ^= 0x01;
        assert_eq!(
            CepakArchive::unpack_encrypted(&tampered, "super-secret-pass"),
            Err(CepakError::AuthenticationFailed)
        );

        let mut bundle = CarinProjectBundle {
            project_name: "WhisperingCrags".to_string(),
            engine_version: "0.1.0".to_string(),
            asset_pak: "game_assets.cepak".to_string(),
            ..Default::default()
        };
        bundle
            .scenes
            .insert("MainScene".to_string(), r#"{"entities":[]}"#.to_string());
        bundle.scripts.insert(
            "scripts/PlayerController.rs".to_string(),
            "pub extern \"C\" fn cairn_on_update(dt: f32) {}".to_string(),
        );
        let sealed_proj = bundle.pack_encrypted("cairn-key-2026").unwrap();
        assert_eq!(&sealed_proj[..6], &CARIN_MAGIC);
        let opened_proj =
            CarinProjectBundle::unpack_encrypted(&sealed_proj, "cairn-key-2026").unwrap();
        assert_eq!(opened_proj, bundle);
    }

    #[test]
    fn chacha20_poly1305_matches_rfc8439_vector() {
        let key: [u8; 32] = [
            0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x8b, 0x8c, 0x8d,
            0x8e, 0x8f, 0x90, 0x91, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0x9b,
            0x9c, 0x9d, 0x9e, 0x9f,
        ];
        let nonce: [u8; 12] = [
            0x07, 0x00, 0x00, 0x00, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47,
        ];
        let aad: [u8; 12] = [
            0x50, 0x51, 0x52, 0x53, 0xc0, 0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7,
        ];
        let plaintext = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let expected_tag: [u8; 16] = [
            0x1a, 0xe1, 0x0b, 0x59, 0x4f, 0x09, 0xe2, 0x6a, 0x7e, 0x90, 0x2e, 0xcb, 0xd0, 0x60,
            0x06, 0x91,
        ];
        let (ct, tag) = chacha20_poly1305_seal(&key, &nonce, &aad, plaintext);
        assert_eq!(tag, expected_tag);
        let opened = chacha20_poly1305_open(&key, &nonce, &aad, &ct, &tag).unwrap();
        assert_eq!(opened.as_slice(), plaintext);
    }

    #[test]
    fn xchacha20_poly1305_uses_unique_random_salt_and_nonce() {
        let mut pak = CepakArchive::new();
        pak.insert("scripts/player.rs", b"fn main() {}".to_vec());
        let s1 = pak.pack_encrypted("pass-123").unwrap();
        let s2 = pak.pack_encrypted("pass-123").unwrap();
        assert_ne!(
            s1, s2,
            "random salt+nonce must produce distinct ciphertexts"
        );
        assert_eq!(
            CepakArchive::unpack_encrypted(&s1, "pass-123").unwrap(),
            pak
        );
        assert_eq!(
            CepakArchive::unpack_encrypted(&s2, "pass-123").unwrap(),
            pak
        );
    }

    #[test]
    fn parallel_entries_roundtrip_order_and_tamper_rejection() {
        assert!(default_thread_count() >= 1);

        let entries: Vec<(String, Vec<u8>)> = (0..8)
            .map(|i| {
                (
                    format!("assets/item_{i:02}.bin"),
                    format!("payload-{i}-data").into_bytes(),
                )
            })
            .collect();

        let sealed = seal_entries_parallel(&entries, "parallel-pass", 4);
        assert_eq!(sealed.len(), entries.len());

        // Verify deterministic input order and unique container headers/ciphertexts
        for (i, ((orig_path, _), (sealed_path, sealed_bytes))) in
            entries.iter().zip(sealed.iter()).enumerate()
        {
            assert_eq!(sealed_path, orig_path);
            assert_eq!(&sealed_bytes[..6], &CEPAK_MAGIC);
            if i > 0 {
                assert_ne!(sealed_bytes, &sealed[i - 1].1);
            }
        }

        // Round-trip preserves exact order and bytes
        let opened = open_entries_parallel(&sealed, "parallel-pass", 4).unwrap();
        assert_eq!(opened, entries);

        // Wrong passphrase fails
        assert_eq!(
            open_entries_parallel(&sealed, "wrong-pass", 4),
            Err(CepakError::AuthenticationFailed)
        );

        // Tampering with a single entry causes rejection
        let mut tampered = sealed.clone();
        let mid = tampered[5].1.len() / 2;
        tampered[5].1[mid] ^= 0x01;
        assert_eq!(
            open_entries_parallel(&tampered, "parallel-pass", 4),
            Err(CepakError::AuthenticationFailed)
        );
    }
}
