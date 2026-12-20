//! String table registry with fallback language chains, placeholder substitution,
//! and CLDR-style pluralization rules.
//!
//! This module is self-contained and designed for runtime localization in Cairnengine.
//! Messages are stored in [`StringTable`]s keyed by normalized BCP-47-like [`LocaleId`]s
//! and managed by a [`LocalizationRegistry`].
//!
//! # Example
//!
//! ```rust
//! use cairn_base::localization::{
//!     LocaleId, LocalizationRegistry, Params, PluralCategory, StringTable,
//! };
//! use std::collections::BTreeMap;
//!
//! let en = LocaleId::new("en").unwrap();
//! let mut table = StringTable::new(en.clone());
//! table.insert("greeting", "Hello, {name}!");
//! table.insert_plural(
//!     "items",
//!     BTreeMap::from([
//!         (PluralCategory::One, "{count} item".to_string()),
//!         (PluralCategory::Other, "{count} items".to_string()),
//!     ]),
//! );
//!
//! let mut registry = LocalizationRegistry::new(en);
//! registry.register_table(table);
//!
//! assert_eq!(
//!     registry.format("greeting", &Params::new().with("name", "World")),
//!     "Hello, World!"
//! );
//! assert_eq!(registry.plural("items", 1, &Params::new()), "1 item");
//! assert_eq!(registry.plural("items", 5, &Params::new()), "5 items");
//! ```

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Errors produced by localization parsing, lookup, or strict template formatting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalizationError {
    /// A locale tag was empty or contained unsupported characters.
    InvalidLocale(String),
    /// A plural category string did not match a known CLDR category.
    InvalidPluralCategory(String),
    /// A JSON string table failed to parse or serialize.
    JsonError(String),
    /// A template contained an unclosed `{` or stray `}` delimiter.
    InvalidPlaceholderSyntax(String),
    /// A required placeholder parameter was missing during strict formatting.
    MissingPlaceholder(String),
}

impl fmt::Display for LocalizationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLocale(tag) => write!(f, "invalid locale tag: '{tag}'"),
            Self::InvalidPluralCategory(cat) => write!(f, "invalid plural category: '{cat}'"),
            Self::JsonError(msg) => write!(f, "localization JSON error: {msg}"),
            Self::InvalidPlaceholderSyntax(msg) => {
                write!(f, "invalid placeholder syntax: {msg}")
            }
            Self::MissingPlaceholder(key) => write!(f, "missing placeholder parameter: '{key}'"),
        }
    }
}

impl std::error::Error for LocalizationError {}

/// A normalized BCP-47-like language identifier (e.g., `en`, `en-US`, `zh-Hant-TW`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LocaleId(String);

impl LocaleId {
    /// Parses and normalizes a locale tag.
    ///
    /// Underscores are converted to hyphens, empty tags are rejected, and subtags are
    /// normalized using common BCP-47 casing conventions:
    /// - Primary language subtag: lowercase (e.g., `en`, `pt`)
    /// - 4-letter alpha subtag (script): Titlecase (e.g., `Hant`, `Latn`)
    /// - 2-letter alpha or 3-digit subtag (region): UPPERCASE (e.g., `US`, `BR`, `419`)
    /// - Other subtags: lowercase
    pub fn new(tag: &str) -> Result<Self, LocalizationError> {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            return Err(LocalizationError::InvalidLocale(tag.to_string()));
        }

        let mut parts = Vec::new();
        for (idx, raw_part) in trimmed.split(['-', '_']).enumerate() {
            if raw_part.is_empty() {
                return Err(LocalizationError::InvalidLocale(tag.to_string()));
            }
            if !raw_part.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Err(LocalizationError::InvalidLocale(tag.to_string()));
            }

            let normalized = if idx == 0 {
                raw_part.to_ascii_lowercase()
            } else if raw_part.len() == 4 && raw_part.bytes().all(|b| b.is_ascii_alphabetic()) {
                let mut chars = raw_part.chars();
                let mut s = String::with_capacity(4);
                if let Some(first) = chars.next() {
                    s.push(first.to_ascii_uppercase());
                }
                for c in chars {
                    s.push(c.to_ascii_lowercase());
                }
                s
            } else if (raw_part.len() == 2 && raw_part.bytes().all(|b| b.is_ascii_alphabetic()))
                || (raw_part.len() == 3 && raw_part.bytes().all(|b| b.is_ascii_digit()))
            {
                raw_part.to_ascii_uppercase()
            } else {
                raw_part.to_ascii_lowercase()
            };

