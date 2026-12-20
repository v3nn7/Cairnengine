//! Layered Engine / Project / User key-value configuration store.
//!
//! Provides a deterministic, dependency-light configuration store with three
//! persistent layers ([`ConfigLayer::Engine`], [`ConfigLayer::Project`],
//! [`ConfigLayer::User`]) plus a transient runtime override layer. Precedence
//! from lowest to highest is:
//!
//! `Engine < Project < User < Runtime Override`
//!
//! Values are strongly typed via [`ConfigValue`] and can be serialized to and
//! parsed from a human-readable, INI-style text format with `[section]` headers.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Persistent configuration layer, ordered from lowest to highest precedence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigLayer {
    /// Built-in engine defaults (lowest precedence).
    Engine,
    /// Project-level configuration overriding engine defaults.
    Project,
    /// User-local configuration overriding project and engine values.
    User,
}

impl ConfigLayer {
    /// All layers in ascending precedence order.
    pub const ALL: [Self; 3] = [Self::Engine, Self::Project, Self::User];

    /// Returns the lowercase canonical name of this layer.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Engine => "engine",
            Self::Project => "project",
            Self::User => "user",
        }
    }
}

impl fmt::Display for ConfigLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ConfigLayer {
    type Err = ConfigError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "engine" => Ok(Self::Engine),
            "project" => Ok(Self::Project),
            "user" => Ok(Self::User),
            other => Err(ConfigError::InvalidLayer {
                value: other.to_string(),
            }),
        }
    }
}

/// Identifies which layer supplied an effective configuration value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigSource {
    /// Supplied by one of the persistent layers.
    Layer(ConfigLayer),
    /// Supplied by a transient runtime override.
    Override,
}

/// A strongly typed configuration value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ConfigValue {
    /// Boolean flag.
    Bool(bool),
    /// Signed 64-bit integer.
    Int(i64),
    /// 64-bit floating-point number.
    Float(f64),
    /// UTF-8 string.
    String(String),
    /// Ordered list of UTF-8 strings.
    List(Vec<String>),
}

impl ConfigValue {
    /// Returns the type name of this value for diagnostics.
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::Float(_) => "float",
            Self::String(_) => "string",
            Self::List(_) => "list",
        }
    }

    /// Returns the boolean value if this variant is [`ConfigValue::Bool`].
    pub const fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the integer value if this variant is [`ConfigValue::Int`].
    pub const fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the non-negative integer value if this variant is [`ConfigValue::Int`] and `>= 0`.
    pub const fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Int(v) if *v >= 0 => Some(*v as u64),
            _ => None,
        }
    }

    /// Returns the floating-point value, widening [`ConfigValue::Int`] to `f64`.
    pub const fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Float(v) => Some(*v),
            Self::Int(v) => Some(*v as f64),
            _ => None,
        }
    }

    /// Returns the string slice if this variant is [`ConfigValue::String`].
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(v) => Some(v.as_str()),
            _ => None,
        }
    }

    /// Returns the list slice if this variant is [`ConfigValue::List`].
    pub fn as_list(&self) -> Option<&[String]> {
        match self {
            Self::List(v) => Some(v.as_slice()),
            _ => None,
        }
    }

    /// Formats this value in the text serializer syntax.
    pub fn to_text(&self) -> String {
        format_value(self)
    }
}

impl fmt::Display for ConfigValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&format_value(self))
    }
}

