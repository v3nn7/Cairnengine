//! Fuzzy matcher and ranked command palette (`Ctrl+P`) view-model.
//!
//! Indexes entities, assets, commands, and components with scope prefixes
//! (`@`, `#`, `>`, `$`), optimal character-level fuzzy match scoring,
//! highlight index computation, and MRU recency boosting.
//!
//! This module is pure Rust with no UI toolkit dependencies.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// Category of an entry indexed in the quick-open palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum QuickOpenKind {
    /// A scene entity (prefix `@`).
    Entity,
    /// A project asset (prefix `#`).
    Asset,
    /// An editor command or action (prefix `>`).
    Command,
    /// A component type (prefix `$`).
    Component,
}

impl QuickOpenKind {
    /// Returns the single-character scope prefix used to filter to this kind.
    #[must_use]
    pub const fn prefix(self) -> char {
        match self {
            Self::Entity => '@',
            Self::Asset => '#',
            Self::Command => '>',
            Self::Component => '$',
        }
    }

    /// Returns a human-readable category label.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Entity => "Entity",
            Self::Asset => "Asset",
            Self::Command => "Command",
            Self::Component => "Component",
        }
    }

    /// Parses a leading scope prefix character into a [`QuickOpenKind`].
    #[must_use]
    pub const fn from_prefix(ch: char) -> Option<Self> {
        match ch {
            '@' => Some(Self::Entity),
            '#' => Some(Self::Asset),
            '>' => Some(Self::Command),
            '$' => Some(Self::Component),
            _ => None,
        }
    }

    /// Small tie-breaking boost applied during ranking.
    #[must_use]
    pub const fn default_priority_boost(self) -> i32 {
        match self {
            Self::Command => 4,
            Self::Entity => 3,
            Self::Asset => 2,
            Self::Component => 1,
        }
    }
}

/// A single indexable entry inside the quick-open palette.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickOpenItem {
    /// Unique stable identifier (for example `"entity:42"` or `"cmd:save"`).
    pub id: String,
    /// Entry category.
    pub kind: QuickOpenKind,
    /// Primary label displayed in the palette list and matched with highest weight.
    pub label: String,
    /// Secondary detail text (such as asset path, hierarchy path, or command category).
    pub detail: String,
    /// Optional shortcut text displayed on the right side of the row.
    pub shortcut: Option<String>,
    /// Additional searchable aliases or tags.
    pub keywords: Vec<String>,
    /// Static priority offset (higher values rank earlier on ties).
    pub base_priority: i32,
}

impl QuickOpenItem {
    /// Creates a new quick-open entry.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        kind: QuickOpenKind,
        label: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            label: label.into(),
            detail: String::new(),
            shortcut: None,
            keywords: Vec::new(),
            base_priority: 0,
        }
    }

    /// Convenience constructor for a scene entity entry.
    #[must_use]
    pub fn entity(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(id, QuickOpenKind::Entity, label)
    }

    /// Convenience constructor for an asset entry.
    #[must_use]
    pub fn asset(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(id, QuickOpenKind::Asset, label)
    }

    /// Convenience constructor for an editor command entry.
    #[must_use]
    pub fn command(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(id, QuickOpenKind::Command, label)
    }

    /// Convenience constructor for a component type entry.
    #[must_use]
    pub fn component(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(id, QuickOpenKind::Component, label)
    }

    /// Sets the secondary detail text.
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    /// Sets the optional keyboard shortcut display string.
    #[must_use]
    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Sets searchable keyword aliases.
    #[must_use]
    pub fn with_keywords<I, S>(mut self, keywords: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    /// Sets the static priority boost.
    #[must_use]
    pub const fn with_priority(mut self, priority: i32) -> Self {
        self.base_priority = priority;
        self
    }
}

/// Result of matching a query string against a single target string.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FuzzyMatch {
    /// Relevance score (higher is better).
    pub score: i32,
    /// Strictly ascending Unicode scalar (`char`) indices in the target string that matched.
    pub indices: Vec<usize>,
}

/// A contiguous highlighted or unhighlighted text span for UI rendering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HighlightSegment {
    /// Slice text belonging to this segment.
    pub text: String,
    /// Whether this segment matched the query.
    pub highlighted: bool,
}