            parts.push(normalized);
        }

        Ok(Self(parts.join("-")))
    }

    /// Returns the normalized locale tag string.
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the primary language subtag (e.g., `"en"` for `"en-US"`).
    #[inline]
    pub fn language(&self) -> &str {
        self.0.split('-').next().unwrap_or(self.0.as_str())
    }

    /// Returns the immediate parent locale by stripping the last subtag, if any.
    ///
    /// For example, `"zh-Hant-TW"` -> `Some("zh-Hant")`, `"zh-Hant"` -> `Some("zh")`,
    /// and `"zh"` -> `None`.
    pub fn parent(&self) -> Option<Self> {
        self.0
            .rsplit_once('-')
            .map(|(prefix, _)| Self(prefix.to_string()))
    }
}

impl fmt::Display for LocaleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for LocaleId {
    type Err = LocalizationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl AsRef<str> for LocaleId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// CLDR-style plural categories used for selecting pluralized message variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluralCategory {
    /// Zero form (used by e.g. Arabic, Welsh).
    Zero,
    /// Singular form (used by most languages).
    One,
    /// Dual form (used by e.g. Arabic, Welsh).
    Two,
    /// Paucal / few form (used by e.g. Slavic languages, Arabic, Welsh).
    Few,
    /// Many form (used by e.g. Russian, Polish, Arabic, Welsh).
    Many,
    /// Default / general plural form (always used as the fallback category).
    Other,
}

impl PluralCategory {
    /// Returns the lowercase canonical name of this plural category.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::One => "one",
            Self::Two => "two",
            Self::Few => "few",
            Self::Many => "many",
            Self::Other => "other",
        }
    }
}

impl fmt::Display for PluralCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PluralCategory {
    type Err = LocalizationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "zero" => Ok(Self::Zero),
            "one" => Ok(Self::One),
            "two" => Ok(Self::Two),
            "few" => Ok(Self::Few),
            "many" => Ok(Self::Many),
            "other" => Ok(Self::Other),
            _ => Err(LocalizationError::InvalidPluralCategory(s.to_string())),
        }
    }
}

/// Selects a built-in CLDR-style [`PluralCategory`] for an unsigned integer `count`
/// based on the primary language subtag of `locale`.
///
/// For unrecognized languages, defaults to English-style rules (`1 => One`, else `Other`).
pub fn select_plural_category(locale: &LocaleId, count: u64) -> PluralCategory {
    match locale.language() {
        // Languages with no grammatical plural distinction.
        "ja" | "zh" | "ko" | "vi" | "th" | "id" | "ms" => PluralCategory::Other,

        // French treats both 0 and 1 as singular.
        "fr" => {
            if count <= 1 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }

        // East & South Slavic (Russian, Ukrainian, Belarusian, Serbian, Croatian, Bosnian).
        "ru" | "uk" | "be" | "sr" | "hr" | "bs" => {
            let mod10 = count % 10;
            let mod100 = count % 100;
            if mod10 == 1 && mod100 != 11 {
                PluralCategory::One
            } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                PluralCategory::Few
            } else if mod10 == 0 || (5..=9).contains(&mod10) || (11..=14).contains(&mod100) {
                PluralCategory::Many
            } else {
                PluralCategory::Other
            }
        }

        // Polish.
        "pl" => {
            let mod10 = count % 10;
            let mod100 = count % 100;
            if count == 1 {
                PluralCategory::One
            } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                PluralCategory::Few
            } else if count != 1
                && (mod10 <= 1 || (5..=9).contains(&mod10) || (12..=14).contains(&mod100))
            {
                PluralCategory::Many
            } else {
                PluralCategory::Other
            }
        }

        // Czech & Slovak.
        "cs" | "sk" => match count {
            1 => PluralCategory::One,
            2..=4 => PluralCategory::Few,
            _ => PluralCategory::Other,
        },

        // Arabic.
        "ar" => {
            let mod100 = count % 100;
            if count == 0 {
                PluralCategory::Zero
            } else if count == 1 {
                PluralCategory::One
            } else if count == 2 {
                PluralCategory::Two
            } else if (3..=10).contains(&mod100) {
                PluralCategory::Few
            } else if (11..=99).contains(&mod100) {
                PluralCategory::Many
            } else {
                PluralCategory::Other
            }
        }

        // Welsh.
        "cy" => match count {
            0 => PluralCategory::Zero,
            1 => PluralCategory::One,
            2 => PluralCategory::Two,
            3 => PluralCategory::Few,
            6 => PluralCategory::Many,
            _ => PluralCategory::Other,
        },

        // Default (English, German, Spanish, Italian, Portuguese, Dutch, Nordic, etc.).
        _ => {
            if count == 1 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
    }
}

/// A single entry in a [`StringTable`]: either a simple string or a map of plural forms.
///
/// Serializes untagged in JSON so simple strings appear as `"Hello"` and pluralized
/// entries appear as `{ "one": "{count} item", "other": "{count} items" }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MessageEntry {
    /// A single non-pluralized message template.
    Simple(String),
    /// Pluralized message templates keyed by [`PluralCategory`].
    Plural(BTreeMap<PluralCategory, String>),
}

