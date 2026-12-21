//! Shader define permutation hashing, macro preprocessing, and variant caching.
//!
//! This module provides deterministic, platform-independent building blocks for
//! compiling shader permutations without pulling in GPU or driver state:
//!
//! - [`ShaderDefines`] stores a canonically sorted map of preprocessor symbols
//!   (flag-only or key-value).
//! - [`ShaderVariantKey`] and [`compute_variant_key`] hash a shader name/source
//!   and its define set using 64-bit FNV-1a so keys remain stable across runs.
//! - [`preprocess_shader`] and [`preprocess_shader_with_options`] evaluate
//!   nested `#ifdef`, `#ifndef`, `#else`, and `#endif` directives with optional
//!   line-number preservation and value-macro substitution.
//! - [`ShaderVariantCache`] memoizes preprocessed shader variants with optional
//!   LRU capacity bounds, hit/miss/eviction statistics, and per-source
//!   invalidation for hot reload.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use serde::{Deserialize, Serialize};

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

/// Computes a deterministic 64-bit FNV-1a hash of `bytes`.
#[must_use]
pub fn hash_bytes_fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Incremental deterministic 64-bit FNV-1a hasher.
#[derive(Debug, Clone, Copy)]
struct Fnv1aHasher {
    state: u64,
}

impl Fnv1aHasher {
    const fn new() -> Self {
        Self {
            state: FNV_OFFSET_BASIS,
        }
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.state ^= u64::from(byte);
            self.state = self.state.wrapping_mul(FNV_PRIME);
        }
    }

    fn write_u8(&mut self, value: u8) {
        self.write_bytes(&[value]);
    }

    fn write_u64(&mut self, value: u64) {
        self.write_bytes(&value.to_le_bytes());
    }

    fn write_len_prefixed(&mut self, bytes: &[u8]) {
        self.write_u64(bytes.len() as u64);
        self.write_bytes(bytes);
    }

    const fn finish(self) -> u64 {
        self.state
    }
}

/// Canonical, insertion-order-independent collection of shader preprocessor defines.
///
/// Each key maps to `None` for a flag-only define (e.g. `#define USE_NORMAL_MAP`)
/// or `Some(value)` for a valued define (e.g. `#define MAX_LIGHTS 16`).
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ShaderDefines {
    entries: BTreeMap<String, Option<String>>,
}

impl ShaderDefines {
    /// Creates an empty define set.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a flag-only define (`None` value) and returns `self` for chaining.
    #[must_use]
    pub fn with_flag(mut self, name: impl Into<String>) -> Self {
        self.set_flag(name);
        self
    }

    /// Inserts a valued define (`Some(value)`) and returns `self` for chaining.
    #[must_use]
    pub fn with_value(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.set_value(name, value);
        self
    }

    /// Sets a flag-only define (`None` value).
    pub fn set_flag(&mut self, name: impl Into<String>) {
        self.entries.insert(name.into(), None);
    }

    /// Sets a valued define (`Some(value)`).
    pub fn set_value(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.entries.insert(name.into(), Some(value.into()));
    }

    /// Removes a define by name, returning its previous value if present.
    pub fn remove(&mut self, name: &str) -> Option<Option<String>> {
        self.entries.remove(name)
    }

    /// Returns `true` if `name` is defined (as either a flag or a value).
    #[must_use]
    pub fn is_defined(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    /// Looks up a define by name.
    ///
    /// Returns `None` if undefined, `Some(None)` if defined as a flag, and
    /// `Some(Some(value))` if defined with a value.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<Option<&str>> {
        self.entries.get(name).map(|v| v.as_deref())
    }

    /// Merges `other` into `self`, overwriting any conflicting keys.
    pub fn merge(&mut self, other: &Self) {
        for (key, value) in &other.entries {
            self.entries.insert(key.clone(), value.clone());
        }
    }