impl From<bool> for ConfigValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for ConfigValue {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<i32> for ConfigValue {
    fn from(value: i32) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<u32> for ConfigValue {
    fn from(value: u32) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<f64> for ConfigValue {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl From<f32> for ConfigValue {
    fn from(value: f32) -> Self {
        Self::Float(f64::from(value))
    }
}

impl From<String> for ConfigValue {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<&str> for ConfigValue {
    fn from(value: &str) -> Self {
        Self::String(value.to_string())
    }
}

impl From<Vec<String>> for ConfigValue {
    fn from(value: Vec<String>) -> Self {
        Self::List(value)
    }
}

/// Errors produced by [`ConfigStore`] operations and text serialization/parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// A configuration key failed validation.
    InvalidKey {
        /// The rejected key string.
        key: String,
        /// Human-readable reason the key was rejected.
        reason: &'static str,
    },
    /// A layer name could not be parsed.
    InvalidLayer {
        /// The unrecognized layer string.
        value: String,
    },
    /// A typed getter encountered a value with a different variant.
    TypeMismatch {
        /// The queried key.
        key: String,
        /// The expected type name.
        expected: &'static str,
        /// The actual type name stored under the key.
        actual: &'static str,
    },
    /// Text configuration parsing failed on a specific 1-based line number.
    ParseError {
        /// 1-based line number where parsing failed.
        line: usize,
        /// Human-readable parse error description.
        message: String,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidKey { key, reason } => write!(f, "invalid config key '{key}': {reason}"),
            Self::InvalidLayer { value } => write!(f, "invalid config layer '{value}'"),
            Self::TypeMismatch {
                key,
                expected,
                actual,
            } => write!(
                f,
                "config key '{key}' expected type '{expected}', found '{actual}'"
            ),
            Self::ParseError { line, message } => {
                write!(f, "config parse error on line {line}: {message}")
            }
        }
    }
}

impl Error for ConfigError {}

/// Layered key-value configuration store with runtime overrides and text serialization.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigStore {
    engine: BTreeMap<String, ConfigValue>,
    project: BTreeMap<String, ConfigValue>,
    user: BTreeMap<String, ConfigValue>,
    overrides: BTreeMap<String, ConfigValue>,
}

impl ConfigStore {
    /// Creates an empty configuration store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces a key in the given persistent layer.
    ///
    /// Returns the previous value stored in that same layer, if any.
    pub fn set(
        &mut self,
        layer: ConfigLayer,
        key: impl Into<String>,
        value: impl Into<ConfigValue>,
    ) -> Result<Option<ConfigValue>, ConfigError> {
        let key = key.into();
        validate_key(&key)?;
        Ok(self.layer_map_mut(layer).insert(key, value.into()))
    }

    /// Removes a key from the given persistent layer, returning the removed value.
    pub fn remove(&mut self, layer: ConfigLayer, key: &str) -> Option<ConfigValue> {
        self.layer_map_mut(layer).remove(key)
    }

    /// Removes all keys from the given persistent layer.
    pub fn clear_layer(&mut self, layer: ConfigLayer) {
        self.layer_map_mut(layer).clear();
    }

    /// Inserts or replaces a key in the transient runtime override layer.
    ///
    /// Returns the previous override value for that key, if any.
    pub fn set_override(
        &mut self,
        key: impl Into<String>,
        value: impl Into<ConfigValue>,
    ) -> Result<Option<ConfigValue>, ConfigError> {
        let key = key.into();
        validate_key(&key)?;
        Ok(self.overrides.insert(key, value.into()))
    }

    /// Applies multiple runtime overrides atomically after validating all keys.
    pub fn apply_overrides<I, K, V>(&mut self, entries: I) -> Result<(), ConfigError>
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<ConfigValue>,
    {
        let mut validated = Vec::new();
        for (key, value) in entries {
            let key = key.into();
            validate_key(&key)?;
            validated.push((key, value.into()));
        }
        for (key, value) in validated {
            self.overrides.insert(key, value);
        }
        Ok(())
    }

    /// Removes a key from the transient runtime override layer.
    pub fn remove_override(&mut self, key: &str) -> Option<ConfigValue> {
        self.overrides.remove(key)
    }

    /// Clears all transient runtime overrides.
    pub fn clear_overrides(&mut self) {
        self.overrides.clear();
    }

    /// Returns `true` if the key has an active transient runtime override.
    pub fn has_override(&self, key: &str) -> bool {
        self.overrides.contains_key(key)
    }

    /// Returns the effective value for `key`, respecting precedence
    /// (`Override > User > Project > Engine`).
    pub fn get(&self, key: &str) -> Option<&ConfigValue> {
        self.resolve(key).map(|(value, _)| value)
    }

    /// Returns the value stored specifically in `layer` without fallback.
    pub fn get_in_layer(&self, layer: ConfigLayer, key: &str) -> Option<&ConfigValue> {
        self.layer_map(layer).get(key)
    }

