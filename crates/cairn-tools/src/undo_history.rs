//! Coalesced field-level undo/redo command history with merge windows,
//! label grouping, and a bounded byte memory budget.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Estimates the heap footprint of a [`serde_json::Value`] in bytes.
fn estimate_json_value_bytes(value: &Value) -> usize {
    match value {
        Value::Null | Value::Bool(_) => std::mem::size_of::<Value>(),
        Value::Number(n) => {
            std::mem::size_of::<Value>()
                + if n.is_i64() || n.is_u64() || n.is_f64() {
                    8
                } else {
                    16
                }
        }
        Value::String(s) => std::mem::size_of::<Value>().saturating_add(s.len()),
        Value::Array(items) => items.iter().fold(
            std::mem::size_of::<Value>().saturating_add(
                items
                    .capacity()
                    .saturating_mul(std::mem::size_of::<Value>()),
            ),
            |acc, item| acc.saturating_add(estimate_json_value_bytes(item)),
        ),
        Value::Object(map) => map.iter().fold(
            std::mem::size_of::<Value>().saturating_add(
                map.len()
                    .saturating_mul(std::mem::size_of::<(String, Value)>()),
            ),
            |acc, (k, v)| {
                acc.saturating_add(k.len())
                    .saturating_add(estimate_json_value_bytes(v))
            },
        ),
    }
}

/// A single reversible field-level mutation on an identified object/entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldChange {
    /// Stable identifier of the mutated object, entity, or asset.
    pub target_id: u64,
    /// Dot-delimited field path (for example `"transform.position.x"`).
    pub field: String,
    /// Value prior to the mutation (applied on undo).
    pub before: Value,
    /// Value after the mutation (applied on redo).
    pub after: Value,
}

impl FieldChange {
    /// Creates a new field change from JSON values.
    pub fn new(target_id: u64, field: impl Into<String>, before: Value, after: Value) -> Self {
        Self {
            target_id,
            field: field.into(),
            before,
            after,
        }
    }

    /// Creates a new field change by serializing typed `before` and `after` values.
    pub fn from_serializable<T: Serialize>(
        target_id: u64,
        field: impl Into<String>,
        before: &T,
        after: &T,
    ) -> Result<Self, serde_json::Error> {
        Ok(Self {
            target_id,
            field: field.into(),
            before: serde_json::to_value(before)?,
            after: serde_json::to_value(after)?,
        })
    }

    /// Returns `true` if `before` and `after` are equal (a no-op change).
    pub fn is_noop(&self) -> bool {
        self.before == self.after
    }

    /// Returns `true` if `other` targets the same `(target_id, field)`.
    pub fn same_field(&self, other: &Self) -> bool {
        self.target_id == other.target_id && self.field == other.field
    }

    /// Returns an inverted copy with `before` and `after` swapped.
    pub fn inverted(&self) -> Self {
        Self {
            target_id: self.target_id,
            field: self.field.clone(),
            before: self.after.clone(),
            after: self.before.clone(),
        }
    }

    /// Estimates the memory footprint of this change in bytes.
    pub fn estimated_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            .saturating_add(self.field.len())
            .saturating_add(estimate_json_value_bytes(&self.before))
            .saturating_add(estimate_json_value_bytes(&self.after))
    }
}

/// A grouped, possibly coalesced command entry stored on the undo/redo stacks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UndoEntry {
    /// Monotonically increasing identifier assigned when the entry is created.
    pub id: u64,
    /// Human-readable label shown in Edit → Undo / Redo menus.
    pub label: String,
    /// Net field-level changes belonging to this entry.
    pub changes: Vec<FieldChange>,
    /// Caller-provided timestamp (in milliseconds) used for merge-window checks.
    pub timestamp_ms: u64,
    /// Optional explicit key allowing distinct labels or multi-field edits to coalesce.
    pub merge_key: Option<String>,
    /// When `true`, subsequent commands cannot merge into this entry.
    pub sealed: bool,
    /// Cached byte footprint used for memory-budget accounting.
    pub byte_size: usize,
}