    /// Returns the number of defined symbols.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no symbols are defined.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Iterates over all defines in canonical (lexicographical) key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v.as_deref()))
    }

    /// Returns a canonical, human-readable representation sorted by key.
    ///
    /// Flags are formatted as `NAME` and valued defines as `NAME=VALUE`,
    /// separated by `;`.
    #[must_use]
    pub fn canonical_string(&self) -> String {
        let mut out = String::new();
        for (idx, (key, value)) in self.entries.iter().enumerate() {
            if idx > 0 {
                out.push(';');
            }
            out.push_str(key);
            if let Some(val) = value {
                out.push('=');
                out.push_str(val);
            }
        }
        out
    }

    /// Computes a deterministic 64-bit hash over the canonical define set.
    ///
    /// Length-prefixing and value-kind tags distinguish flags (`None`) from
    /// empty-string values (`Some("")`) and prevent boundary collisions.
    #[must_use]
    pub fn permutation_hash(&self) -> u64 {
        let mut hasher = Fnv1aHasher::new();
        hasher.write_u64(self.entries.len() as u64);
        for (key, value) in &self.entries {
            hasher.write_len_prefixed(key.as_bytes());
            match value {
                None => hasher.write_u8(0),
                Some(val) => {
                    hasher.write_u8(1);
                    hasher.write_len_prefixed(val.as_bytes());
                }
            }
        }
        hasher.finish()
    }
}

/// Deterministic permutation key identifying a shader source + define combination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ShaderVariantKey {
    /// Deterministic hash of the shader identifier or source text.
    pub source_hash: u64,
    /// Deterministic hash of the canonical [`ShaderDefines`] permutation.
    pub defines_hash: u64,
    /// Combined hash over both `source_hash` and `defines_hash`.
    pub combined_hash: u64,
}

impl ShaderVariantKey {
    /// Builds a key from precomputed source and define hashes.
    #[must_use]
    pub fn from_hashes(source_hash: u64, defines_hash: u64) -> Self {
        let mut hasher = Fnv1aHasher::new();
        hasher.write_u64(source_hash);
        hasher.write_u64(defines_hash);
        Self {
            source_hash,
            defines_hash,
            combined_hash: hasher.finish(),
        }
    }

    /// Formats the combined hash as a 16-character lowercase hexadecimal string.
    #[must_use]
    pub fn hex(&self) -> String {
        format!("{:016x}", self.combined_hash)
    }
}

impl fmt::Display for ShaderVariantKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.combined_hash)
    }
}

/// Computes a deterministic [`ShaderVariantKey`] from a shader name/id and defines.
#[must_use]
pub fn compute_variant_key(source_name: &str, defines: &ShaderDefines) -> ShaderVariantKey {
    let mut source_hasher = Fnv1aHasher::new();
    source_hasher.write_len_prefixed(source_name.as_bytes());
    let source_hash = source_hasher.finish();
    let defines_hash = defines.permutation_hash();
    ShaderVariantKey::from_hashes(source_hash, defines_hash)
}

/// Computes a deterministic [`ShaderVariantKey`] from raw shader source text and defines.
#[must_use]
pub fn compute_variant_key_from_source(
    source_name: &str,
    raw_source: &str,
    defines: &ShaderDefines,
) -> ShaderVariantKey {
    let mut source_hasher = Fnv1aHasher::new();
    source_hasher.write_len_prefixed(source_name.as_bytes());
    source_hasher.write_len_prefixed(raw_source.as_bytes());
    let source_hash = source_hasher.finish();
    let defines_hash = defines.permutation_hash();
    ShaderVariantKey::from_hashes(source_hash, defines_hash)
}

/// Options controlling shader macro preprocessing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreprocessOptions {
    /// Emit blank lines instead of removing directive and inactive lines so
    /// downstream compiler diagnostics retain original line numbers.
    pub preserve_line_numbers: bool,
    /// Substitute identifier occurrences of valued defines (`Some(value)`) on
    /// active lines outside `//` line comments and double-quoted strings.
    pub substitute_values: bool,
}

/// Errors reported by [`preprocess_shader`] and [`preprocess_shader_with_options`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreprocessError {
    /// A conditional directive (`#ifdef` / `#ifndef`) was missing its symbol name.
    MissingCondition {
        /// Directive name without the leading `#`.
        directive: &'static str,
        /// 1-based line number where the error occurred.
        line: usize,
    },
    /// A conditional directive contained an invalid identifier or extra tokens.
    InvalidCondition {
        /// Directive name without the leading `#`.
        directive: &'static str,
        /// Offending token text.
        token: String,
        /// 1-based line number where the error occurred.
        line: usize,
    },
    /// `#else` appeared without a matching `#ifdef` or `#ifndef`.
    UnexpectedElse {
        /// 1-based line number where `#else` appeared.
        line: usize,
    },
    /// A second `#else` appeared inside the same conditional block.
    DuplicateElse {
        /// 1-based line number where the duplicate `#else` appeared.
        line: usize,
    },
    /// `#endif` appeared without a matching `#ifdef` or `#ifndef`.
    UnexpectedEndif {
        /// 1-based line number where `#endif` appeared.
        line: usize,
    },
    /// Unexpected trailing tokens followed `#else` or `#endif`.
    UnexpectedTokens {
        /// Directive name without the leading `#`.
        directive: &'static str,
        /// Trailing token text.
        tokens: String,
        /// 1-based line number where the error occurred.
        line: usize,
    },
    /// A `#ifdef` or `#ifndef` block reached end-of-file without `#endif`.
    UnterminatedConditional {
        /// 1-based line number of the opening directive.
        line: usize,
    },
}