    /// Returns the effective value and the [`ConfigSource`] that supplied it.
    pub fn resolve(&self, key: &str) -> Option<(&ConfigValue, ConfigSource)> {
        if let Some(value) = self.overrides.get(key) {
            return Some((value, ConfigSource::Override));
        }
        if let Some(value) = self.user.get(key) {
            return Some((value, ConfigSource::Layer(ConfigLayer::User)));
        }
        if let Some(value) = self.project.get(key) {
            return Some((value, ConfigSource::Layer(ConfigLayer::Project)));
        }
        self.engine
            .get(key)
            .map(|value| (value, ConfigSource::Layer(ConfigLayer::Engine)))
    }

    /// Returns the [`ConfigSource`] that currently provides `key`, if present.
    pub fn effective_source(&self, key: &str) -> Option<ConfigSource> {
        self.resolve(key).map(|(_, source)| source)
    }

    /// Returns `true` if `key` exists in any layer or in the override map.
    pub fn contains_key(&self, key: &str) -> bool {
        self.overrides.contains_key(key)
            || self.user.contains_key(key)
            || self.project.contains_key(key)
            || self.engine.contains_key(key)
    }

    /// Returns a read-only view of the entries stored in a persistent layer.
    pub fn layer_entries(&self, layer: ConfigLayer) -> &BTreeMap<String, ConfigValue> {
        self.layer_map(layer)
    }

    /// Returns a read-only view of the active transient overrides.
    pub fn overrides(&self) -> &BTreeMap<String, ConfigValue> {
        &self.overrides
    }

    /// Returns all unique keys across all layers and overrides, sorted lexicographically.
    pub fn keys(&self) -> Vec<&str> {
        let mut keys = BTreeSet::new();
        for layer in [&self.engine, &self.project, &self.user, &self.overrides] {
            for key in layer.keys() {
                keys.insert(key.as_str());
            }
        }
        keys.into_iter().collect()
    }

    /// Returns all unique keys starting with `prefix`, sorted lexicographically.
    pub fn keys_with_prefix(&self, prefix: &str) -> Vec<&str> {
        self.keys()
            .into_iter()
            .filter(|key| key.starts_with(prefix))
            .collect()
    }

    /// Materializes a flattened map containing the effective value for every key.
    pub fn merged(&self) -> BTreeMap<String, ConfigValue> {
        let mut out = BTreeMap::new();
        for layer in [&self.engine, &self.project, &self.user, &self.overrides] {
            for (k, v) in layer {
                out.insert(k.clone(), v.clone());
            }
        }
        out
    }

    /// Returns all effective entries that are absent from or differ from the `Engine` layer.
    pub fn diff_from_engine(&self) -> BTreeMap<String, ConfigValue> {
        let mut diff = BTreeMap::new();
        for (key, value) in self.merged() {
            if self.engine.get(&key) != Some(&value) {
                diff.insert(key, value);
            }
        }
        diff
    }

    // --- Typed getters (lenient: return Option) ---

    /// Returns the effective boolean value for `key`.
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(ConfigValue::as_bool)
    }

    /// Returns the effective boolean value for `key`, or `default` if absent or mismatched.
    pub fn get_bool_or(&self, key: &str, default: bool) -> bool {
        self.get_bool(key).unwrap_or(default)
    }

    /// Returns the effective `i64` value for `key`.
    pub fn get_i64(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(ConfigValue::as_i64)
    }

    /// Returns the effective `i64` value for `key`, or `default` if absent or mismatched.
    pub fn get_i64_or(&self, key: &str, default: i64) -> i64 {
        self.get_i64(key).unwrap_or(default)
    }

    /// Returns the effective non-negative `u64` value for `key`.
    pub fn get_u64(&self, key: &str) -> Option<u64> {
        self.get(key).and_then(ConfigValue::as_u64)
    }

    /// Returns the effective non-negative `u64` value for `key`, or `default`.
    pub fn get_u64_or(&self, key: &str, default: u64) -> u64 {
        self.get_u64(key).unwrap_or(default)
    }

    /// Returns the effective `f64` value for `key`, widening integers.
    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(ConfigValue::as_f64)
    }

    /// Returns the effective `f64` value for `key`, or `default` if absent or mismatched.
    pub fn get_f64_or(&self, key: &str, default: f64) -> f64 {
        self.get_f64(key).unwrap_or(default)
    }