impl UndoEntry {
    fn compute_byte_size(label: &str, merge_key: Option<&str>, changes: &[FieldChange]) -> usize {
        let base = std::mem::size_of::<Self>()
            .saturating_add(label.len())
            .saturating_add(merge_key.map_or(0, str::len));
        changes
            .iter()
            .fold(base, |acc, c| acc.saturating_add(c.estimated_bytes()))
    }

    fn recompute_byte_size(&mut self) {
        self.byte_size =
            Self::compute_byte_size(&self.label, self.merge_key.as_deref(), &self.changes);
    }

    fn can_coalesce_with(
        &self,
        label: &str,
        merge_key: Option<&str>,
        changes: &[FieldChange],
        timestamp_ms: u64,
        merge_window_ms: u64,
    ) -> bool {
        if self.sealed {
            return false;
        }
        if timestamp_ms.saturating_sub(self.timestamp_ms) > merge_window_ms {
            return false;
        }
        if let (Some(existing_key), Some(incoming_key)) = (self.merge_key.as_deref(), merge_key) {
            return existing_key == incoming_key;
        }
        if self.label != label || self.changes.is_empty() || changes.is_empty() {
            return false;
        }
        // Without an explicit merge key, coalesce only when every incoming change
        // targets a field already present in the top entry.
        changes.iter().all(|incoming| {
            self.changes
                .iter()
                .any(|existing| existing.same_field(incoming))
        })
    }
}

/// Merges `incoming` changes into `target`, preserving the earliest `before`
/// value for each `(target_id, field)` and removing net no-ops.
fn merge_field_changes(target: &mut Vec<FieldChange>, incoming: Vec<FieldChange>) {
    for change in incoming {
        if let Some(pos) = target.iter().position(|c| c.same_field(&change)) {
            target[pos].after = change.after;
            if target[pos].is_noop() {
                target.remove(pos);
            }
        } else if !change.is_noop() {
            target.push(change);
        }
    }
}

/// Configuration for [`UndoHistory`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoHistoryConfig {
    /// Maximum combined memory budget (in bytes) across undo and redo stacks.
    pub max_bytes: usize,
    /// Maximum number of entries retained on the undo stack.
    pub max_entries: usize,
    /// Default merge window (in milliseconds) for coalescing consecutive edits.
    pub merge_window_ms: u64,
}

impl Default for UndoHistoryConfig {
    fn default() -> Self {
        Self {
            max_bytes: UndoHistory::DEFAULT_MAX_BYTES,
            max_entries: UndoHistory::DEFAULT_MAX_ENTRIES,
            merge_window_ms: UndoHistory::DEFAULT_MERGE_WINDOW_MS,
        }
    }
}

/// In-progress transaction created by [`UndoHistory::begin_group`].
#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingGroup {
    label: String,
    merge_key: Option<String>,
    timestamp_ms: u64,
    depth: usize,
    changes: Vec<FieldChange>,
}

/// Coalesced field-level undo/redo history with merge windows, label grouping,
/// dirty-state tracking, and a bounded byte memory budget.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndoHistory {
    undo_stack: VecDeque<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
    active_group: Option<PendingGroup>,
    config: UndoHistoryConfig,
    current_bytes: usize,
    next_id: u64,
    saved_entry_id: Option<u64>,
    evicted_count: u64,
}

impl UndoHistory {
    /// Default byte budget (16 MiB).
    pub const DEFAULT_MAX_BYTES: usize = 16 * 1024 * 1024;
    /// Default maximum number of undo entries.
    pub const DEFAULT_MAX_ENTRIES: usize = 512;
    /// Default coalescing merge window (400 ms).
    pub const DEFAULT_MERGE_WINDOW_MS: u64 = 400;

    /// Creates a new empty history using the provided configuration.
    pub fn new(config: UndoHistoryConfig) -> Self {
        Self {
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
            active_group: None,
            config,
            current_bytes: 0,
            next_id: 1,
            saved_entry_id: None,
            evicted_count: 0,
        }
    }

    /// Creates a new empty history with the specified byte budget and default limits.
    pub fn with_max_bytes(max_bytes: usize) -> Self {
        Self::new(UndoHistoryConfig {
            max_bytes,
            ..UndoHistoryConfig::default()
        })
    }