impl MessageEntry {
    /// Creates a simple message entry.
    pub fn simple(text: impl Into<String>) -> Self {
        Self::Simple(text.into())
    }

    /// Creates a pluralized message entry.
    pub fn plural(forms: BTreeMap<PluralCategory, String>) -> Self {
        Self::Plural(forms)
    }

    /// Resolves the template text for the given [`PluralCategory`].
    ///
    /// For [`MessageEntry::Simple`], returns the string directly.
    /// For [`MessageEntry::Plural`], falls back from `category` to [`PluralCategory::Other`],
    /// and finally to the first available entry if `Other` is absent.
    pub fn resolve(&self, category: PluralCategory) -> Option<&str> {
        match self {
            Self::Simple(text) => Some(text.as_str()),
            Self::Plural(forms) => forms
                .get(&category)
                .or_else(|| forms.get(&PluralCategory::Other))
                .or_else(|| forms.values().next())
                .map(String::as_str),
        }
    }
}

impl From<String> for MessageEntry {
    fn from(value: String) -> Self {
        Self::Simple(value)
    }
}

impl From<&str> for MessageEntry {
    fn from(value: &str) -> Self {
        Self::Simple(value.to_string())
    }
}

/// A collection of localized message entries for a single [`LocaleId`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StringTable {
    locale: LocaleId,
    entries: BTreeMap<String, MessageEntry>,
}

impl StringTable {
    /// Creates an empty string table for `locale`.
    pub fn new(locale: LocaleId) -> Self {
        Self {
            locale,
            entries: BTreeMap::new(),
        }
    }

    /// Returns the locale associated with this string table.
    #[inline]
    pub fn locale(&self) -> &LocaleId {
        &self.locale
    }

    /// Inserts a simple string message, returning the previous entry if one existed.
    pub fn insert(
        &mut self,
        key: impl Into<String>,
        value: impl Into<String>,
    ) -> Option<MessageEntry> {
        self.entries
            .insert(key.into(), MessageEntry::Simple(value.into()))
    }

    /// Inserts a pluralized message entry, returning the previous entry if one existed.
    pub fn insert_plural(
        &mut self,
        key: impl Into<String>,
        forms: BTreeMap<PluralCategory, String>,
    ) -> Option<MessageEntry> {
        self.entries.insert(key.into(), MessageEntry::Plural(forms))
    }

    /// Inserts a [`MessageEntry`], returning the previous entry if one existed.
    pub fn insert_entry(
        &mut self,
        key: impl Into<String>,
        entry: MessageEntry,
    ) -> Option<MessageEntry> {
        self.entries.insert(key.into(), entry)
    }

    /// Looks up a message entry by key without fallback.
    pub fn get(&self, key: &str) -> Option<&MessageEntry> {
        self.entries.get(key)
    }

    /// Removes a message entry by key.
    pub fn remove(&mut self, key: &str) -> Option<MessageEntry> {
        self.entries.remove(key)
    }

    /// Returns `true` if the table contains `key`.
    pub fn contains_key(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    /// Returns the number of entries in this table.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if this table has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns an iterator over all message keys in sorted order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    /// Merges all entries from `other` into `self`, overwriting duplicate keys.
    pub fn merge_from(&mut self, other: &Self) {
        for (key, entry) in &other.entries {
            self.entries.insert(key.clone(), entry.clone());
        }
    }

    /// Deserializes a JSON object mapping message keys to [`MessageEntry`] values
    /// into a new [`StringTable`] for `locale`.
    pub fn from_json(locale: LocaleId, json: &str) -> Result<Self, LocalizationError> {
        let entries: BTreeMap<String, MessageEntry> = serde_json::from_str(json)
            .map_err(|err| LocalizationError::JsonError(err.to_string()))?;
        Ok(Self { locale, entries })
    }

    /// Serializes this table's message entries to a compact JSON object string.
    pub fn to_json(&self) -> Result<String, LocalizationError> {
        serde_json::to_string(&self.entries)
            .map_err(|err| LocalizationError::JsonError(err.to_string()))
    }

    /// Serializes this table's message entries to a pretty-printed JSON object string.
    pub fn to_json_pretty(&self) -> Result<String, LocalizationError> {
        serde_json::to_string_pretty(&self.entries)
            .map_err(|err| LocalizationError::JsonError(err.to_string()))
    }
}

/// Named parameters for `{placeholder}` substitution in localized message templates.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Params {
    values: BTreeMap<String, String>,
}

impl Params {
    /// Creates an empty parameter map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a named parameter and returns `self` for chaining.
    pub fn with(mut self, key: impl Into<String>, value: impl fmt::Display) -> Self {
        self.values.insert(key.into(), value.to_string());
        self
    }

    /// Inserts or replaces a named parameter in place.
    pub fn set(&mut self, key: impl Into<String>, value: impl fmt::Display) -> &mut Self {
        self.values.insert(key.into(), value.to_string());
        self
    }