    /// Returns the effective string slice for `key`.
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(ConfigValue::as_str)
    }

    /// Returns the effective string for `key`, or `default` if absent or mismatched.
    pub fn get_string_or(&self, key: &str, default: &str) -> String {
        self.get_str(key).unwrap_or(default).to_string()
    }

    /// Returns the effective string list slice for `key`.
    pub fn get_list(&self, key: &str) -> Option<&[String]> {
        self.get(key).and_then(ConfigValue::as_list)
    }

    // --- Typed getters (strict: report TypeMismatch) ---

    /// Returns the effective boolean value for `key`, or an error if it has another type.
    pub fn try_get_bool(&self, key: &str) -> Result<Option<bool>, ConfigError> {
        match self.get(key) {
            None => Ok(None),
            Some(v) => v
                .as_bool()
                .map(Some)
                .ok_or_else(|| ConfigError::TypeMismatch {
                    key: key.to_string(),
                    expected: "bool",
                    actual: v.type_name(),
                }),
        }
    }

    /// Returns the effective `i64` value for `key`, or an error if it has another type.
    pub fn try_get_i64(&self, key: &str) -> Result<Option<i64>, ConfigError> {
        match self.get(key) {
            None => Ok(None),
            Some(v) => v
                .as_i64()
                .map(Some)
                .ok_or_else(|| ConfigError::TypeMismatch {
                    key: key.to_string(),
                    expected: "int",
                    actual: v.type_name(),
                }),
        }
    }

    /// Returns the effective `f64` value for `key`, or an error if it is neither float nor int.
    pub fn try_get_f64(&self, key: &str) -> Result<Option<f64>, ConfigError> {
        match self.get(key) {
            None => Ok(None),
            Some(v) => v
                .as_f64()
                .map(Some)
                .ok_or_else(|| ConfigError::TypeMismatch {
                    key: key.to_string(),
                    expected: "float",
                    actual: v.type_name(),
                }),
        }
    }

    /// Returns the effective string slice for `key`, or an error if it has another type.
    pub fn try_get_str(&self, key: &str) -> Result<Option<&str>, ConfigError> {
        match self.get(key) {
            None => Ok(None),
            Some(v) => v
                .as_str()
                .map(Some)
                .ok_or_else(|| ConfigError::TypeMismatch {
                    key: key.to_string(),
                    expected: "string",
                    actual: v.type_name(),
                }),
        }
    }

    /// Returns the effective list slice for `key`, or an error if it has another type.
    pub fn try_get_list(&self, key: &str) -> Result<Option<&[String]>, ConfigError> {
        match self.get(key) {
            None => Ok(None),
            Some(v) => v
                .as_list()
                .map(Some)
                .ok_or_else(|| ConfigError::TypeMismatch {
                    key: key.to_string(),
                    expected: "list",
                    actual: v.type_name(),
                }),
        }
    }

    // --- Text serialization ---

    /// Serializes a single persistent layer to the INI-style text format.
    pub fn serialize_layer(&self, layer: ConfigLayer) -> String {
        serialize_map(self.layer_map(layer))
    }

    /// Serializes the active transient overrides to the INI-style text format.
    pub fn serialize_overrides(&self) -> String {
        serialize_map(&self.overrides)
    }

    /// Serializes the merged effective configuration to the INI-style text format.
    pub fn serialize_effective(&self) -> String {
        serialize_map(&self.merged())
    }

    /// Parses INI-style text and merges the resulting entries into `layer`.
    ///
    /// Parsing is atomic: if any line fails to parse, `layer` is left unchanged.
    /// Returns the number of entries loaded.
    pub fn load_layer_text(
        &mut self,
        layer: ConfigLayer,
        text: &str,
    ) -> Result<usize, ConfigError> {
        let parsed = parse_text(text)?;
        let count = parsed.len();
        let target = self.layer_map_mut(layer);
        for (k, v) in parsed {
            target.insert(k, v);
        }
        Ok(count)
    }

    fn layer_map(&self, layer: ConfigLayer) -> &BTreeMap<String, ConfigValue> {
        match layer {
            ConfigLayer::Engine => &self.engine,
            ConfigLayer::Project => &self.project,
            ConfigLayer::User => &self.user,
        }
    }

    fn layer_map_mut(&mut self, layer: ConfigLayer) -> &mut BTreeMap<String, ConfigValue> {
        match layer {
            ConfigLayer::Engine => &mut self.engine,
            ConfigLayer::Project => &mut self.project,
            ConfigLayer::User => &mut self.user,
        }
    }
}