    /// Records a single field-level change with an optional merge key.
    ///
    /// Returns the entry ID if the change was recorded or coalesced into the top
    /// entry, or `None` if it was a no-op, queued inside an open group, or
    /// dropped because it exceeded the byte memory budget.
    pub fn record_change(
        &mut self,
        label: impl Into<String>,
        change: FieldChange,
        timestamp_ms: u64,
        merge_key: Option<String>,
    ) -> Option<u64> {
        self.record_changes(label, vec![change], timestamp_ms, merge_key)
    }

    /// Records one or more field-level changes as a single logical edit.
    ///
    /// If a group is currently open, changes are folded into the pending group
    /// and `None` is returned until the outermost [`Self::end_group`] commits it.
    pub fn record_changes(
        &mut self,
        label: impl Into<String>,
        changes: Vec<FieldChange>,
        timestamp_ms: u64,
        merge_key: Option<String>,
    ) -> Option<u64> {
        let mut net_changes = Vec::with_capacity(changes.len());
        merge_field_changes(&mut net_changes, changes);
        if net_changes.is_empty() {
            return None;
        }

        if let Some(group) = &mut self.active_group {
            merge_field_changes(&mut group.changes, net_changes);
            group.timestamp_ms = timestamp_ms;
            return None;
        }

        let label = label.into();
        self.push_or_coalesce(label, net_changes, timestamp_ms, merge_key, false)
    }

    /// Begins a named undo group (transaction).
    ///
    /// Nested calls increment the group depth and fold all recorded changes into
    /// the outermost group's label until matching [`Self::end_group`] calls finish.
    pub fn begin_group(&mut self, label: impl Into<String>, timestamp_ms: u64) {
        self.begin_group_with_key(label, None, timestamp_ms);
    }

    /// Begins a named undo group with an optional explicit merge key.
    pub fn begin_group_with_key(
        &mut self,
        label: impl Into<String>,
        merge_key: Option<String>,
        timestamp_ms: u64,
    ) {
        if let Some(group) = &mut self.active_group {
            group.depth = group.depth.saturating_add(1);
            group.timestamp_ms = timestamp_ms;
        } else {
            self.active_group = Some(PendingGroup {
                label: label.into(),
                merge_key,
                timestamp_ms,
                depth: 1,
                changes: Vec::new(),
            });
        }
    }

    /// Ends the current group level.
    ///
    /// When the outermost group closes, its net changes are committed as a single
    /// sealed [`UndoEntry`] and its ID is returned. Returns `None` if no group is
    /// active, if nested levels remain open, or if the group produced no net changes.
    pub fn end_group(&mut self) -> Option<u64> {
        let group = self.active_group.as_mut()?;
        if group.depth > 1 {
            group.depth -= 1;
            return None;
        }
        let group = self.active_group.take()?;
        if group.changes.is_empty() {
            return None;
        }
        self.push_or_coalesce(
            group.label,
            group.changes,
            group.timestamp_ms,
            group.merge_key,
            true,
        )
    }

    /// Cancels any open group and returns its accumulated net changes so the caller
    /// can revert them manually.
    pub fn cancel_group(&mut self) -> Vec<FieldChange> {
        self.active_group
            .take()
            .map_or_else(Vec::new, |g| g.changes)
    }

    /// Returns `true` if a group transaction is currently open.
    pub fn in_group(&self) -> bool {
        self.active_group.is_some()
    }

    /// Undoes the most recent entry, moving it to the redo stack and sealing it.
    ///
    /// The caller should apply each [`FieldChange::before`] value from the returned entry.
    pub fn undo(&mut self) -> Option<&UndoEntry> {
        let mut entry = self.undo_stack.pop_back()?;
        entry.sealed = true;
        self.redo_stack.push(entry);
        self.redo_stack.last()
    }

    /// Redoes the most recently undone entry, moving it back to the undo stack.
    ///
    /// The caller should apply each [`FieldChange::after`] value from the returned entry.
    pub fn redo(&mut self) -> Option<&UndoEntry> {
        let entry = self.redo_stack.pop()?;
        self.undo_stack.push_back(entry);
        self.undo_stack.back()
    }