impl fmt::Display for PreprocessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingCondition { directive, line } => {
                write!(f, "line {line}: #{directive} missing identifier")
            }
            Self::InvalidCondition {
                directive,
                token,
                line,
            } => {
                write!(f, "line {line}: #{directive} invalid condition '{token}'")
            }
            Self::UnexpectedElse { line } => {
                write!(
                    f,
                    "line {line}: unexpected #else without matching #ifdef/#ifndef"
                )
            }
            Self::DuplicateElse { line } => {
                write!(f, "line {line}: duplicate #else in conditional block")
            }
            Self::UnexpectedEndif { line } => {
                write!(
                    f,
                    "line {line}: unexpected #endif without matching #ifdef/#ifndef"
                )
            }
            Self::UnexpectedTokens {
                directive,
                tokens,
                line,
            } => {
                write!(
                    f,
                    "line {line}: unexpected tokens after #{directive}: '{tokens}'"
                )
            }
            Self::UnterminatedConditional { line } => {
                write!(f, "line {line}: unterminated conditional directive")
            }
        }
    }
}

impl std::error::Error for PreprocessError {}

#[derive(Debug, Clone, Copy)]
struct BranchFrame {
    open_line: usize,
    parent_active: bool,
    current_active: bool,
    saw_else: bool,
}

/// Preprocesses `#ifdef`, `#ifndef`, `#else`, and `#endif` directives with
/// default [`PreprocessOptions`].
pub fn preprocess_shader(source: &str, defines: &ShaderDefines) -> Result<String, PreprocessError> {
    preprocess_shader_with_options(source, defines, PreprocessOptions::default())
}