    /// Retrieves a parameter value by name.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    /// Returns `true` if a parameter with `key` exists.
    pub fn contains_key(&self, key: &str) -> bool {
        self.values.contains_key(key)
    }

    /// Returns the number of parameters.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Returns `true` if there are no parameters.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// Substitutes `{name}` placeholders in `template` using values from `params`.
///
/// Escaped braces `{{` and `}}` render as literal `{` and `}`.
/// Unknown placeholders, empty `{}` pairs, and unclosed `{` or stray `}` characters
/// are preserved verbatim without panicking.
pub fn format_template(template: &str, params: &Params) -> String {
    format_template_inner(template, params, false).unwrap_or_else(|_| template.to_string())
}

/// Strictly substitutes `{name}` placeholders in `template` using values from `params`.
///
/// Unlike [`format_template`], this returns an error if:
/// - A `{` is not matched with a closing `}` (or vice versa for stray `}`).
/// - A `{}` placeholder name is empty.
/// - A referenced placeholder key is missing from `params`.
pub fn try_format_template(template: &str, params: &Params) -> Result<String, LocalizationError> {
    format_template_inner(template, params, true)
}

fn format_template_inner(
    template: &str,
    params: &Params,
    strict: bool,
) -> Result<String, LocalizationError> {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '{' => {
                if chars.peek() == Some(&'{') {
                    chars.next();
                    out.push('{');
                    continue;
                }

                let mut key = String::new();
                let mut closed = false;
                while let Some(inner) = chars.next() {
                    if inner == '}' {
                        closed = true;
                        break;
                    }
                    key.push(inner);
                }

                if !closed {
                    if strict {
                        return Err(LocalizationError::InvalidPlaceholderSyntax(
                            "unclosed '{' in template".to_string(),
                        ));
                    }
                    out.push('{');
                    out.push_str(&key);
                } else if key.is_empty() {
                    if strict {
                        return Err(LocalizationError::InvalidPlaceholderSyntax(
                            "empty '{}' placeholder in template".to_string(),
                        ));
                    }
                    out.push_str("{}");
                } else if let Some(value) = params.get(&key) {
                    out.push_str(value);
                } else if strict {
                    return Err(LocalizationError::MissingPlaceholder(key));
                } else {
                    out.push('{');
                    out.push_str(&key);
                    out.push('}');
                }
            }
            '}' => {
                if chars.peek() == Some(&'}') {
                    chars.next();
                    out.push('}');
                } else if strict {
                    return Err(LocalizationError::InvalidPlaceholderSyntax(
                        "unmatched '}' in template".to_string(),
                    ));
                } else {
                    out.push('}');
                }
            }
            other => out.push(other),
        }
    }

    Ok(out)
}

type PluralRuleFn = Arc<dyn Fn(u64) -> PluralCategory + Send + Sync>;

/// Registry of [`StringTable`]s supporting fallback language chains, placeholder
/// substitution, and built-in or custom pluralization rules.
#[derive(Clone)]
pub struct LocalizationRegistry {
    tables: HashMap<LocaleId, StringTable>,
    fallback_chains: HashMap<LocaleId, Vec<LocaleId>>,
    default_locale: LocaleId,
    active_locale: LocaleId,
    plural_rules: HashMap<LocaleId, PluralRuleFn>,
}

impl fmt::Debug for LocalizationRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalizationRegistry")
            .field("default_locale", &self.default_locale)
            .field("active_locale", &self.active_locale)
            .field("locales", &self.locales())
            .field("fallback_chains", &self.fallback_chains)
            .field("custom_plural_rules", &self.plural_rules.len())
            .finish()
    }
}

impl LocalizationRegistry {
    /// Creates a new registry with `default_locale` set as both the default and active locale.
    pub fn new(default_locale: LocaleId) -> Self {
        Self {
            tables: HashMap::new(),
            fallback_chains: HashMap::new(),
            active_locale: default_locale.clone(),
            default_locale,
            plural_rules: HashMap::new(),
        }
    }

    /// Returns the default fallback locale.
    #[inline]
    pub fn default_locale(&self) -> &LocaleId {
        &self.default_locale
    }

    /// Updates the default fallback locale.
    pub fn set_default_locale(&mut self, locale: LocaleId) {
        self.default_locale = locale;
    }

    /// Returns the currently active locale used by convenience getters.
    #[inline]
    pub fn active_locale(&self) -> &LocaleId {
        &self.active_locale
    }

    /// Updates the currently active locale.
    pub fn set_active_locale(&mut self, locale: LocaleId) {
        self.active_locale = locale;
    }

    /// Registers a string table, replacing any existing table for the same locale.
    pub fn register_table(&mut self, table: StringTable) {
        self.tables.insert(table.locale.clone(), table);
    }