    /// Prevents subsequent edits from coalescing into the current top undo entry.
    pub fn seal_top(&mut self) {
        if let Some(top) = self.undo_stack.back_mut() {
            top.sealed = true;
        }
    }

    /// Marks the current history head as clean/saved.
    pub fn mark_saved(&mut self) {
        self.saved_entry_id = self.undo_stack.back().map(|e| e.id);
    }

    /// Returns `true` if the current history head differs from the last saved marker.
    pub fn is_dirty(&self) -> bool {
        self.undo_stack.back().map(|e| e.id) != self.saved_entry_id
    }

    /// Returns `true` if there is at least one entry available to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Returns `true` if there is at least one entry available to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Returns the number of entries on the undo stack.
    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    /// Returns the number of entries on the redo stack.
    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    /// Returns the label of the next entry that would be undone.
    pub fn next_undo_label(&self) -> Option<&str> {
        self.undo_stack.back().map(|e| e.label.as_str())
    }

    /// Returns the label of the next entry that would be redone.
    pub fn next_redo_label(&self) -> Option<&str> {
        self.redo_stack.last().map(|e| e.label.as_str())
    }

    /// Returns undo entry labels ordered from most recent to oldest.
    pub fn undo_labels(&self) -> Vec<&str> {
        self.undo_stack
            .iter()
            .rev()
            .map(|e| e.label.as_str())
            .collect()
    }

    /// Returns redo entry labels ordered from next-to-redo to furthest.
    pub fn redo_labels(&self) -> Vec<&str> {
        self.redo_stack
            .iter()
            .rev()
            .map(|e| e.label.as_str())
            .collect()
    }

    /// Returns the combined estimated memory usage (in bytes) of undo and redo stacks.
    pub fn used_bytes(&self) -> usize {
        self.current_bytes
    }

    /// Returns the configured maximum memory budget in bytes.
    pub fn max_bytes(&self) -> usize {
        self.config.max_bytes
    }

    /// Updates the maximum memory budget and immediately evicts oldest entries if needed.
    pub fn set_max_bytes(&mut self, max_bytes: usize) {
        self.config.max_bytes = max_bytes;
        self.enforce_limits();
    }

    /// Returns the configured maximum undo stack entry count.
    pub fn max_entries(&self) -> usize {
        self.config.max_entries
    }

    /// Returns the configured coalescing merge window in milliseconds.
    pub fn merge_window_ms(&self) -> u64 {
        self.config.merge_window_ms
    }

    /// Updates the coalescing merge window in milliseconds.
    pub fn set_merge_window_ms(&mut self, window_ms: u64) {
        self.config.merge_window_ms = window_ms;
    }

    /// Returns the total number of entries evicted due to byte or depth limits.
    pub fn evicted_count(&self) -> u64 {
        self.evicted_count
    }