/// Preprocesses `#ifdef`, `#ifndef`, `#else`, and `#endif` directives according
/// to `options`.
///
/// Input line endings are normalized to `\n`. Directives may have leading
/// whitespace before `#`, optional whitespace between `#` and the keyword, and
/// trailing `//` comments.
pub fn preprocess_shader_with_options(
    source: &str,
    defines: &ShaderDefines,
    options: PreprocessOptions,
) -> Result<String, PreprocessError> {
    if source.is_empty() {
        return Ok(String::new());
    }

    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
    let has_trailing_newline = normalized.ends_with('\n');
    let lines: Vec<&str> = normalized.split('\n').collect();
    let effective_count = if has_trailing_newline {
        lines.len().saturating_sub(1)
    } else {
        lines.len()
    };

    let mut stack: Vec<BranchFrame> = Vec::new();
    let mut output_lines: Vec<String> = Vec::with_capacity(effective_count);

    for (idx, raw_line) in lines[..effective_count].iter().enumerate() {
        let line_no = idx + 1;
        let is_active = stack.last().is_none_or(|frame| frame.current_active);

        if let Some(directive_rest) = raw_line.trim_start().strip_prefix('#') {
            let trimmed = strip_line_comment(directive_rest).trim();
            let mut parts = trimmed.split_whitespace();
            let Some(keyword) = parts.next() else {
                if is_active {
                    output_lines.push((*raw_line).to_string());
                } else if options.preserve_line_numbers {
                    output_lines.push(String::new());
                }
                continue;
            };

            match keyword {
                "ifdef" | "ifndef" => {
                    let directive_name = if keyword == "ifdef" {
                        "ifdef"
                    } else {
                        "ifndef"
                    };
                    let Some(ident) = parts.next() else {
                        return Err(PreprocessError::MissingCondition {
                            directive: directive_name,
                            line: line_no,
                        });
                    };
                    if !is_valid_identifier(ident) {
                        return Err(PreprocessError::InvalidCondition {
                            directive: directive_name,
                            token: ident.to_string(),
                            line: line_no,
                        });
                    }
                    if let Some(extra) = parts.next() {
                        return Err(PreprocessError::InvalidCondition {
                            directive: directive_name,
                            token: extra.to_string(),
                            line: line_no,
                        });
                    }
                    let cond = defines.is_defined(ident);
                    let branch_taken = if keyword == "ifdef" { cond } else { !cond };
                    stack.push(BranchFrame {
                        open_line: line_no,
                        parent_active: is_active,
                        current_active: is_active && branch_taken,
                        saw_else: false,
                    });
                    if options.preserve_line_numbers {
                        output_lines.push(String::new());
                    }
                    continue;
                }
                "else" => {
                    let remainder: Vec<&str> = parts.collect();
                    if !remainder.is_empty() {
                        return Err(PreprocessError::UnexpectedTokens {
                            directive: "else",
                            tokens: remainder.join(" "),
                            line: line_no,
                        });
                    }
                    let Some(frame) = stack.last_mut() else {
                        return Err(PreprocessError::UnexpectedElse { line: line_no });
                    };
                    if frame.saw_else {
                        return Err(PreprocessError::DuplicateElse { line: line_no });
                    }
                    frame.saw_else = true;
                    frame.current_active = frame.parent_active && !frame.current_active;
                    if options.preserve_line_numbers {
                        output_lines.push(String::new());
                    }
                    continue;
                }
                "endif" => {
                    let remainder: Vec<&str> = parts.collect();
                    if !remainder.is_empty() {
                        return Err(PreprocessError::UnexpectedTokens {
                            directive: "endif",
                            tokens: remainder.join(" "),
                            line: line_no,
                        });
                    }
                    if stack.pop().is_none() {
                        return Err(PreprocessError::UnexpectedEndif { line: line_no });
                    }
                    if options.preserve_line_numbers {
                        output_lines.push(String::new());
                    }
                    continue;
                }
                _ => {
                    // Non-conditional directives (e.g. `#version`, `#pragma`) pass through
                    // verbatim when active.
                }
            }
        }

        if is_active {
            if options.substitute_values {
                output_lines.push(substitute_define_values(raw_line, defines));
            } else {
                output_lines.push((*raw_line).to_string());
            }
        } else if options.preserve_line_numbers {
            output_lines.push(String::new());
        }
    }

    if let Some(frame) = stack.last() {
        return Err(PreprocessError::UnterminatedConditional {
            line: frame.open_line,
        });
    }

    let mut result = output_lines.join("\n");
    if has_trailing_newline && (!output_lines.is_empty() || options.preserve_line_numbers) {
        result.push('\n');
    }
    Ok(result)
}

fn is_valid_identifier(token: &str) -> bool {
    let mut chars = token.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn strip_line_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'/' && bytes[i + 1] == b'/' {
            return &line[..i];
        }
        i += 1;
    }
    line
}

fn substitute_define_values(line: &str, defines: &ShaderDefines) -> String {
    let mut out = String::with_capacity(line.len());
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];

        // Preserve single-line comments verbatim.
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            for &c in &chars[i..] {
                out.push(c);
            }
            break;
        }

        // Preserve double-quoted strings verbatim.
        if ch == '"' {
            out.push(ch);
            i += 1;
            while i < chars.len() {
                let c = chars[i];
                out.push(c);
                i += 1;
                if c == '\\' && i < chars.len() {
                    out.push(chars[i]);
                    i += 1;
                } else if c == '"' {
                    break;
                }
            }
            continue;
        }

        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            i += 1;
            while i < chars.len() && is_ident_char(chars[i]) {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            match defines.get(&ident) {
                Some(Some(value)) => out.push_str(value),
                _ => out.push_str(&ident),
            }
            continue;
        }

        out.push(ch);
        i += 1;
    }

    out
}

/// A cached, preprocessed shader variant entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedShaderVariant {
    /// Deterministic key for this variant.
    pub key: ShaderVariantKey,
    /// Logical name of the source shader (used for invalidation).
    pub source_name: String,
    /// Defines active when this variant was preprocessed.
    pub defines: ShaderDefines,
    /// Resulting preprocessed shader source.
    pub preprocessed_source: String,
}

/// Runtime telemetry for [`ShaderVariantCache`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShaderVariantCacheStats {
    /// Number of cache lookups that returned an existing variant.
    pub hits: u64,
    /// Number of cache lookups that required preprocessing/insertion.
    pub misses: u64,
    /// Number of variants evicted due to capacity limits.
    pub evictions: u64,
    /// Current number of cached variants.
    pub entries: usize,
}

struct CacheEntry {
    variant: CachedShaderVariant,
    last_used_tick: u64,
}