/// Splits `text` into contiguous spans using sorted `char` highlight indices.
#[must_use]
pub fn highlight_segments(text: &str, indices: &[usize]) -> Vec<HighlightSegment> {
    if text.is_empty() {
        return Vec::new();
    }
    if indices.is_empty() {
        return vec![HighlightSegment {
            text: text.to_owned(),
            highlighted: false,
        }];
    }

    let mut segments = Vec::new();
    let mut current = String::new();
    let mut current_highlighted = false;
    let mut idx_pos = 0usize;

    for (char_pos, ch) in text.chars().enumerate() {
        while idx_pos < indices.len() && indices[idx_pos] < char_pos {
            idx_pos += 1;
        }
        let is_hit = idx_pos < indices.len() && indices[idx_pos] == char_pos;
        if is_hit {
            idx_pos += 1;
        }

        if current.is_empty() {
            current_highlighted = is_hit;
        } else if is_hit != current_highlighted {
            segments.push(HighlightSegment {
                text: std::mem::take(&mut current),
                highlighted: current_highlighted,
            });
            current_highlighted = is_hit;
        }
        current.push(ch);
    }

    if !current.is_empty() {
        segments.push(HighlightSegment {
            text: current,
            highlighted: current_highlighted,
        });
    }

    segments
}

// Fuzzy scoring weights.
const SCORE_MATCH: i32 = 16;
const SCORE_EXACT_CASE: i32 = 4;
const SCORE_CONSECUTIVE: i32 = 14;
const SCORE_BOUNDARY: i32 = 18;
const SCORE_START: i32 = 24;
const SCORE_EXACT_PREFIX: i32 = 30;
const SCORE_EXACT_MATCH: i32 = 60;
const PENALTY_GAP_START: i32 = -4;
const PENALTY_GAP_EXTEND: i32 = -1;
const PENALTY_LEADING: i32 = -2;
const PENALTY_LEADING_CAP: i32 = -18;
const NEG_INF: i32 = i32::MIN / 4;

// Cap DP table dimensions so pathological inputs fall back to linear greedy matching.
const MAX_DP_QUERY_LEN: usize = 64;
const MAX_DP_TARGET_LEN: usize = 512;

fn is_separator(ch: char) -> bool {
    matches!(
        ch,
        ' ' | '\t' | '_' | '-' | '/' | '\\' | '.' | ':' | ';' | ',' | '(' | ')' | '[' | ']'
    )
}

fn boundary_bonus(target: &[char], idx: usize) -> i32 {
    if idx == 0 {
        return SCORE_START;
    }
    let prev = target[idx - 1];
    let curr = target[idx];
    if is_separator(prev) && !is_separator(curr) {
        return SCORE_BOUNDARY;
    }
    if prev.is_lowercase() && curr.is_uppercase() {
        return SCORE_BOUNDARY;
    }
    if prev.is_alphabetic() && curr.is_ascii_digit() {
        return SCORE_BOUNDARY / 2;
    }
    0
}

fn char_match_score(query_ch: char, target: &[char], t_idx: usize) -> i32 {
    let mut s = SCORE_MATCH + boundary_bonus(target, t_idx);
    if query_ch == target[t_idx] {
        s = s.saturating_add(SCORE_EXACT_CASE);
    }
    s
}