    /// Clears both undo and redo stacks, any active group, and resets memory accounting.
    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.active_group = None;
        self.current_bytes = 0;
        self.saved_entry_id = None;
    }

    fn clear_redo(&mut self) {
        for entry in self.redo_stack.drain(..) {
            self.current_bytes = self.current_bytes.saturating_sub(entry.byte_size);
        }
    }

    fn push_or_coalesce(
        &mut self,
        label: String,
        changes: Vec<FieldChange>,
        timestamp_ms: u64,
        merge_key: Option<String>,
        sealed: bool,
    ) -> Option<u64> {
        self.clear_redo();

        let can_merge = self.undo_stack.back().is_some_and(|top| {
            top.can_coalesce_with(
                &label,
                merge_key.as_deref(),
                &changes,
                timestamp_ms,
                self.config.merge_window_ms,
            )
        });

        if can_merge && let Some(top) = self.undo_stack.back_mut() {
            let old_bytes = top.byte_size;
            merge_field_changes(&mut top.changes, changes);
            if top.changes.is_empty() {
                let _ = self.undo_stack.pop_back();
                self.current_bytes = self.current_bytes.saturating_sub(old_bytes);
                return None;
            }
            top.timestamp_ms = timestamp_ms;
            top.sealed = sealed;
            top.recompute_byte_size();
            let new_bytes = top.byte_size;
            let id = top.id;
            self.current_bytes = self
                .current_bytes
                .saturating_sub(old_bytes)
                .saturating_add(new_bytes);
            self.enforce_limits();
            return self.undo_stack.back().filter(|e| e.id == id).map(|e| e.id);
        }

        if self.config.max_entries == 0 || self.config.max_bytes == 0 {
            return None;
        }

        let byte_size = UndoEntry::compute_byte_size(&label, merge_key.as_deref(), &changes);
        if byte_size > self.config.max_bytes {
            self.evicted_count = self.evicted_count.saturating_add(1);
            return None;
        }

        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);

        let entry = UndoEntry {
            id,
            label,
            changes,
            timestamp_ms,
            merge_key,
            sealed,
            byte_size,
        };
        self.current_bytes = self.current_bytes.saturating_add(entry.byte_size);
        self.undo_stack.push_back(entry);
        self.enforce_limits();
        Some(id)
    }

    fn enforce_limits(&mut self) {
        while self.undo_stack.len() > self.config.max_entries
            || self.current_bytes > self.config.max_bytes
        {
            if let Some(evicted) = self.undo_stack.pop_front() {
                self.current_bytes = self.current_bytes.saturating_sub(evicted.byte_size);
                self.evicted_count = self.evicted_count.saturating_add(1);
            } else {
                break;
            }
        }
        // If redo stack alone still violates a lowered max_bytes, drop oldest redo entries.
        while self.current_bytes > self.config.max_bytes && !self.redo_stack.is_empty() {
            let evicted = self.redo_stack.remove(0);
            self.current_bytes = self.current_bytes.saturating_sub(evicted.byte_size);
            self.evicted_count = self.evicted_count.saturating_add(1);
        }
    }
}

