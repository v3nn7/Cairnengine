//! Encrypted asset (`.cepak`) and project (`.carin`) archive formats using
//! **AES-256-CTR** encryption with **Poly1305** Encrypt-then-MAC authentication.
//!
//! Pure Rust (zero external crypto dependencies) so it builds cleanly offline
//! on Windows, Linux, macOS, and WASM targets.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::Path;

/// Magic header for encrypted asset archives (`.cepak`).
pub const CEPAK_MAGIC: [u8; 6] = *b"CEPK\x01\x00";
/// Magic header for encrypted project + scripts archives (`.carin`).
pub const CARIN_MAGIC: [u8; 6] = *b"CRNP\x01\x00";
/// Nonce size in bytes (`96-bit` nonce + `32-bit` big-endian block counter).
pub const NONCE_LEN: usize = 12;
/// Salt size in bytes for passphrase key derivation.
pub const SALT_LEN: usize = 16;
/// Poly1305 authentication tag size in bytes.
pub const TAG_LEN: usize = 16;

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
        for r in 1..14 {
            sub_bytes(block);
            shift_rows(block);
            mix_columns(block);
            add_round_key(block, &self.round_keys[r]);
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

/// Applies AES-256-CTR keystream XOR in place (symmetric encrypt/decrypt).
pub fn aes256_ctr_xor(key: &[u8; 32], nonce: &[u8; NONCE_LEN], data: &mut [u8]) {
    let cipher = Aes256::new(key);
    let mut counter: u32 = 1;
    let mut block = [0u8; 16];
    for chunk in data.chunks_mut(16) {
        block[..NONCE_LEN].copy_from_slice(nonce);
        block[NONCE_LEN..].copy_from_slice(&counter.to_be_bytes());
        cipher.encrypt_block(&mut block);
        for (dst, ks) in chunk.iter_mut().zip(block.iter()) {
            *dst ^= *ks;
        }
        counter = counter.wrapping_add(1);
    }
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

/// Derives a one-time 32-byte Poly1305 key using AES-256 over counter block 0 and 1.
fn derive_poly_key(key: &[u8; 32], nonce: &[u8; NONCE_LEN]) -> [u8; 32] {
    let cipher = Aes256::new(key);
    let mut b0 = [0u8; 16];
    b0[..NONCE_LEN].copy_from_slice(nonce);
    cipher.encrypt_block(&mut b0);
    let mut b1 = [0u8; 16];
    b1[..NONCE_LEN].copy_from_slice(nonce);
    b1[15] = 0x80;
    cipher.encrypt_block(&mut b1);
    let mut out = [0u8; 32];
    out[..16].copy_from_slice(&b0);
    out[16..].copy_from_slice(&b1);
    out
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

/// Derives a 32-byte AES-256 key from a passphrase and 16-byte salt using iterated AES-256 mixing.
pub fn derive_key_from_passphrase(passphrase: &str, salt: &[u8; SALT_LEN]) -> [u8; 32] {
    let mut state = [0u8; 32];
    for (i, b) in passphrase.bytes().enumerate() {
        state[i % 32] ^= b.rotate_left((i % 7) as u32);
    }
    for (i, s) in salt.iter().enumerate() {
        state[i] ^= *s;
        state[i + 16] = state[i + 16].wrapping_add(*s);
    }
    for round in 0u32..512 {
        let cipher = Aes256::new(&state);
        let mut blk = *salt;
        let rb = round.to_le_bytes();
        for i in 0..4 {
            blk[i] ^= rb[i];
            blk[i + 8] ^= rb[i].wrapping_mul(37);
        }
        cipher.encrypt_block(&mut blk);
        for i in 0..16 {
            state[i] ^= blk[i];
            state[i + 16] = state[i + 16].wrapping_add(blk[15 - i]);
        }
    }
    state
}

/// Deterministic nonce generator seeded by data + key (avoiding static all-zero nonces).
pub fn compute_nonce(key: &[u8; 32], plaintext: &[u8], magic: &[u8; 6]) -> [u8; NONCE_LEN] {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x9e37_79b9_7f4a_7c15;
    for b in magic.iter().chain(key.iter()).chain(plaintext.iter()) {
        h1 ^= *b as u64;
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 = h2.wrapping_add(*b as u64).rotate_left(13);
        h2 = h2.wrapping_mul(0xff51_afd7_ed55_8ccd);
    }
    let mut nonce = [0u8; NONCE_LEN];
    nonce[..8].copy_from_slice(&h1.to_le_bytes());
    nonce[8..].copy_from_slice(&(h2 as u32).to_le_bytes());
    nonce
}

/// Encrypts and authenticates `plaintext` into `[magic(6) | salt(16) | nonce(12) | ciphertext | poly_tag(16)]`.
pub fn seal_container(
    magic: [u8; 6],
    passphrase: &str,
    salt: [u8; SALT_LEN],
    plaintext: &[u8],
) -> Vec<u8> {
    let key = derive_key_from_passphrase(passphrase, &salt);
    let nonce = compute_nonce(&key, plaintext, &magic);
    let mut ciphertext = plaintext.to_vec();
    aes256_ctr_xor(&key, &nonce, &mut ciphertext);

    let mut mac_input = Vec::with_capacity(6 + SALT_LEN + NONCE_LEN + ciphertext.len());
    mac_input.extend_from_slice(&magic);
    mac_input.extend_from_slice(&salt);
    mac_input.extend_from_slice(&nonce);
    mac_input.extend_from_slice(&ciphertext);

    let poly_key = derive_poly_key(&key, &nonce);
    let tag = poly1305_tag(&poly_key, &mac_input);

    mac_input.extend_from_slice(&tag);
    mac_input
}

/// Authenticates (Poly1305) and decrypts (AES-256-CTR) a sealed container.
pub fn open_container(
    expected_magic: [u8; 6],
    passphrase: &str,
    container: &[u8],
) -> Result<Vec<u8>, CepakError> {
    let header_len = 6 + SALT_LEN + NONCE_LEN;
    if container.len() < header_len + TAG_LEN {
        return Err(CepakError::TruncatedContainer);
    }
    if container[..6] != expected_magic {
        return Err(CepakError::InvalidMagic);
    }
    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&container[6..6 + SALT_LEN]);
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&container[6 + SALT_LEN..header_len]);

    let tag_start = container.len() - TAG_LEN;
    let mut expected_tag = [0u8; TAG_LEN];
    expected_tag.copy_from_slice(&container[tag_start..]);

    let key = derive_key_from_passphrase(passphrase, &salt);
    let poly_key = derive_poly_key(&key, &nonce);
    let actual_tag = poly1305_tag(&poly_key, &container[..tag_start]);

    if !ct_eq_16(&actual_tag, &expected_tag) {
        return Err(CepakError::AuthenticationFailed);
    }

    let mut plaintext = container[header_len..tag_start].to_vec();
    aes256_ctr_xor(&key, &nonce, &mut plaintext);
    Ok(plaintext)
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
        let json = serde_json::to_vec(self).map_err(|e| CepakError::Serialization(e.to_string()))?;
        let salt = *b"CEPAK_SALT_V0001";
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
        let json = serde_json::to_vec(self).map_err(|e| CepakError::Serialization(e.to_string()))?;
        let salt = *b"CARIN_SALT_V0001";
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
}