/// Computes an optimal subsequence fuzzy match of `query` inside `target`.
///
/// Returns `None` if `query` is not a case-insensitive subsequence of `target`.
/// An empty query matches every target with score `0` and no highlight indices.
#[must_use]
pub fn fuzzy_match(query: &str, target: &str) -> Option<FuzzyMatch> {
    if query.is_empty() {
        return Some(FuzzyMatch {
            score: 0,
            indices: Vec::new(),
        });
    }
    if target.is_empty() {
        return None;
    }

    let q_chars: Vec<char> = query.chars().collect();
    let t_chars: Vec<char> = target.chars().collect();
    let q_len = q_chars.len();
    let t_len = t_chars.len();

    if q_len > t_len {
        return None;
    }

    let q_lower: Vec<char> = q_chars
        .iter()
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let t_lower: Vec<char> = t_chars
        .iter()
        .map(|c| c.to_ascii_lowercase())
        .collect();

    // Fast path for non-ASCII case folding: fall back to Unicode lowercase when needed.
    let (q_fold, t_fold) = if q_chars.iter().all(char::is_ascii)
        && t_chars.iter().all(char::is_ascii)
    {
        (q_lower, t_lower)
    } else {
        let qf: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
        let tf: Vec<char> = target.chars().flat_map(char::to_lowercase).collect();
        if qf.len() != q_len || tf.len() != t_len {
            return greedy_fuzzy_match(&q_chars, &t_chars);
        }
        (qf, tf)
    };

    if q_len > MAX_DP_QUERY_LEN || t_len > MAX_DP_TARGET_LEN {
        return greedy_fuzzy_match(&q_chars, &t_chars);
    }

    let width = t_len;
    let total = q_len * width;
    // `match_dp[qi * width + ti]` is best score ending with a match at (qi, ti).
    let mut match_dp = vec![NEG_INF; total];
    // `best_dp[qi * width + ti]` is best score matching q[0..=qi] within t[0..=ti].
    let mut best_dp = vec![NEG_INF; total];
    // Backpointer: true if the best match at (qi, ti) came directly from consecutive (qi-1, ti-1).
    let mut prev_consecutive = vec![false; total];
    // Backpointer: index in t of the best previous match when not consecutive.
    let mut best_pos = vec![0usize; total];

    // Row 0: match first query character.
    for ti in 0..t_len {
        if q_fold[0] == t_fold[ti] {
            let leading = (PENALTY_LEADING.saturating_mul(ti as i32)).max(PENALTY_LEADING_CAP);
            match_dp[ti] = char_match_score(q_chars[0], &t_chars, ti).saturating_add(leading);
        }
        if ti == 0 {
            best_dp[0] = match_dp[0];
            best_pos[0] = 0;
        } else if match_dp[ti] >= best_dp[ti - 1] {
            best_dp[ti] = match_dp[ti];
            best_pos[ti] = ti;
        } else {
            best_dp[ti] = best_dp[ti - 1];
            best_pos[ti] = best_pos[ti - 1];
        }
    }

    // Remaining rows.
    for qi in 1..q_len {
        let row = qi * width;
        let prev_row = (qi - 1) * width;
        for ti in qi..t_len {
            let idx = row + ti;
            if q_fold[qi] == t_fold[ti] {
                let base = char_match_score(q_chars[qi], &t_chars, ti);
                let prev_diag = prev_row + (ti - 1);

                let consec_score = if match_dp[prev_diag] > NEG_INF / 2 {
                    match_dp[prev_diag]
                        .saturating_add(base)
                        .saturating_add(SCORE_CONSECUTIVE)
                } else {
                    NEG_INF
                };

                let prev_best_score = best_dp[prev_diag];
                let gap_score = if prev_best_score > NEG_INF / 2 {
                    let prev_ti = best_pos[prev_diag];
                    let gap = (ti - prev_ti).saturating_sub(1) as i32;
                    let gap_penalty = if gap == 0 {
                        0
                    } else {
                        PENALTY_GAP_START.saturating_add(PENALTY_GAP_EXTEND.saturating_mul(gap - 1))
                    };
                    prev_best_score
                        .saturating_add(base)
                        .saturating_add(gap_penalty)
                } else {
                    NEG_INF
                };

                if consec_score >= gap_score {
                    match_dp[idx] = consec_score;
                    prev_consecutive[idx] = true;
                } else {
                    match_dp[idx] = gap_score;
                    prev_consecutive[idx] = false;
                }
            }

            if ti == qi {
                best_dp[idx] = match_dp[idx];
                best_pos[idx] = ti;
            } else if match_dp[idx] >= best_dp[idx - 1] {
                best_dp[idx] = match_dp[idx];
                best_pos[idx] = ti;
            } else {
                best_dp[idx] = best_dp[idx - 1];
                best_pos[idx] = best_pos[idx - 1];
            }
        }
    }

    let last = (q_len - 1) * width + (t_len - 1);
    let mut score = best_dp[last];
    if score <= NEG_INF / 2 {
        return None;
    }

    // Reconstruct optimal match indices.
    let mut indices = vec![0usize; q_len];
    let mut ti = best_pos[last];
    for qi in (0..q_len).rev() {
        indices[qi] = ti;
        if qi > 0 {
            let idx = qi * width + ti;
            if prev_consecutive[idx] {
                ti -= 1;
            } else {
                ti = best_pos[(qi - 1) * width + (ti - 1)];
            }
        }
    }

    // Bonuses for exact prefix or full-string match.
    if q_fold.iter().zip(t_fold.iter()).all(|(a, b)| a == b) {
        score = score.saturating_add(SCORE_EXACT_PREFIX);
        if q_len == t_len {
            score = score.saturating_add(SCORE_EXACT_MATCH);
        }
    }

    // Mild length preference so shorter tighter matches beat very long targets.
    let extra = t_len.saturating_sub(q_len) as i32;
    score = score.saturating_sub(extra.min(20));

    Some(FuzzyMatch { score, indices })
}