impl Default for UndoHistory {
    fn default() -> Self {
        Self::new(UndoHistoryConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fchange(target_id: u64, field: &str, before: Value, after: Value) -> FieldChange {
        FieldChange::new(target_id, field, before, after)
    }

    #[test]
    fn basic_record_undo_redo_and_labels() {
        let mut history = UndoHistory::default();
        assert!(!history.can_undo());
        assert!(!history.can_redo());
        assert!(!history.is_dirty());

        let id1 = history
            .record_change(
                "Move X",
                fchange(1, "pos.x", json!(0.0), json!(1.0)),
                100,
                None,
            )
            .unwrap();
        let id2 = history
            .record_change(
                "Move Y",
                fchange(1, "pos.y", json!(0.0), json!(2.0)),
                200,
                None,
            )
            .unwrap();

        assert_ne!(id1, id2);
        assert!(history.can_undo());
        assert!(!history.can_redo());
        assert!(history.is_dirty());
        assert_eq!(history.undo_labels(), vec!["Move Y", "Move X"]);

        let undone = history.undo().unwrap();
        assert_eq!(undone.id, id2);
        assert_eq!(undone.changes[0].before, json!(0.0));
        assert_eq!(undone.changes[0].after, json!(2.0));
        assert_eq!(history.next_redo_label(), Some("Move Y"));

        let redone = history.redo().unwrap();
        assert_eq!(redone.id, id2);
        assert_eq!(history.next_undo_label(), Some("Move Y"));
        assert!(!history.can_redo());
    }

    #[test]
    fn coalesces_within_merge_window_and_drops_net_noop() {
        let mut history = UndoHistory::new(UndoHistoryConfig {
            merge_window_ms: 500,
            ..UndoHistoryConfig::default()
        });

        let id1 = history
            .record_change(
                "Drag Intensity",
                fchange(7, "light.intensity", json!(1.0), json!(2.0)),
                1_000,
                None,
            )
            .unwrap();
        let id2 = history
            .record_change(
                "Drag Intensity",
                fchange(7, "light.intensity", json!(2.0), json!(5.0)),
                1_250,
                None,
            )
            .unwrap();
        assert_eq!(id1, id2);
        assert_eq!(history.undo_len(), 1);

        let entry = history.undo().unwrap();
        assert_eq!(entry.changes[0].before, json!(1.0));
        assert_eq!(entry.changes[0].after, json!(5.0));

        // Redo then drag back to the original value inside window -> becomes no-op and drops entry.
        history.redo();
        let after_seal = history.record_change(
            "Drag Intensity",
            fchange(7, "light.intensity", json!(5.0), json!(1.0)),
            1_400,
            None,
        );
        // Undo/redo sealed the entry, so this records as a new entry rather than dropping.
        assert!(after_seal.is_some());
        assert_eq!(history.undo_len(), 2);

        // Now verify net no-op coalescing on an unsealed entry.
        history.clear();
        history.record_change("Slide", fchange(2, "a", json!(10), json!(20)), 100, None);
        let dropped =
            history.record_change("Slide", fchange(2, "a", json!(20), json!(10)), 200, None);
        assert_eq!(dropped, None);
        assert_eq!(history.undo_len(), 0);
        assert_eq!(history.used_bytes(), 0);
    }

    #[test]
    fn merge_window_expiration_and_seal_prevent_coalescing() {
        let mut history = UndoHistory::new(UndoHistoryConfig {
            merge_window_ms: 100,
            ..UndoHistoryConfig::default()
        });

        let id1 = history
            .record_change("Move", fchange(1, "pos.x", json!(0), json!(1)), 100, None)
            .unwrap();
        // Outside window (250 - 100 = 150 > 100).
        let id2 = history
            .record_change("Move", fchange(1, "pos.x", json!(1), json!(2)), 250, None)
            .unwrap();
        assert_ne!(id1, id2);
        assert_eq!(history.undo_len(), 2);

        history.seal_top();
        let id3 = history
            .record_change("Move", fchange(1, "pos.x", json!(2), json!(3)), 260, None)
            .unwrap();
        assert_ne!(id2, id3);
        assert_eq!(history.undo_len(), 3);
    }

    #[test]
    fn explicit_merge_key_coalesces_multi_field_edits() {
        let mut history = UndoHistory::default();
        let key = Some("gizmo-drag-42".to_string());

        let id1 = history
            .record_change(
                "Move X",
                fchange(42, "pos.x", json!(0), json!(1)),
                10,
                key.clone(),
            )
            .unwrap();
        let id2 = history
            .record_change(
                "Move Y",
                fchange(42, "pos.y", json!(0), json!(2)),
                50,
                key.clone(),
            )
            .unwrap();
        let id3 = history
            .record_change("Move X", fchange(42, "pos.x", json!(1), json!(9)), 90, key)
            .unwrap();

        assert_eq!(id1, id2);
        assert_eq!(id2, id3);
        assert_eq!(history.undo_len(), 1);

        let entry = history.undo().unwrap();
        assert_eq!(entry.changes.len(), 2);
        assert_eq!(entry.changes[0].after, json!(9));
        assert_eq!(entry.changes[1].after, json!(2));
    }

    #[test]
    fn label_grouping_and_nested_groups() {
        let mut history = UndoHistory::default();

        history.begin_group("Paste Entities", 100);
        assert!(history.in_group());
        assert_eq!(
            history.record_change("Set X", fchange(1, "pos.x", json!(0), json!(1)), 101, None),
            None
        );

        history.begin_group("Inner", 102);
        history.record_change("Set X", fchange(1, "pos.x", json!(1), json!(4)), 103, None);
        history.record_change("Set Y", fchange(1, "pos.y", json!(0), json!(8)), 104, None);
        assert_eq!(history.end_group(), None);
        assert!(history.in_group());

        let group_id = history.end_group().unwrap();
        assert!(!history.in_group());
        assert_eq!(history.undo_len(), 1);
        assert_eq!(history.next_undo_label(), Some("Paste Entities"));

        let undone = history.undo().unwrap();
        assert_eq!(undone.id, group_id);
        assert_eq!(undone.changes.len(), 2);
        assert_eq!(undone.changes[0].before, json!(0));
        assert_eq!(undone.changes[0].after, json!(4));
        assert_eq!(undone.changes[1].before, json!(0));
        assert_eq!(undone.changes[1].after, json!(8));
    }

    #[test]
    fn cancel_group_returns_accumulated_changes_without_recording() {
        let mut history = UndoHistory::default();
        history.begin_group("Abortable", 10);
        history.record_change("A", fchange(5, "hp", json!(100), json!(50)), 11, None);
        history.record_change("B", fchange(5, "hp", json!(50), json!(20)), 12, None);

        let pending = history.cancel_group();
        assert!(!history.in_group());
        assert_eq!(history.undo_len(), 0);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].before, json!(100));
        assert_eq!(pending[0].after, json!(20));
    }