/// Validates a configuration key.
///
/// Keys must be non-empty, contain no whitespace or reserved syntax characters
/// (`=`, `#`, `;`, `[`, `]`), and contain no empty dot-separated segments.
pub fn validate_key(key: &str) -> Result<(), ConfigError> {
    let invalid = |reason: &'static str| ConfigError::InvalidKey {
        key: key.to_string(),
        reason,
    };

    if key.is_empty() {
        return Err(invalid("key cannot be empty"));
    }
    if key.starts_with('.') || key.ends_with('.') || key.contains("..") {
        return Err(invalid("key contains an empty dot-separated segment"));
    }
    if key
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '=' | '#' | ';' | '[' | ']'))
    {
        return Err(invalid("key contains whitespace or reserved characters"));
    }
    Ok(())
}

/// Serializes a sorted key-value map into INI-style text with `[section]` headers.
///
/// Keys without a `.` are emitted at the top level. Dotted keys are grouped
/// under `[prefix]`, where `prefix` is everything before the final `.`.
pub fn serialize_map(map: &BTreeMap<String, ConfigValue>) -> String {
    let mut top_level: Vec<(&str, &ConfigValue)> = Vec::new();
    let mut sections: BTreeMap<&str, Vec<(&str, &ConfigValue)>> = BTreeMap::new();

    for (key, value) in map {
        if let Some((section, leaf)) = key.rsplit_once('.') {
            sections.entry(section).or_default().push((leaf, value));
        } else {
            top_level.push((key.as_str(), value));
        }
    }

    let mut out = String::new();
    for (key, value) in top_level {
        out.push_str(key);
        out.push_str(" = ");
        out.push_str(&format_value(value));
        out.push('\n');
    }

    for (section, entries) in sections {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push('[');
        out.push_str(section);
        out.push_str("]\n");
        for (leaf, value) in entries {
            out.push_str(leaf);
            out.push_str(" = ");
            out.push_str(&format_value(value));
            out.push('\n');
        }
    }

    out
}

/// Parses INI-style configuration text into a sorted key-value map.
pub fn parse_text(text: &str) -> Result<BTreeMap<String, ConfigValue>, ConfigError> {
    let mut map = BTreeMap::new();
    let mut current_section: Option<String> = None;

    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }

        if let Some(rest) = line.strip_prefix('[') {
            let section = rest
                .strip_suffix(']')
                .ok_or_else(|| ConfigError::ParseError {
                    line: line_no,
                    message: "unclosed section header".to_string(),
                })?;
            let section = section.trim();
            validate_key(section).map_err(|err| ConfigError::ParseError {
                line: line_no,
                message: err.to_string(),
            })?;
            current_section = Some(section.to_string());
            continue;
        }

        let (raw_key, raw_value) = line
            .split_once('=')
            .ok_or_else(|| ConfigError::ParseError {
                line: line_no,
                message: "expected 'key = value'".to_string(),
            })?;
        let leaf_key = raw_key.trim();
        validate_key(leaf_key).map_err(|err| ConfigError::ParseError {
            line: line_no,
            message: err.to_string(),
        })?;

        let full_key = match &current_section {
            Some(section) => format!("{section}.{leaf_key}"),
            None => leaf_key.to_string(),
        };
        let value = parse_value(raw_value.trim(), line_no)?;
        map.insert(full_key, value);
    }

    Ok(map)
}