    /// Merges a string table into an existing table for the same locale, or inserts it
    /// if none is registered yet.
    pub fn merge_table(&mut self, table: StringTable) {
        if let Some(existing) = self.tables.get_mut(&table.locale) {
            existing.merge_from(&table);
        } else {
            self.tables.insert(table.locale.clone(), table);
        }
    }

    /// Removes and returns the string table for `locale`, if present.
    pub fn remove_table(&mut self, locale: &LocaleId) -> Option<StringTable> {
        self.tables.remove(locale)
    }

    /// Returns a reference to the string table registered for `locale`.
    pub fn table(&self, locale: &LocaleId) -> Option<&StringTable> {
        self.tables.get(locale)
    }

    /// Returns all registered locales in sorted order.
    pub fn locales(&self) -> Vec<&LocaleId> {
        let mut list: Vec<&LocaleId> = self.tables.keys().collect();
        list.sort();
        list
    }

    /// Registers an explicit fallback language chain for `locale`.
    ///
    /// When resolving messages for `locale`, the registry visits:
    /// 1. `locale` itself.
    /// 2. Explicit fallbacks for `locale` in order (expanding each recursively).
    /// 3. Parent subtags of `locale` (e.g., `zh-Hant-TW` -> `zh-Hant` -> `zh`).
    /// 4. The registry's `default_locale` (and its parent subtags).
    ///
    /// Duplicates and cycles are automatically skipped.
    pub fn set_fallback_chain(&mut self, locale: LocaleId, chain: Vec<LocaleId>) {
        self.fallback_chains.insert(locale, chain);
    }

    /// Computes the ordered, cycle-free fallback chain for `locale`.
    pub fn resolve_fallback_chain(&self, locale: &LocaleId) -> Vec<LocaleId> {
        let mut order = Vec::new();
        let mut visited = HashSet::new();

        self.collect_fallbacks(locale, &mut visited, &mut order);
        self.collect_fallbacks(&self.default_locale, &mut visited, &mut order);

        order
    }

    fn collect_fallbacks(
        &self,
        locale: &LocaleId,
        visited: &mut HashSet<LocaleId>,
        order: &mut Vec<LocaleId>,
    ) {
        if !visited.insert(locale.clone()) {
            return;
        }
        order.push(locale.clone());

        if let Some(explicit) = self.fallback_chains.get(locale) {
            for fallback in explicit {
                self.collect_fallbacks(fallback, visited, order);
            }
        }

        if let Some(parent) = locale.parent() {
            self.collect_fallbacks(&parent, visited, order);
        }
    }

    /// Registers a custom pluralization rule for `locale`.
    ///
    /// Custom rules override built-in CLDR rules for `locale` and its child locales
    /// unless a more specific child locale defines its own rule.
    pub fn set_plural_rule(
        &mut self,
        locale: LocaleId,
        rule: impl Fn(u64) -> PluralCategory + Send + Sync + 'static,
    ) {
        self.plural_rules.insert(locale, Arc::new(rule));
    }

    /// Determines the [`PluralCategory`] for `count` in `locale`.
    ///
    /// Checks custom rules on `locale` and its parent subtags first, then falls back
    /// to [`select_plural_category`].
    pub fn plural_category(&self, locale: &LocaleId, count: u64) -> PluralCategory {
        let mut current = Some(locale.clone());
        while let Some(loc) = current {
            if let Some(rule) = self.plural_rules.get(&loc) {
                return rule(count);
            }
            current = loc.parent();
        }
        select_plural_category(locale, count)
    }

    /// Looks up a message entry for `key` starting at `locale` and walking its fallback chain.
    ///
    /// Returns both the locale that provided the entry and the entry itself.
    pub fn lookup(&self, locale: &LocaleId, key: &str) -> Option<(LocaleId, &MessageEntry)> {
        for candidate in self.resolve_fallback_chain(locale) {
            if let Some(entry) = self.tables.get(&candidate).and_then(|t| t.get(key)) {
                return Some((candidate, entry));
            }
        }
        None
    }

    /// Looks up the raw template text for `key` in `locale`'s fallback chain.
    ///
    /// For plural entries, resolves using [`PluralCategory::Other`] (or first available form).
    pub fn try_get(&self, locale: &LocaleId, key: &str) -> Option<&str> {
        self.lookup(locale, key)
            .and_then(|(_, entry)| entry.resolve(PluralCategory::Other))
    }

    /// Gets the localized string for `key` using the active locale's fallback chain.
    ///
    /// Returns `key` itself if no translation is found in any fallback table.
    pub fn get(&self, key: &str) -> String {
        self.get_for(&self.active_locale, key)
    }

    /// Gets the localized string for `key` using `locale`'s fallback chain.
    ///
    /// Returns `key` itself if no translation is found in any fallback table.
    pub fn get_for(&self, locale: &LocaleId, key: &str) -> String {
        self.try_get(locale, key).unwrap_or(key).to_string()
    }