fn greedy_fuzzy_match(q_chars: &[char], t_chars: &[char]) -> Option<FuzzyMatch> {
    let mut indices = Vec::with_capacity(q_chars.len());
    let mut score = 0i32;
    let mut prev_match: Option<usize> = None;
    let mut ti = 0usize;

    for &qch in q_chars {
        let q_low = qch.to_ascii_lowercase();
        let mut found = None;
        while ti < t_chars.len() {
            if t_chars[ti].to_ascii_lowercase() == q_low {
                found = Some(ti);
                ti += 1;
                break;
            }
            ti += 1;
        }
        let pos = found?;
        score = score.saturating_add(char_match_score(qch, t_chars, pos));
        if let Some(prev) = prev_match {
            if pos == prev + 1 {
                score = score.saturating_add(SCORE_CONSECUTIVE);
            } else {
                let gap = (pos - prev - 1) as i32;
                score = score.saturating_add(
                    PENALTY_GAP_START.saturating_add(PENALTY_GAP_EXTEND.saturating_mul(gap - 1)),
                );
            }
        } else {
            let leading = (PENALTY_LEADING.saturating_mul(pos as i32)).max(PENALTY_LEADING_CAP);
            score = score.saturating_add(leading);
        }
        prev_match = Some(pos);
        indices.push(pos);
    }

    Some(FuzzyMatch { score, indices })
}

/// Parsed quick-open query split into an optional scope filter and search terms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedQuery {
    /// Optional category filter extracted from a leading prefix (`@`, `#`, `>`, `$`).
    pub kind_filter: Option<QuickOpenKind>,
    /// Trimmed fuzzy query string after removing any leading scope prefix.
    pub terms: String,
}

impl ParsedQuery {
    /// Parses a raw palette input string.
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        let trimmed = raw.trim_start();
        let mut chars = trimmed.chars();
        if let Some(first) = chars.next()
            && let Some(kind) = QuickOpenKind::from_prefix(first)
        {
            return Self {
                kind_filter: Some(kind),
                terms: chars.as_str().trim().to_owned(),
            };
        }
        Self {
            kind_filter: None,
            terms: trimmed.trim_end().to_owned(),
        }
    }
}

/// A single ranked result returned by [`QuickOpenPalette::results`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickOpenMatch {
    /// Matched palette entry.
    pub item: QuickOpenItem,
    /// Total ranking score (higher is better).
    pub score: i32,
    /// Highlighted `char` indices in `item.label`.
    pub label_indices: Vec<usize>,
    /// Highlighted `char` indices in `item.detail`.
    pub detail_indices: Vec<usize>,
    /// Keyword alias that produced the match, if any.
    pub matched_keyword: Option<String>,
    /// Whether the entry received a recency boost.
    pub is_recent: bool,
}

const DEFAULT_MAX_RESULTS: usize = 50;
const DEFAULT_MAX_RECENT: usize = 16;
const RECENT_BOOST_BASE: i32 = 40;
const DETAIL_SCORE_OFFSET: i32 = -20;
const KEYWORD_SCORE_OFFSET: i32 = -15;

/// Stateful view-model for a `Ctrl+P` quick-open command palette.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickOpenPalette {
    items: Vec<QuickOpenItem>,
    recent_ids: VecDeque<String>,
    is_open: bool,
    query: String,
    selected_index: usize,
    max_results: usize,
    max_recent: usize,
    results: Vec<QuickOpenMatch>,
}

impl Default for QuickOpenPalette {
    fn default() -> Self {
        Self::new()
    }
}

impl QuickOpenPalette {
    /// Creates an empty palette with default result and recency limits.
    #[must_use]
    pub fn new() -> Self {
        Self::with_limits(DEFAULT_MAX_RESULTS, DEFAULT_MAX_RECENT)
    }

    /// Creates an empty palette with custom limits for visible results and MRU history.
    #[must_use]
    pub fn with_limits(max_results: usize, max_recent: usize) -> Self {
        Self {
            items: Vec::new(),
            recent_ids: VecDeque::new(),
            is_open: false,
            query: String::new(),
            selected_index: 0,
            max_results: max_results.max(1),
            max_recent,
            results: Vec::new(),
        }
    }

    /// Opens the palette and recomputes results for the current query.
    pub fn open(&mut self) {
        self.is_open = true;
        self.recompute();
    }