fn format_value(value: &ConfigValue) -> String {
    match value {
        ConfigValue::Bool(b) => {
            if *b {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        ConfigValue::Int(i) => i.to_string(),
        ConfigValue::Float(f) => {
            let s = f.to_string();
            if f.is_finite() && !s.contains('.') && !s.contains('e') && !s.contains('E') {
                format!("{s}.0")
            } else {
                s
            }
        }
        ConfigValue::String(s) => format_quoted_string(s),
        ConfigValue::List(items) => {
            let inner: Vec<String> = items.iter().map(|s| format_quoted_string(s)).collect();
            format!("[{}]", inner.join(", "))
        }
    }
}

fn format_quoted_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn parse_value(raw: &str, line: usize) -> Result<ConfigValue, ConfigError> {
    if raw.is_empty() {
        return Err(ConfigError::ParseError {
            line,
            message: "empty value".to_string(),
        });
    }

    if raw.starts_with('"') {
        let (parsed, rest) = parse_quoted_string(raw, line)?;
        if !rest.trim().is_empty() {
            return Err(ConfigError::ParseError {
                line,
                message: format!("unexpected trailing characters after string: '{rest}'"),
            });
        }
        return Ok(ConfigValue::String(parsed));
    }

    if raw.starts_with('[') {
        let inner = raw
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .ok_or_else(|| ConfigError::ParseError {
                line,
                message: "unclosed list literal".to_string(),
            })?;
        return parse_list_items(inner, line).map(ConfigValue::List);
    }

    match raw {
        "true" => return Ok(ConfigValue::Bool(true)),
        "false" => return Ok(ConfigValue::Bool(false)),
        _ => {}
    }

    if !raw.contains('.') && !raw.contains('e') && !raw.contains('E') {
        if let Ok(i) = raw.parse::<i64>() {
            return Ok(ConfigValue::Int(i));
        }
    }

    if let Ok(f) = raw.parse::<f64>() {
        if f.is_finite() {
            return Ok(ConfigValue::Float(f));
        }
        return Err(ConfigError::ParseError {
            line,
            message: format!("non-finite float literal '{raw}'"),
        });
    }

    Err(ConfigError::ParseError {
        line,
        message: format!("invalid value literal '{raw}'"),
    })
}

fn parse_quoted_string(input: &str, line: usize) -> Result<(String, &str), ConfigError> {
    let mut chars = input.char_indices();
    let Some((_, '"')) = chars.next() else {
        return Err(ConfigError::ParseError {
            line,
            message: "expected opening quote".to_string(),
        });
    };

    let mut out = String::new();
    let mut escaped = false;
    for (idx, ch) in chars {
        if escaped {
            match ch {
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => {
                    return Err(ConfigError::ParseError {
                        line,
                        message: format!("unknown escape sequence '\\{other}'"),
                    });
                }
            }
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Ok((out, &input[idx + 1..]));
        } else {
            out.push(ch);
        }
    }

    Err(ConfigError::ParseError {
        line,
        message: "unclosed quoted string".to_string(),
    })
}

fn parse_list_items(inner: &str, line: usize) -> Result<Vec<String>, ConfigError> {
    let mut rest = inner.trim();
    if rest.is_empty() {
        return Ok(Vec::new());
    }

    let mut items = Vec::new();
    loop {
        if !rest.starts_with('"') {
            return Err(ConfigError::ParseError {
                line,
                message: "list elements must be quoted strings".to_string(),
            });
        }
        let (item, after) = parse_quoted_string(rest, line)?;
        items.push(item);
        rest = after.trim();
        if rest.is_empty() {
            break;
        }
        rest = rest
            .strip_prefix(',')
            .ok_or_else(|| ConfigError::ParseError {
                line,
                message: "expected ',' between list elements".to_string(),
            })?;
        rest = rest.trim();
    }

    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_precedence_and_override_resolution() {
        let mut store = ConfigStore::new();
        store
            .set(ConfigLayer::Engine, "render.vsync", true)
            .unwrap();
        store
            .set(ConfigLayer::Engine, "render.fps_cap", 60)
            .unwrap();
        store.set(ConfigLayer::Engine, "audio.volume", 0.5).unwrap();

        assert_eq!(store.get_bool("render.vsync"), Some(true));
        assert_eq!(
            store.effective_source("render.vsync"),
            Some(ConfigSource::Layer(ConfigLayer::Engine))
        );

        store
            .set(ConfigLayer::Project, "render.fps_cap", 120)
            .unwrap();
        assert_eq!(store.get_i64("render.fps_cap"), Some(120));
        assert_eq!(
            store.effective_source("render.fps_cap"),
            Some(ConfigSource::Layer(ConfigLayer::Project))
        );

        store.set(ConfigLayer::User, "render.fps_cap", 240).unwrap();
        assert_eq!(store.get_i64("render.fps_cap"), Some(240));
        assert_eq!(
            store.effective_source("render.fps_cap"),
            Some(ConfigSource::Layer(ConfigLayer::User))
        );

        store.set_override("render.fps_cap", 144).unwrap();
        assert!(store.has_override("render.fps_cap"));
        assert_eq!(store.get_i64("render.fps_cap"), Some(144));
        assert_eq!(
            store.effective_source("render.fps_cap"),
            Some(ConfigSource::Override)
        );

        // Removing the override falls back to User layer.
        assert_eq!(
            store.remove_override("render.fps_cap"),
            Some(ConfigValue::Int(144))
        );
        assert!(!store.has_override("render.fps_cap"));
        assert_eq!(store.get_i64("render.fps_cap"), Some(240));

        // Clearing User falls back to Project.
        store.clear_layer(ConfigLayer::User);
        assert_eq!(store.get_i64("render.fps_cap"), Some(120));
    }

    #[test]
    fn typed_getters_and_mismatch_errors() {
        let mut store = ConfigStore::new();
        store.set(ConfigLayer::Engine, "flag", true).unwrap();
        store.set(ConfigLayer::Engine, "count", 42_i64).unwrap();
        store.set(ConfigLayer::Engine, "neg", -5_i64).unwrap();
        store.set(ConfigLayer::Engine, "scale", 1.5_f64).unwrap();
        store.set(ConfigLayer::Engine, "title", "Cairn").unwrap();
        store
            .set(
                ConfigLayer::Engine,
                "tags",
                vec!["dev".to_string(), "vulkan".to_string()],
            )
            .unwrap();

        assert_eq!(store.get_bool_or("flag", false), true);
        assert_eq!(store.get_bool_or("missing", true), true);
        assert_eq!(store.get_i64("count"), Some(42));
        assert_eq!(store.get_u64("count"), Some(42));
        assert_eq!(store.get_u64("neg"), None);
        assert_eq!(store.get_u64_or("neg", 7), 7);
        assert_eq!(store.get_f64("scale"), Some(1.5));
        assert_eq!(store.get_f64("count"), Some(42.0));
        assert_eq!(store.get_str("title"), Some("Cairn"));
        assert_eq!(store.get_string_or("missing", "fallback"), "fallback");
        assert_eq!(
            store.get_list("tags"),
            Some(&["dev".to_string(), "vulkan".to_string()][..])
        );

        assert_eq!(store.try_get_bool("missing"), Ok(None));
        assert_eq!(store.try_get_f64("count"), Ok(Some(42.0)));
        assert_eq!(
            store.try_get_bool("title"),
            Err(ConfigError::TypeMismatch {
                key: "title".to_string(),
                expected: "bool",
                actual: "string",
            })
        );
        assert_eq!(
            store.try_get_i64("scale"),
            Err(ConfigError::TypeMismatch {
                key: "scale".to_string(),
                expected: "int",
                actual: "float",
            })
        );
    }

    #[test]
    fn key_validation_rejects_bad_keys() {
        for bad in [
            "", ".a", "a.", "a..b", "a b", "a=b", "a#b", "a;b", "a[0]", "a]b",
        ] {
            assert!(
                matches!(validate_key(bad), Err(ConfigError::InvalidKey { .. })),
                "expected key '{bad}' to be rejected"
            );
        }
        assert!(validate_key("render.shadows.cascade_count").is_ok());
        assert!(validate_key("debug_mode").is_ok());
    }

    #[test]
    fn layer_from_str_and_display() {
        assert_eq!(ConfigLayer::from_str("engine"), Ok(ConfigLayer::Engine));
        assert_eq!(ConfigLayer::from_str("Project"), Ok(ConfigLayer::Project));
        assert_eq!(ConfigLayer::from_str(" USER "), Ok(ConfigLayer::User));
        assert!(ConfigLayer::from_str("unknown").is_err());
        assert_eq!(ConfigLayer::Project.to_string(), "project");
    }

    #[test]
    fn apply_overrides_is_atomic_on_error() {
        let mut store = ConfigStore::new();
        let res = store.apply_overrides([
            ("good.key", ConfigValue::Bool(true)),
            ("bad key", ConfigValue::Int(1)),
        ]);
        assert!(matches!(res, Err(ConfigError::InvalidKey { .. })));
        assert!(!store.contains_key("good.key"));
    }

    #[test]
    fn serialize_and_parse_round_trip() {
        let mut store = ConfigStore::new();
        store.set(ConfigLayer::Engine, "app_name", "Cairn").unwrap();
        store.set(ConfigLayer::Engine, "debug", false).unwrap();
        store
            .set(ConfigLayer::Engine, "render.exposure", 1.0_f64)
            .unwrap();
        store
            .set(ConfigLayer::Engine, "render.shadows.cascades", 4)
            .unwrap();
        store
            .set(ConfigLayer::Engine, "render.shadows.bias", -0.0025_f64)
            .unwrap();
        store
            .set(
                ConfigLayer::Engine,
                "paths.note",
                "line1\nline2\t\"quoted\" \\ slash",
            )
            .unwrap();
        store
            .set(
                ConfigLayer::Engine,
                "paths.search",
                vec![
                    "assets/core".to_string(),
                    "mods, extra".to_string(),
                    "user \"local\"".to_string(),
                ],
            )
            .unwrap();
        store
            .set(ConfigLayer::Engine, "paths.empty", Vec::<String>::new())
            .unwrap();

        let text = store.serialize_layer(ConfigLayer::Engine);
        let mut loaded = ConfigStore::new();
        let count = loaded.load_layer_text(ConfigLayer::Engine, &text).unwrap();

        assert_eq!(count, 8);
        assert_eq!(
            store.layer_entries(ConfigLayer::Engine),
            loaded.layer_entries(ConfigLayer::Engine)
        );
        // Ensure whole float stayed Float rather than Int.
        assert_eq!(
            loaded.get_in_layer(ConfigLayer::Engine, "render.exposure"),
            Some(&ConfigValue::Float(1.0))
        );
    }

    #[test]
    fn parse_handles_comments_and_blank_lines() {
        let text = r#"
            # Top-level comment
            ; Semicolon comment
            fullscreen = true

            [window]
            width = 1920
            height = 1080
        "#;

        let mut store = ConfigStore::new();
        let count = store.load_layer_text(ConfigLayer::User, text).unwrap();
        assert_eq!(count, 3);
        assert_eq!(store.get_bool("fullscreen"), Some(true));
        assert_eq!(store.get_i64("window.width"), Some(1920));
        assert_eq!(store.get_i64("window.height"), Some(1080));
    }

    #[test]
    fn parse_errors_report_line_number_and_leave_store_unchanged() {
        let mut store = ConfigStore::new();
        store.set(ConfigLayer::Project, "existing", 1).unwrap();

        let bad = "valid = 1\n[unclosed\n";
        let err = store
            .load_layer_text(ConfigLayer::Project, bad)
            .unwrap_err();
        assert_eq!(
            err,
            ConfigError::ParseError {
                line: 2,
                message: "unclosed section header".to_string(),
            }
        );
        assert!(!store.contains_key("valid"));
        assert_eq!(store.get_i64("existing"), Some(1));

        let bad_escape = "msg = \"hi\\x\"";
        assert!(matches!(
            parse_text(bad_escape),
            Err(ConfigError::ParseError { line: 1, .. })
        ));
    }

    #[test]
    fn diff_from_engine_and_prefix_queries() {
        let mut store = ConfigStore::new();
        store.set(ConfigLayer::Engine, "a.one", 1).unwrap();
        store.set(ConfigLayer::Engine, "a.two", 2).unwrap();
        store.set(ConfigLayer::Project, "a.two", 2).unwrap(); // same as engine
        store.set(ConfigLayer::User, "a.one", 10).unwrap();
        store.set_override("b.extra", "hi").unwrap();

        let diff = store.diff_from_engine();
        assert_eq!(diff.len(), 2);
        assert_eq!(diff.get("a.one"), Some(&ConfigValue::Int(10)));
        assert_eq!(
            diff.get("b.extra"),
            Some(&ConfigValue::String("hi".to_string()))
        );
        assert_eq!(store.keys_with_prefix("a."), vec!["a.one", "a.two"]);
    }

    #[test]
    fn serde_json_round_trip() {
        let mut store = ConfigStore::new();
        store
            .set(ConfigLayer::Engine, "render.scale", 1.25)
            .unwrap();
        store.set(ConfigLayer::User, "profile", "default").unwrap();
        store.set_override("debug", true).unwrap();

        let json = serde_json::to_string(&store).unwrap();
        let decoded: ConfigStore = serde_json::from_str(&json).unwrap();
        assert_eq!(store, decoded);
    }
}