    #[test]
    fn bounded_byte_budget_evicts_oldest_and_rejects_oversized() {
        let sample = fchange(1, "name", json!(""), json!("a".repeat(256)));
        let one_entry_est = UndoEntry::compute_byte_size("Rename", None, &[sample]);
        let budget = one_entry_est * 2 + 32;

        let mut history = UndoHistory::with_max_bytes(budget);
        history.record_change(
            "Rename",
            fchange(1, "name", json!(""), json!("a".repeat(256))),
            10,
            None,
        );
        history.seal_top();
        history.record_change(
            "Rename",
            fchange(2, "name", json!(""), json!("b".repeat(256))),
            20,
            None,
        );
        history.seal_top();
        history.record_change(
            "Rename",
            fchange(3, "name", json!(""), json!("c".repeat(256))),
            30,
            None,
        );

        assert_eq!(history.undo_len(), 2);
        assert!(history.used_bytes() <= budget);
        assert!(history.evicted_count() >= 1);

        // Oversized single entry is rejected without breaking the byte budget invariant.
        let huge = history.record_change(
            "Huge",
            fchange(9, "blob", json!(""), json!("z".repeat(budget + 100))),
            40,
            None,
        );
        assert_eq!(huge, None);
        assert!(history.used_bytes() <= budget);
    }

    #[test]
    fn new_edit_clears_redo_stack_and_tracks_dirty_flag() {
        let mut history = UndoHistory::default();
        history.record_change("A", fchange(1, "a", json!(0), json!(1)), 10, None);
        history.mark_saved();
        assert!(!history.is_dirty());

        history.record_change("B", fchange(1, "b", json!(0), json!(1)), 20, None);
        assert!(history.is_dirty());

        history.undo();
        assert!(!history.is_dirty());
        assert!(history.can_redo());

        history.record_change("C", fchange(1, "c", json!(0), json!(1)), 30, None);
        assert!(!history.can_redo());
        assert!(history.is_dirty());
    }

    #[test]
    fn set_max_bytes_evicts_both_undo_and_redo() {
        let mut history = UndoHistory::default();
        history.record_change(
            "A",
            fchange(1, "x", json!(""), json!("a".repeat(200))),
            10,
            None,
        );
        history.record_change(
            "B",
            fchange(2, "y", json!(""), json!("b".repeat(200))),
            20,
            None,
        );
        history.undo();
        assert_eq!(history.undo_len(), 1);
        assert_eq!(history.redo_len(), 1);

        history.set_max_bytes(64);
        assert_eq!(history.undo_len(), 0);
        assert_eq!(history.redo_len(), 0);
        assert_eq!(history.used_bytes(), 0);
    }

    #[test]
    fn serde_roundtrip_preserves_history_state() {
        let mut history = UndoHistory::default();
        history.record_change(
            "Move",
            fchange(1, "pos.x", json!(0.0), json!(3.5)),
            100,
            None,
        );
        history.mark_saved();
        history.record_change(
            "Scale",
            fchange(1, "scale", json!(1.0), json!(2.0)),
            200,
            None,
        );
        history.undo();

        let serialized = serde_json::to_string(&history).unwrap();
        let restored: UndoHistory = serde_json::from_str(&serialized).unwrap();
        assert_eq!(restored.undo_len(), 1);
        assert_eq!(restored.redo_len(), 1);
        assert_eq!(restored.used_bytes(), history.used_bytes());
        assert_eq!(restored.next_undo_label(), Some("Move"));
        assert_eq!(restored.next_redo_label(), Some("Scale"));
        assert!(!restored.is_dirty());
    }
}