    /// Formats a localized message for `key` using the active locale and `params`.
    ///
    /// Returns `key` itself if no translation is found.
    pub fn format(&self, key: &str, params: &Params) -> String {
        self.format_for(&self.active_locale, key, params)
    }

    /// Formats a localized message for `key` using `locale`'s fallback chain and `params`.
    ///
    /// Returns `key` itself if no translation is found.
    pub fn format_for(&self, locale: &LocaleId, key: &str, params: &Params) -> String {
        match self.try_get(locale, key) {
            Some(template) => format_template(template, params),
            None => key.to_string(),
        }
    }

    /// Resolves and formats a pluralized message for `key` using the active locale.
    ///
    /// Automatically injects `{count}` into the formatting parameters if not already present.
    /// Plural category selection uses the locale that actually supplied the matched entry
    /// so fallback languages apply their own grammar rules.
    pub fn plural(&self, key: &str, count: u64, params: &Params) -> String {
        self.plural_for(&self.active_locale, key, count, params)
    }

    /// Resolves and formats a pluralized message for `key` using `locale`'s fallback chain.
    ///
    /// Automatically injects `{count}` into the formatting parameters if not already present.
    /// Plural category selection uses the locale that actually supplied the matched entry
    /// so fallback languages apply their own grammar rules.
    pub fn plural_for(&self, locale: &LocaleId, key: &str, count: u64, params: &Params) -> String {
        let Some((matched_locale, entry)) = self.lookup(locale, key) else {
            return key.to_string();
        };

        let category = self.plural_category(&matched_locale, count);
        let Some(template) = entry.resolve(category) else {
            return key.to_string();
        };

        if params.contains_key("count") {
            format_template(template, params)
        } else {
            let mut with_count = params.clone();
            with_count.set("count", count);
            format_template(template, &with_count)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loc(tag: &str) -> LocaleId {
        LocaleId::new(tag).unwrap()
    }

    #[test]
    fn locale_id_normalization_and_parent() {
        assert_eq!(loc("en").as_str(), "en");
        assert_eq!(loc("EN_us").as_str(), "en-US");
        assert_eq!(loc("zh_hant_tw").as_str(), "zh-Hant-TW");
        assert_eq!(loc("es-419").as_str(), "es-419");
        assert_eq!(loc("  pt_br ").as_str(), "pt-BR");

        let zh = loc("zh-Hant-TW");
        assert_eq!(zh.language(), "zh");
        let p1 = zh.parent().unwrap();
        assert_eq!(p1.as_str(), "zh-Hant");
        let p2 = p1.parent().unwrap();
        assert_eq!(p2.as_str(), "zh");
        assert!(p2.parent().is_none());
    }

    #[test]
    fn locale_id_rejects_invalid_tags() {
        assert!(LocaleId::new("").is_err());
        assert!(LocaleId::new("   ").is_err());
        assert!(LocaleId::new("en-").is_err());
        assert!(LocaleId::new("-en").is_err());
        assert!(LocaleId::new("en--US").is_err());
        assert!(LocaleId::new("en US").is_err());
        assert!(LocaleId::new("en$US").is_err());
    }

    #[test]
    fn plural_category_round_trip() {
        for cat in [
            PluralCategory::Zero,
            PluralCategory::One,
            PluralCategory::Two,
            PluralCategory::Few,
            PluralCategory::Many,
            PluralCategory::Other,
        ] {
            let parsed: PluralCategory = cat.to_string().parse().unwrap();
            assert_eq!(parsed, cat);
        }
        assert!("invalid".parse::<PluralCategory>().is_err());
    }

    #[test]
    fn built_in_plural_rules() {
        // English
        let en = loc("en-US");
        assert_eq!(select_plural_category(&en, 0), PluralCategory::Other);
        assert_eq!(select_plural_category(&en, 1), PluralCategory::One);
        assert_eq!(select_plural_category(&en, 2), PluralCategory::Other);

        // French
        let fr = loc("fr");
        assert_eq!(select_plural_category(&fr, 0), PluralCategory::One);
        assert_eq!(select_plural_category(&fr, 1), PluralCategory::One);
        assert_eq!(select_plural_category(&fr, 2), PluralCategory::Other);

        // Japanese (invariant)
        let ja = loc("ja");
        assert_eq!(select_plural_category(&ja, 0), PluralCategory::Other);
        assert_eq!(select_plural_category(&ja, 1), PluralCategory::Other);
        assert_eq!(select_plural_category(&ja, 5), PluralCategory::Other);

        // Russian
        let ru = loc("ru");
        assert_eq!(select_plural_category(&ru, 0), PluralCategory::Many);
        assert_eq!(select_plural_category(&ru, 1), PluralCategory::One);
        assert_eq!(select_plural_category(&ru, 2), PluralCategory::Few);
        assert_eq!(select_plural_category(&ru, 5), PluralCategory::Many);
        assert_eq!(select_plural_category(&ru, 11), PluralCategory::Many);
        assert_eq!(select_plural_category(&ru, 12), PluralCategory::Many);
        assert_eq!(select_plural_category(&ru, 21), PluralCategory::One);
        assert_eq!(select_plural_category(&ru, 24), PluralCategory::Few);
        assert_eq!(select_plural_category(&ru, 25), PluralCategory::Many);

        // Polish
        let pl = loc("pl");
        assert_eq!(select_plural_category(&pl, 1), PluralCategory::One);
        assert_eq!(select_plural_category(&pl, 2), PluralCategory::Few);
        assert_eq!(select_plural_category(&pl, 4), PluralCategory::Few);
        assert_eq!(select_plural_category(&pl, 5), PluralCategory::Many);
        assert_eq!(select_plural_category(&pl, 12), PluralCategory::Many);
        assert_eq!(select_plural_category(&pl, 22), PluralCategory::Few);
        assert_eq!(select_plural_category(&pl, 0), PluralCategory::Many);

        // Arabic
        let ar = loc("ar");
        assert_eq!(select_plural_category(&ar, 0), PluralCategory::Zero);
        assert_eq!(select_plural_category(&ar, 1), PluralCategory::One);
        assert_eq!(select_plural_category(&ar, 2), PluralCategory::Two);
        assert_eq!(select_plural_category(&ar, 3), PluralCategory::Few);
        assert_eq!(select_plural_category(&ar, 10), PluralCategory::Few);
        assert_eq!(select_plural_category(&ar, 11), PluralCategory::Many);
        assert_eq!(select_plural_category(&ar, 99), PluralCategory::Many);
        assert_eq!(select_plural_category(&ar, 100), PluralCategory::Other);

        // Czech
        let cs = loc("cs");
        assert_eq!(select_plural_category(&cs, 1), PluralCategory::One);
        assert_eq!(select_plural_category(&cs, 3), PluralCategory::Few);
        assert_eq!(select_plural_category(&cs, 5), PluralCategory::Other);

        // Welsh
        let cy = loc("cy");
        assert_eq!(select_plural_category(&cy, 0), PluralCategory::Zero);
        assert_eq!(select_plural_category(&cy, 1), PluralCategory::One);
        assert_eq!(select_plural_category(&cy, 2), PluralCategory::Two);
        assert_eq!(select_plural_category(&cy, 3), PluralCategory::Few);
        assert_eq!(select_plural_category(&cy, 6), PluralCategory::Many);
        assert_eq!(select_plural_category(&cy, 7), PluralCategory::Other);
    }

    #[test]
    fn placeholder_substitution_and_escaping() {
        let params = Params::new().with("user", "Ada").with("score", 42);

        assert_eq!(
            format_template("Hello, {user}! Score: {score}.", &params),
            "Hello, Ada! Score: 42."
        );
        assert_eq!(
            format_template("Use {{user}} for {user}.", &params),
            "Use {user} for Ada."
        );
        assert_eq!(
            format_template("Missing {unknown} and {} stay.", &params),
            "Missing {unknown} and {} stay."
        );
        assert_eq!(
            format_template("Unclosed {user and stray }", &params),
            "Unclosed {user and stray }"
        );
    }

    #[test]
    fn strict_placeholder_substitution() {
        let params = Params::new().with("name", "Cairn");

        assert_eq!(
            try_format_template("Welcome to {name}!", &params).unwrap(),
            "Welcome to Cairn!"
        );
        assert!(matches!(
            try_format_template("Hello, {missing}!", &params),
            Err(LocalizationError::MissingPlaceholder(ref k)) if k == "missing"
        ));
        assert!(matches!(
            try_format_template("Empty {}!", &params),
            Err(LocalizationError::InvalidPlaceholderSyntax(_))
        ));
        assert!(matches!(
            try_format_template("Unclosed {name", &params),
            Err(LocalizationError::InvalidPlaceholderSyntax(_))
        ));
        assert!(matches!(
            try_format_template("Stray } brace", &params),
            Err(LocalizationError::InvalidPlaceholderSyntax(_))
        ));
    }

    #[test]
    fn json_string_table_round_trip() {
        let json = r#"{
            "greeting": "Hello, {name}!",
            "files": {
                "one": "{count} file",
                "other": "{count} files"
            }
        }"#;

        let table = StringTable::from_json(loc("en"), json).unwrap();
        assert_eq!(table.len(), 2);
        assert_eq!(
            table
                .get("greeting")
                .unwrap()
                .resolve(PluralCategory::Other),
            Some("Hello, {name}!")
        );
        assert_eq!(
            table.get("files").unwrap().resolve(PluralCategory::One),
            Some("{count} file")
        );
        assert_eq!(
            table.get("files").unwrap().resolve(PluralCategory::Other),
            Some("{count} files")
        );

        let serialized = table.to_json().unwrap();
        let reparsed = StringTable::from_json(loc("en"), &serialized).unwrap();
        assert_eq!(table, reparsed);

        assert!(StringTable::from_json(loc("en"), "{not valid json").is_err());
    }

    #[test]
    fn fallback_chain_and_cycle_safety() {
        let mut registry = LocalizationRegistry::new(loc("en"));
        registry.set_fallback_chain(loc("fr-CA"), vec![loc("fr-FR"), loc("es")]);
        // Introduce a deliberate cycle: es -> fr-CA.
        registry.set_fallback_chain(loc("es"), vec![loc("fr-CA")]);

        let chain = registry.resolve_fallback_chain(&loc("fr-CA"));
        assert_eq!(
            chain,
            vec![loc("fr-CA"), loc("fr-FR"), loc("fr"), loc("es"), loc("en")]
        );
    }

    #[test]
    fn registry_lookup_with_fallback_and_plurals() {
        let mut en = StringTable::new(loc("en"));
        en.insert("app.title", "Cairn Engine");
        en.insert("only.en", "English fallback");
        en.insert_plural(
            "apples",
            BTreeMap::from([
                (PluralCategory::One, "{count} apple for {name}".to_string()),
                (
                    PluralCategory::Other,
                    "{count} apples for {name}".to_string(),
                ),
            ]),
        );

        let mut ru = StringTable::new(loc("ru"));
        ru.insert("app.title", "Движок Cairn");
        ru.insert_plural(
            "apples",
            BTreeMap::from([
                (PluralCategory::One, "{count} яблоко".to_string()),
                (PluralCategory::Few, "{count} яблока".to_string()),
                (PluralCategory::Many, "{count} яблок".to_string()),
                (PluralCategory::Other, "{count} яблока".to_string()),
            ]),
        );

        let mut registry = LocalizationRegistry::new(loc("en"));
        registry.register_table(en);
        registry.register_table(ru);
        registry.set_active_locale(loc("ru-RU"));

        // Falls back from ru-RU -> ru
        assert_eq!(registry.get("app.title"), "Движок Cairn");
        // Falls back from ru-RU -> ru -> en
        assert_eq!(registry.get("only.en"), "English fallback");
        // Missing everywhere returns key verbatim
        assert_eq!(registry.get("does.not.exist"), "does.not.exist");

        // Plural selection using matched locale (ru)
        assert_eq!(registry.plural("apples", 1, &Params::new()), "1 яблоко");
        assert_eq!(registry.plural("apples", 3, &Params::new()), "3 яблока");
        assert_eq!(registry.plural("apples", 5, &Params::new()), "5 яблок");
        assert_eq!(registry.plural("apples", 21, &Params::new()), "21 яблоко");

        // Caller can override {count} formatting explicitly
        assert_eq!(
            registry.plural("apples", 1, &Params::new().with("count", "одно")),
            "одно яблоко"
        );

        // Switch active locale to en and test extra placeholder
        registry.set_active_locale(loc("en"));
        assert_eq!(
            registry.plural("apples", 1, &Params::new().with("name", "Bob")),
            "1 apple for Bob"
        );
        assert_eq!(
            registry.plural("apples", 4, &Params::new().with("name", "Bob")),
            "4 apples for Bob"
        );
    }

    #[test]
    fn custom_plural_rule_overrides_built_in() {
        let mut en = StringTable::new(loc("en"));
        en.insert_plural(
            "gems",
            BTreeMap::from([
                (PluralCategory::Zero, "no gems".to_string()),
                (PluralCategory::One, "one gem".to_string()),
                (PluralCategory::Other, "{count} gems".to_string()),
            ]),
        );

        let mut registry = LocalizationRegistry::new(loc("en"));
        registry.register_table(en);
        registry.set_plural_rule(loc("en"), |n| match n {
            0 => PluralCategory::Zero,
            1 => PluralCategory::One,
            _ => PluralCategory::Other,
        });

        assert_eq!(registry.plural("gems", 0, &Params::new()), "no gems");
        assert_eq!(registry.plural("gems", 1, &Params::new()), "one gem");
        assert_eq!(registry.plural("gems", 7, &Params::new()), "7 gems");
    }

    #[test]
    fn merge_table_preserves_existing_keys() {
        let mut base = StringTable::new(loc("en"));
        base.insert("a", "A1");
        base.insert("b", "B1");

        let mut patch = StringTable::new(loc("en"));
        patch.insert("b", "B2");
        patch.insert("c", "C2");

        let mut registry = LocalizationRegistry::new(loc("en"));
        registry.register_table(base);
        registry.merge_table(patch);

        assert_eq!(registry.get("a"), "A1");
        assert_eq!(registry.get("b"), "B2");
        assert_eq!(registry.get("c"), "C2");
    }
}