/// In-memory cache of preprocessed shader variants with optional LRU eviction.
pub struct ShaderVariantCache {
    entries: HashMap<ShaderVariantKey, CacheEntry>,
    max_entries: Option<usize>,
    tick: u64,
    hits: u64,
    misses: u64,
    evictions: u64,
}

impl Default for ShaderVariantCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ShaderVariantCache {
    /// Creates an unbounded shader variant cache.
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
            max_entries: None,
            tick: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    /// Creates a shader variant cache bounded to at most `max_entries` variants.
    ///
    /// When inserting into a full cache, the least-recently-used entry is evicted.
    /// A capacity of `0` disables retention while still preprocessing on demand.
    #[must_use]
    pub fn with_capacity(max_entries: usize) -> Self {
        Self {
            entries: HashMap::new(),
            max_entries: Some(max_entries),
            tick: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1);
        self.tick
    }

    /// Looks up a variant by key without modifying hit/miss stats or LRU order.
    #[must_use]
    pub fn peek(&self, key: &ShaderVariantKey) -> Option<&CachedShaderVariant> {
        self.entries.get(key).map(|entry| &entry.variant)
    }

    /// Returns `true` if the cache currently contains `key`.
    #[must_use]
    pub fn contains(&self, key: &ShaderVariantKey) -> bool {
        self.entries.contains_key(key)
    }

    /// Looks up a variant by key, updating LRU recency and hit/miss counters.
    pub fn get(&mut self, key: &ShaderVariantKey) -> Option<&CachedShaderVariant> {
        if self.entries.contains_key(key) {
            let now = self.next_tick();
            self.hits += 1;
            let entry = self.entries.get_mut(key)?;
            entry.last_used_tick = now;
            Some(&entry.variant)
        } else {
            self.misses += 1;
            None
        }
    }

    /// Inserts a prebuilt [`CachedShaderVariant`], evicting the LRU entry if needed.
    pub fn insert(&mut self, variant: CachedShaderVariant) -> ShaderVariantKey {
        let key = variant.key;
        if self.max_entries == Some(0) {
            return key;
        }

        let now = self.next_tick();
        if let Some(existing) = self.entries.get_mut(&key) {
            existing.variant = variant;
            existing.last_used_tick = now;
            return key;
        }

        if let Some(limit) = self.max_entries
            && self.entries.len() >= limit
        {
            self.evict_lru();
        }

        self.entries.insert(
            key,
            CacheEntry {
                variant,
                last_used_tick: now,
            },
        );
        key
    }

    /// Retrieves a cached variant or preprocesses and caches it using default options.
    ///
    /// Returns the deterministic [`ShaderVariantKey`] and the preprocessed source text.
    /// If preprocessing fails, nothing is inserted into the cache.
    pub fn get_or_preprocess(
        &mut self,
        source_name: &str,
        raw_source: &str,
        defines: &ShaderDefines,
    ) -> Result<(ShaderVariantKey, String), PreprocessError> {
        self.get_or_preprocess_with_options(
            source_name,
            raw_source,
            defines,
            PreprocessOptions::default(),
        )
    }

    /// Retrieves a cached variant or preprocesses and caches it with custom options.
    pub fn get_or_preprocess_with_options(
        &mut self,
        source_name: &str,
        raw_source: &str,
        defines: &ShaderDefines,
        options: PreprocessOptions,
    ) -> Result<(ShaderVariantKey, String), PreprocessError> {
        let key = compute_variant_key_from_source(source_name, raw_source, defines);

        if self.entries.contains_key(&key) {
            let now = self.next_tick();
            self.hits += 1;
            let entry = self.entries.get_mut(&key).expect("entry checked above");
            entry.last_used_tick = now;
            return Ok((key, entry.variant.preprocessed_source.clone()));
        }

        self.misses += 1;
        let preprocessed_source = preprocess_shader_with_options(raw_source, defines, options)?;

        if self.max_entries != Some(0) {
            let variant = CachedShaderVariant {
                key,
                source_name: source_name.to_string(),
                defines: defines.clone(),
                preprocessed_source: preprocessed_source.clone(),
            };
            self.insert(variant);
        }

        Ok((key, preprocessed_source))
    }

    /// Removes a single variant from the cache, returning it if present.
    pub fn remove(&mut self, key: &ShaderVariantKey) -> Option<CachedShaderVariant> {
        self.entries.remove(key).map(|entry| entry.variant)
    }