    /// Opens the palette pre-filtered to a specific [`QuickOpenKind`].
    pub fn open_with_prefix(&mut self, kind: QuickOpenKind) {
        self.is_open = true;
        self.query = kind.prefix().to_string();
        self.selected_index = 0;
        self.recompute();
    }

    /// Opens the palette with an explicit initial query string.
    pub fn open_with_query(&mut self, query: impl Into<String>) {
        self.is_open = true;
        self.query = query.into();
        self.selected_index = 0;
        self.recompute();
    }

    /// Closes the palette.
    pub fn close(&mut self) {
        self.is_open = false;
    }

    /// Toggles the palette open/closed state.
    pub fn toggle(&mut self) {
        if self.is_open {
            self.close();
        } else {
            self.open();
        }
    }

    /// Returns whether the palette is currently open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.is_open
    }

    /// Returns the raw query text.
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Updates the query text and recomputes ranked results.
    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.selected_index = 0;
        self.recompute();
    }

    /// Returns the active scope filter parsed from the current query.
    #[must_use]
    pub fn active_filter(&self) -> Option<QuickOpenKind> {
        ParsedQuery::parse(&self.query).kind_filter
    }

    /// Returns the current ranked search results.
    #[must_use]
    pub fn results(&self) -> &[QuickOpenMatch] {
        &self.results
    }

    /// Returns the currently highlighted result index.
    #[must_use]
    pub const fn selected_index(&self) -> usize {
        self.selected_index
    }

    /// Returns the currently highlighted item, if any.
    #[must_use]
    pub fn selected_item(&self) -> Option<&QuickOpenItem> {
        self.results.get(self.selected_index).map(|m| &m.item)
    }

    /// Sets the selected result index, clamped to the current result range.
    pub fn set_selected_index(&mut self, index: usize) {
        if self.results.is_empty() {
            self.selected_index = 0;
        } else {
            self.selected_index = index.min(self.results.len() - 1);
        }
    }

    /// Moves selection by `delta`, wrapping smoothly around the result list.
    pub fn move_selection(&mut self, delta: isize) {
        let len = self.results.len();
        if len == 0 {
            self.selected_index = 0;
            return;
        }
        let len_i = len as isize;
        let next = (self.selected_index as isize + delta).rem_euclid(len_i);
        self.selected_index = next as usize;
    }

    /// Moves selection to the next result (wrapping to the top).
    pub fn select_next(&mut self) {
        self.move_selection(1);
    }

    /// Moves selection to the previous result (wrapping to the bottom).
    pub fn select_prev(&mut self) {
        self.move_selection(-1);
    }

    /// Confirms the currently selected item, records it as recent, and closes the palette.
    pub fn confirm(&mut self) -> Option<QuickOpenItem> {
        let item = self.results.get(self.selected_index).map(|m| m.item.clone())?;
        self.record_recent(&item.id);
        self.close();
        Some(item)
    }

    /// Records an item ID at the front of the MRU recency list.
    pub fn record_recent(&mut self, id: &str) {
        if self.max_recent == 0 {
            return;
        }
        self.recent_ids.retain(|existing| existing != id);
        self.recent_ids.push_front(id.to_owned());
        while self.recent_ids.len() > self.max_recent {
            self.recent_ids.pop_back();
        }
    }

    /// Returns recent item IDs ordered from newest to oldest.
    #[must_use]
    pub fn recent_ids(&self) -> Vec<&str> {
        self.recent_ids.iter().map(String::as_str).collect()
    }

    /// Replaces the entire index with `items` and refreshes results.
    pub fn replace_items(&mut self, items: Vec<QuickOpenItem>) {
        self.items = items;
        self.recompute();
    }

    /// Adds a single item to the index and refreshes results.
    pub fn add_item(&mut self, item: QuickOpenItem) {
        self.items.push(item);
        self.recompute();
    }

    /// Removes the first item matching `id` and refreshes results.
    pub fn remove_item(&mut self, id: &str) -> bool {
        if let Some(pos) = self.items.iter().position(|item| item.id == id) {
            self.items.remove(pos);
            self.recompute();
            true
        } else {
            false
        }
    }

    /// Replaces only items of a specific [`QuickOpenKind`], leaving other categories intact.
    pub fn replace_kind(&mut self, kind: QuickOpenKind, mut new_items: Vec<QuickOpenItem>) {
        self.items.retain(|item| item.kind != kind);
        self.items.append(&mut new_items);
        self.recompute();
    }

    /// Clears all indexed items and results.
    pub fn clear(&mut self) {
        self.items.clear();
        self.results.clear();
        self.selected_index = 0;
    }

    /// Returns the total number of indexed items.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns whether the index contains no items.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn recent_rank(&self, id: &str) -> Option<usize> {
        self.recent_ids.iter().position(|r| r == id)
    }

    /// Recomputes and sorts [`Self::results`] for the current query and recency list.
    pub fn recompute(&mut self) {
        let parsed = ParsedQuery::parse(&self.query);
        let mut matches = Vec::new();

        for item in &self.items {
            if let Some(filter) = parsed.kind_filter
                && item.kind != filter
            {
                continue;
            }

            let recency_rank = self.recent_rank(&item.id);
            let is_recent = recency_rank.is_some();
            let recent_boost = recency_rank
                .map(|rank| (RECENT_BOOST_BASE - (rank as i32 * 2)).max(4))
                .unwrap_or(0);

            if parsed.terms.is_empty() {
                let score = recent_boost
                    .saturating_add(item.base_priority)
                    .saturating_add(item.kind.default_priority_boost());
                matches.push(QuickOpenMatch {
                    item: item.clone(),
                    score,
                    label_indices: Vec::new(),
                    detail_indices: Vec::new(),
                    matched_keyword: None,
                    is_recent,
                });
                continue;
            }

            let label_hit = fuzzy_match(&parsed.terms, &item.label);
            let detail_hit = fuzzy_match(&parsed.terms, &item.detail);
            let keyword_hit = item
                .keywords
                .iter()
                .filter_map(|kw| fuzzy_match(&parsed.terms, kw).map(|m| (kw, m)))
                .max_by_key(|(_, m)| m.score);

            let best_label_score = label_hit.as_ref().map(|m| m.score);
            let best_detail_score = detail_hit
                .as_ref()
                .map(|m| m.score.saturating_add(DETAIL_SCORE_OFFSET));
            let best_keyword_score = keyword_hit
                .as_ref()
                .map(|(_, m)| m.score.saturating_add(KEYWORD_SCORE_OFFSET));

            let best_raw = [best_label_score, best_detail_score, best_keyword_score]
                .into_iter()
                .flatten()
                .max();

            let Some(raw_score) = best_raw else {
                continue;
            };

            let matched_keyword = if best_keyword_score == Some(raw_score)
                && best_label_score != Some(raw_score)
                && best_detail_score != Some(raw_score)
            {
                keyword_hit.map(|(kw, _)| kw.clone())
            } else {
                None
            };

            let total_score = raw_score
                .saturating_add(recent_boost)
                .saturating_add(item.base_priority)
                .saturating_add(item.kind.default_priority_boost());

            matches.push(QuickOpenMatch {
                item: item.clone(),
                score: total_score,
                label_indices: label_hit.map(|m| m.indices).unwrap_or_default(),
                detail_indices: detail_hit.map(|m| m.indices).unwrap_or_default(),
                matched_keyword,
                is_recent,
            });
        }

        matches.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| b.is_recent.cmp(&a.is_recent))
                .then_with(|| b.item.base_priority.cmp(&a.item.base_priority))
                .then_with(|| a.item.label.len().cmp(&b.item.label.len()))
                .then_with(|| a.item.label.cmp(&b.item.label))
                .then_with(|| a.item.id.cmp(&b.item.id))
        });

        matches.truncate(self.max_results);
        self.results = matches;

        if self.results.is_empty() {
            self.selected_index = 0;
        } else {
            self.selected_index = self.selected_index.min(self.results.len() - 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_palette() -> QuickOpenPalette {
        let mut p = QuickOpenPalette::new();
        p.replace_items(vec![
            QuickOpenItem::entity("entity:1", "Player")
                .with_detail("Scene/Actors/Player")
                .with_keywords(["hero", "avatar"]),
            QuickOpenItem::entity("entity:2", "MainCamera")
                .with_detail("Scene/Cameras/MainCamera"),
            QuickOpenItem::entity("entity:3", "EnemySpawner")
                .with_detail("Scene/Gameplay/EnemySpawner"),
            QuickOpenItem::asset("asset:1", "hero_diffuse.png")
                .with_detail("textures/characters/hero_diffuse.png"),
            QuickOpenItem::asset("asset:2", "main_menu.scene")
                .with_detail("scenes/main_menu.scene"),
            QuickOpenItem::command("cmd:save", "Save Scene")
                .with_detail("File")
                .with_shortcut("Ctrl+S")
                .with_keywords(["write", "disk"]),
            QuickOpenItem::command("cmd:play", "Play Simulation")
                .with_detail("Editor")
                .with_shortcut("F5"),
            QuickOpenItem::command("cmd:file_search", "Find in Files")
                .with_detail("Edit")
                .with_shortcut("Ctrl+Shift+F"),
            QuickOpenItem::component("comp:rigidbody", "RigidBody")
                .with_detail("Physics"),
            QuickOpenItem::component("comp:transform", "Transform")
                .with_detail("Core"),
        ]);
        p
    }

    #[test]
    fn fuzzy_match_empty_query_matches_with_zero() {
        let m = fuzzy_match("", "Player").expect("empty query should match");
        assert_eq!(m.score, 0);
        assert!(m.indices.is_empty());
    }

    #[test]
    fn fuzzy_match_non_subsequence_returns_none() {
        assert!(fuzzy_match("xyz", "Player").is_none());
        assert!(fuzzy_match("player_extra", "Player").is_none());
        assert!(fuzzy_match("a", "").is_none());
    }

    #[test]
    fn fuzzy_match_prefers_exact_and_prefix_over_scattered() {
        let exact = fuzzy_match("play", "play").expect("exact match");
        let prefix = fuzzy_match("play", "Player").expect("prefix match");
        let scattered = fuzzy_match("play", "point_light_array").expect("scattered match");

        assert!(exact.score > prefix.score);
        assert!(prefix.score > scattered.score);
        assert_eq!(exact.indices, vec![0, 1, 2, 3]);
    }

    #[test]
    fn fuzzy_match_prefers_word_boundaries_and_camel_case() {
        let m = fuzzy_match("mc", "MainCamera").expect("camel case match");
        assert_eq!(m.indices, vec![0, 4]);

        let m2 = fuzzy_match("fs", "file_save").expect("boundary match");
        assert_eq!(m2.indices, vec![0, 5]);
    }

    #[test]
    fn fuzzy_match_handles_unicode_char_indices() {
        let m = fuzzy_match("é", "Café").expect("unicode match");
        assert_eq!(m.indices, vec![3]);

        let segs = highlight_segments("Café", &m.indices);
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].text, "Caf");
        assert!(!segs[0].highlighted);
        assert_eq!(segs[1].text, "é");
        assert!(segs[1].highlighted);
    }

    #[test]
    fn highlight_segments_merges_contiguous_hits() {
        let segs = highlight_segments("Save Scene", &[0, 1, 5, 6]);
        assert_eq!(
            segs,
            vec![
                HighlightSegment {
                    text: "Sa".into(),
                    highlighted: true
                },
                HighlightSegment {
                    text: "ve ".into(),
                    highlighted: false
                },
                HighlightSegment {
                    text: "Sc".into(),
                    highlighted: true
                },
                HighlightSegment {
                    text: "ene".into(),
                    highlighted: false
                },
            ]
        );
    }

    #[test]
    fn highlight_segments_handles_empty_inputs() {
        assert!(highlight_segments("", &[0, 1]).is_empty());
        assert_eq!(
            highlight_segments("abc", &[]),
            vec![HighlightSegment {
                text: "abc".into(),
                highlighted: false
            }]
        );
    }

    #[test]
    fn parsed_query_extracts_all_scope_prefixes() {
        let cases = [
            ("@Player", Some(QuickOpenKind::Entity), "Player"),
            ("# hero.png", Some(QuickOpenKind::Asset), "hero.png"),
            (">Save", Some(QuickOpenKind::Command), "Save"),
            ("  $ Rigid", Some(QuickOpenKind::Component), "Rigid"),
            ("plain query", None, "plain query"),
        ];
        for (raw, expected_kind, expected_terms) in cases {
            let parsed = ParsedQuery::parse(raw);
            assert_eq!(parsed.kind_filter, expected_kind, "raw={raw}");
            assert_eq!(parsed.terms, expected_terms, "raw={raw}");
        }
    }

    #[test]
    fn palette_filters_by_prefix_and_ranks_matches() {
        let mut p = sample_palette();
        p.open_with_prefix(QuickOpenKind::Command);
        assert_eq!(p.active_filter(), Some(QuickOpenKind::Command));
        assert!(p.results().iter().all(|r| r.item.kind == QuickOpenKind::Command));

        p.set_query(">ss");
        assert_eq!(p.results()[0].item.id, "cmd:save");
        assert_eq!(p.results()[0].label_indices, vec![0, 5]);

        p.set_query("#hero");
        assert_eq!(p.results().len(), 1);
        assert_eq!(p.results()[0].item.id, "asset:1");

        p.set_query("$rb");
        assert_eq!(p.results().len(), 1);
        assert_eq!(p.results()[0].item.id, "comp:rigidbody");
    }

    #[test]
    fn palette_matches_keywords_and_records_matched_keyword() {
        let mut p = sample_palette();
        p.open_with_query("avatar");
        assert_eq!(p.results().len(), 1);
        assert_eq!(p.results()[0].item.id, "entity:1");
        assert_eq!(p.results()[0].matched_keyword.as_deref(), Some("avatar"));
    }

    #[test]
    fn palette_matches_detail_paths() {
        let mut p = sample_palette();
        p.open_with_query("textures/characters");
        assert_eq!(p.results().len(), 1);
        assert_eq!(p.results()[0].item.id, "asset:1");
        assert!(!p.results()[0].detail_indices.is_empty());
    }

    #[test]
    fn palette_navigation_wraps_and_confirm_tracks_recency() {
        let mut p = sample_palette();
        p.open_with_prefix(QuickOpenKind::Entity);
        assert_eq!(p.results().len(), 3);
        assert_eq!(p.selected_index(), 0);

        p.select_prev();
        assert_eq!(p.selected_index(), 2);
        p.select_next();
        assert_eq!(p.selected_index(), 0);

        p.move_selection(1);
        let picked = p.confirm().expect("should confirm selected entity");
        assert!(!p.is_open());
        assert_eq!(p.recent_ids(), vec![picked.id.as_str()]);

        // Reopening with empty query should put the recently picked entity first.
        p.open_with_prefix(QuickOpenKind::Entity);
        assert_eq!(p.results()[0].item.id, picked.id);
        assert!(p.results()[0].is_recent);
    }

    #[test]
    fn palette_recency_respects_max_limit() {
        let mut p = QuickOpenPalette::with_limits(10, 2);
        p.record_recent("a");
        p.record_recent("b");
        p.record_recent("c");
        assert_eq!(p.recent_ids(), vec!["c", "b"]);

        p.record_recent("b");
        assert_eq!(p.recent_ids(), vec!["b", "c"]);
    }

    #[test]
    fn palette_replace_kind_preserves_other_categories() {
        let mut p = sample_palette();
        let initial_len = p.len();
        p.replace_kind(
            QuickOpenKind::Entity,
            vec![QuickOpenItem::entity("entity:99", "Boss")],
        );
        assert_eq!(p.len(), initial_len - 2);

        p.open_with_prefix(QuickOpenKind::Entity);
        assert_eq!(p.results().len(), 1);
        assert_eq!(p.results()[0].item.label, "Boss");

        p.set_query(">");
        assert_eq!(p.results().len(), 3);
    }

    #[test]
    fn palette_remove_and_clear_update_results() {
        let mut p = sample_palette();
        p.open();
        assert!(p.remove_item("entity:1"));
        assert!(!p.remove_item("entity:does_not_exist"));

        p.clear();
        assert!(p.is_empty());
        assert!(p.results().is_empty());
        assert!(p.selected_item().is_none());
        p.select_next();
        assert_eq!(p.selected_index(), 0);
    }

    #[test]
    fn palette_max_results_truncates_output() {
        let mut p = QuickOpenPalette::with_limits(3, 4);
        p.replace_items(
            (0..20)
                .map(|i| QuickOpenItem::entity(format!("e:{i}"), format!("Entity{i}")))
                .collect(),
        );
        p.open();
        assert_eq!(p.results().len(), 3);
    }

    #[test]
    fn palette_roundtrips_through_serde_json() {
        let mut p = sample_palette();
        p.open_with_query(">save");
        let json = serde_json::to_string(&p).expect("serialize");
        let decoded: QuickOpenPalette = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded.query(), ">save");
        assert_eq!(decoded.results().len(), p.results().len());
        assert_eq!(decoded.results()[0].item.id, "cmd:save");
    }

    #[test]
    fn greedy_fallback_scores_large_targets() {
        let long_target = format!("{}marker_target", "x_".repeat(300));
        let m = fuzzy_match("mt", &long_target).expect("should match via fallback");
        assert_eq!(m.indices.len(), 2);
        assert!(m.indices[0] < m.indices[1]);
    }
}