    /// Removes all cached variants belonging to `source_name`.
    ///
    /// Returns the number of removed variants.
    pub fn invalidate_source(&mut self, source_name: &str) -> usize {
        let before = self.entries.len();
        self.entries
            .retain(|_, entry| entry.variant.source_name != source_name);
        before - self.entries.len()
    }

    /// Clears all entries from the cache without resetting cumulative counters.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Returns the number of entries currently stored in the cache.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the cache holds no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns cumulative hit/miss/eviction statistics and current entry count.
    #[must_use]
    pub fn stats(&self) -> ShaderVariantCacheStats {
        ShaderVariantCacheStats {
            hits: self.hits,
            misses: self.misses,
            evictions: self.evictions,
            entries: self.entries.len(),
        }
    }

    /// Iterates over all keys currently present in the cache.
    pub fn keys(&self) -> impl Iterator<Item = &ShaderVariantKey> {
        self.entries.keys()
    }

    fn evict_lru(&mut self) {
        if let Some((&oldest_key, _)) = self
            .entries
            .iter()
            .min_by_key(|(_, entry)| entry.last_used_tick)
        {
            self.entries.remove(&oldest_key);
            self.evictions += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defines_canonical_order_and_mutation() {
        let mut a = ShaderDefines::new()
            .with_flag("Z_FLAG")
            .with_value("MAX_LIGHTS", "16")
            .with_flag("A_FLAG");

        let b = ShaderDefines::new()
            .with_flag("A_FLAG")
            .with_flag("Z_FLAG")
            .with_value("MAX_LIGHTS", "16");

        assert_eq!(a, b);
        assert_eq!(a.canonical_string(), "A_FLAG;MAX_LIGHTS=16;Z_FLAG");
        assert_eq!(a.permutation_hash(), b.permutation_hash());
        assert_eq!(a.get("A_FLAG"), Some(None));
        assert_eq!(a.get("MAX_LIGHTS"), Some(Some("16")));
        assert_eq!(a.get("MISSING"), None);
        assert!(a.is_defined("Z_FLAG"));
        assert!(!a.is_defined("MISSING"));

        assert_eq!(a.remove("Z_FLAG"), Some(None));
        assert!(!a.is_defined("Z_FLAG"));
        assert_eq!(a.len(), 2);

        let override_defs = ShaderDefines::new()
            .with_value("MAX_LIGHTS", "32")
            .with_flag("EXTRA");
        a.merge(&override_defs);
        assert_eq!(a.get("MAX_LIGHTS"), Some(Some("32")));
        assert!(a.is_defined("EXTRA"));
    }

    #[test]
    fn fnv1a_and_variant_keys_are_deterministic_and_collision_safe() {
        assert_eq!(hash_bytes_fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(hash_bytes_fnv1a(b"cairn"), hash_bytes_fnv1a(b"cairn"));
        assert_ne!(hash_bytes_fnv1a(b"cairn"), hash_bytes_fnv1a(b"CAIRN"));

        let flag_def = ShaderDefines::new().with_flag("FOO");
        let empty_val_def = ShaderDefines::new().with_value("FOO", "");
        assert_ne!(
            flag_def.permutation_hash(),
            empty_val_def.permutation_hash()
        );

        let k1 = compute_variant_key("pbr.wgsl", &flag_def);
        let k2 = compute_variant_key("pbr.wgsl", &empty_val_def);
        let k3 = compute_variant_key("shadow.wgsl", &flag_def);
        assert_ne!(k1, k2);
        assert_ne!(k1, k3);
        assert_eq!(k1.hex().len(), 16);
        assert_eq!(k1.to_string(), k1.hex());

        // Boundary separation on length-prefixed source + raw text.
        let s1 = compute_variant_key_from_source("ab", "c", &ShaderDefines::new());
        let s2 = compute_variant_key_from_source("a", "bc", &ShaderDefines::new());
        assert_ne!(s1, s2);
    }

    #[test]
    fn serde_round_trip() {
        let defines = ShaderDefines::new()
            .with_flag("USE_SHADOWS")
            .with_value("CASCADE_COUNT", "4");
        let key = compute_variant_key("pbr.wgsl", &defines);
        let cached = CachedShaderVariant {
            key,
            source_name: "pbr.wgsl".to_string(),
            defines: defines.clone(),
            preprocessed_source: "fn main() {}".to_string(),
        };

        let json = serde_json::to_string(&cached).expect("serialize variant");
        let decoded: CachedShaderVariant = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded, cached);

        let stats = ShaderVariantCacheStats {
            hits: 3,
            misses: 1,
            evictions: 0,
            entries: 1,
        };
        let stats_json = serde_json::to_string(&stats).expect("serialize stats");
        let decoded_stats: ShaderVariantCacheStats =
            serde_json::from_str(&stats_json).expect("deserialize stats");
        assert_eq!(decoded_stats, stats);
    }

    #[test]
    fn preprocess_ifdef_ifndef_else_endif() {
        let src = "\
header
#ifdef USE_NORMAL_MAP // trailing comment
normal_on
#else
normal_off
#endif
  #ifndef DISABLE_AO
ao_on
  #else
ao_off
  #endif
footer
";
        let on = ShaderDefines::new()
            .with_flag("USE_NORMAL_MAP")
            .with_flag("DISABLE_AO");
        let out_on = preprocess_shader(src, &on).expect("preprocess on");
        assert_eq!(out_on, "header\nnormal_on\nao_off\nfooter\n");

        let off = ShaderDefines::new();
        let out_off = preprocess_shader(src, &off).expect("preprocess off");
        assert_eq!(out_off, "header\nnormal_off\nao_on\nfooter\n");
    }

    #[test]
    fn preprocess_nested_conditionals() {
        let src = "\
#ifdef OUTER
outer_start
#ifdef INNER
inner_yes
#else
inner_no
#endif
outer_end
#else
#ifdef INNER
outer_off_inner_yes
#endif
outer_off
#endif
";
        let both = ShaderDefines::new().with_flag("OUTER").with_flag("INNER");
        assert_eq!(
            preprocess_shader(src, &both).expect("both"),
            "outer_start\ninner_yes\nouter_end\n"
        );

        let outer_only = ShaderDefines::new().with_flag("OUTER");
        assert_eq!(
            preprocess_shader(src, &outer_only).expect("outer only"),
            "outer_start\ninner_no\nouter_end\n"
        );

        let inner_only = ShaderDefines::new().with_flag("INNER");
        assert_eq!(
            preprocess_shader(src, &inner_only).expect("inner only"),
            "outer_off_inner_yes\nouter_off\n"
        );

        let none = ShaderDefines::new();
        assert_eq!(preprocess_shader(src, &none).expect("none"), "outer_off\n");
    }

    #[test]
    fn preprocess_preserve_line_numbers_and_crlf() {
        let src = "line1\r\n#ifdef FOO\r\nline3\r\n#else\r\nline5\r\n#endif\r\nline7\r\n";
        let options = PreprocessOptions {
            preserve_line_numbers: true,
            substitute_values: false,
        };
        let out = preprocess_shader_with_options(src, &ShaderDefines::new(), options)
            .expect("preserve lines");
        assert_eq!(out, "line1\n\n\n\nline5\n\nline7\n");
    }

    #[test]
    fn preprocess_value_substitution_skips_comments_and_strings() {
        let src = "\
let count = MAX_LIGHTS; // MAX_LIGHTS in comment
let label = \"MAX_LIGHTS\";
let flag_name = USE_FLAG;
let partial = MAX_LIGHTS_EXTRA;
";
        let defines = ShaderDefines::new()
            .with_value("MAX_LIGHTS", "16")
            .with_flag("USE_FLAG");
        let options = PreprocessOptions {
            preserve_line_numbers: false,
            substitute_values: true,
        };
        let out = preprocess_shader_with_options(src, &defines, options).expect("substitute");
        assert_eq!(
            out,
            "\
let count = 16; // MAX_LIGHTS in comment
let label = \"MAX_LIGHTS\";
let flag_name = USE_FLAG;
let partial = MAX_LIGHTS_EXTRA;
"
        );
    }

    #[test]
    fn preprocess_empty_and_no_directives() {
        assert_eq!(preprocess_shader("", &ShaderDefines::new()).unwrap(), "");
        let plain = "fn main() -> vec4<f32> { return vec4<f32>(1.0); }";
        assert_eq!(
            preprocess_shader(plain, &ShaderDefines::new()).unwrap(),
            plain
        );
    }

    #[test]
    fn preprocess_error_cases() {
        let defs = ShaderDefines::new();

        assert_eq!(
            preprocess_shader("#ifdef\n#endif", &defs),
            Err(PreprocessError::MissingCondition {
                directive: "ifdef",
                line: 1
            })
        );
        assert_eq!(
            preprocess_shader("#ifndef 123BAD\n#endif", &defs),
            Err(PreprocessError::InvalidCondition {
                directive: "ifndef",
                token: "123BAD".to_string(),
                line: 1
            })
        );
        assert_eq!(
            preprocess_shader("#ifdef FOO extra\n#endif", &defs),
            Err(PreprocessError::InvalidCondition {
                directive: "ifdef",
                token: "extra".to_string(),
                line: 1
            })
        );
        assert_eq!(
            preprocess_shader("#else\n", &defs),
            Err(PreprocessError::UnexpectedElse { line: 1 })
        );
        assert_eq!(
            preprocess_shader("#ifdef FOO\n#else\n#else\n#endif", &defs),
            Err(PreprocessError::DuplicateElse { line: 3 })
        );
        assert_eq!(
            preprocess_shader("#endif\n", &defs),
            Err(PreprocessError::UnexpectedEndif { line: 1 })
        );
        assert_eq!(
            preprocess_shader("#ifdef FOO\n#else bad\n#endif", &defs),
            Err(PreprocessError::UnexpectedTokens {
                directive: "else",
                tokens: "bad".to_string(),
                line: 2
            })
        );
        assert_eq!(
            preprocess_shader("#ifdef FOO\nline2", &defs),
            Err(PreprocessError::UnterminatedConditional { line: 1 })
        );
    }

    #[test]
    fn cache_hit_miss_and_order_independence() {
        let src = "#ifdef A\na\n#endif\n#ifdef B\nb\n#endif";
        let mut cache = ShaderVariantCache::new();

        let defs1 = ShaderDefines::new().with_flag("A").with_flag("B");
        let defs2 = ShaderDefines::new().with_flag("B").with_flag("A");

        let (k1, out1) = cache.get_or_preprocess("test.wgsl", src, &defs1).unwrap();
        let (k2, out2) = cache.get_or_preprocess("test.wgsl", src, &defs2).unwrap();

        assert_eq!(k1, k2);
        assert_eq!(out1, "a\nb");
        assert_eq!(out2, "a\nb");
        assert_eq!(
            cache.stats(),
            ShaderVariantCacheStats {
                hits: 1,
                misses: 1,
                evictions: 0,
                entries: 1,
            }
        );
        assert!(cache.contains(&k1));
        assert!(cache.peek(&k1).is_some());
    }

    #[test]
    fn cache_lru_eviction() {
        let mut cache = ShaderVariantCache::with_capacity(2);
        let src = "#ifdef X\nX\n#endif";

        let d1 = ShaderDefines::new().with_value("ID", "1");
        let d2 = ShaderDefines::new().with_value("ID", "2");
        let d3 = ShaderDefines::new().with_value("ID", "3");

        let (k1, _) = cache.get_or_preprocess("s.wgsl", src, &d1).unwrap();
        let (k2, _) = cache.get_or_preprocess("s.wgsl", src, &d2).unwrap();
        // Touch k1 so k2 becomes least recently used.
        assert!(cache.get(&k1).is_some());

        let (k3, _) = cache.get_or_preprocess("s.wgsl", src, &d3).unwrap();
        assert!(cache.contains(&k1));
        assert!(!cache.contains(&k2));
        assert!(cache.contains(&k3));
        assert_eq!(cache.stats().evictions, 1);
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn cache_zero_capacity_invalidation_and_error_handling() {
        let mut zero_cache = ShaderVariantCache::with_capacity(0);
        let (k, out) = zero_cache
            .get_or_preprocess("a.wgsl", "hello", &ShaderDefines::new())
            .unwrap();
        assert_eq!(out, "hello");
        assert!(!zero_cache.contains(&k));
        assert!(zero_cache.is_empty());

        let mut cache = ShaderVariantCache::new();
        let d = ShaderDefines::new();
        let (ka, _) = cache.get_or_preprocess("a.wgsl", "a", &d).unwrap();
        let (kb, _) = cache.get_or_preprocess("b.wgsl", "b", &d).unwrap();
        assert_eq!(cache.invalidate_source("a.wgsl"), 1);
        assert!(!cache.contains(&ka));
        assert!(cache.contains(&kb));

        let err = cache.get_or_preprocess("bad.wgsl", "#ifdef NO_END", &d);
        assert!(err.is_err());
        assert_eq!(cache.len(), 1);

        assert!(cache.remove(&kb).is_some());
        assert!(cache.is_empty());

        let _ = cache.get_or_preprocess("c.wgsl", "c", &d).unwrap();
        cache.clear();
        assert!(cache.is_empty());
    }
}
