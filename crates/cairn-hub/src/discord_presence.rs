//! Discord Rich Presence payload formatting and state management for Cairn Hub.
//!
//! This module builds Discord IPC `SET_ACTIVITY` JSON payloads without opening
//! network or IPC sockets, making it safe to use on all platforms and easy to test.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

/// Default Discord Rich Presence asset key for the Cairn Engine logo.
pub const DEFAULT_LARGE_IMAGE_KEY: &str = "cairn_logo";

/// Default hover tooltip text for the Cairn Engine logo asset.
pub const DEFAULT_LARGE_IMAGE_TEXT: &str = "Cairn Engine";

/// Maximum length allowed by Discord for `details`, `state`, and asset text fields.
pub const MAX_ACTIVITY_FIELD_LEN: usize = 128;

/// Snapshot of editor/hub state displayed in Discord Rich Presence.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PresenceState {
    /// Active project name (empty when browsing the Hub).
    pub project_name: String,
    /// Currently open scene name, if any.
    #[serde(default)]
    pub scene_name: Option<String>,
    /// Number of entities in the active scene, if known.
    #[serde(default)]
    pub entity_count: Option<usize>,
    /// Elapsed session duration in seconds.
    #[serde(default)]
    pub elapsed_seconds: u64,
}

impl PresenceState {
    /// Creates a new [`PresenceState`] for the given project name.
    pub fn new(project_name: impl Into<String>) -> Self {
        Self {
            project_name: project_name.into(),
            scene_name: None,
            entity_count: None,
            elapsed_seconds: 0,
        }
    }

    /// Sets the active scene name.
    pub fn with_scene(mut self, scene_name: impl Into<String>) -> Self {
        let name = scene_name.into();
        self.scene_name = if name.trim().is_empty() {
            None
        } else {
            Some(name)
        };
        self
    }

    /// Sets the entity count for the active scene.
    pub fn with_entity_count(mut self, entity_count: usize) -> Self {
        self.entity_count = Some(entity_count);
        self
    }

    /// Sets the elapsed session duration in seconds.
    pub fn with_elapsed_seconds(mut self, elapsed_seconds: u64) -> Self {
        self.elapsed_seconds = elapsed_seconds;
        self
    }

    /// Formats the primary `details` line (project name or Hub idle state).
    pub fn format_details(&self) -> String {
        let raw = if self.project_name.trim().is_empty() {
            "Browsing Cairn Hub".to_string()
        } else {
            format!("Editing {}", self.project_name.trim())
        };
        truncate_field(&raw, MAX_ACTIVITY_FIELD_LEN)
    }

    /// Formats the secondary `state` line (scene name and/or entity count).
    pub fn format_state(&self) -> String {
        let scene = self
            .scene_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let entities_label = self.entity_count.map(|count| {
            if count == 1 {
                "1 entity".to_string()
            } else {
                format!("{count} entities")
            }
        });

        let raw = match (scene, entities_label) {
            (Some(scene_name), Some(entities)) => format!("Scene: {scene_name} ({entities})"),
            (Some(scene_name), None) => format!("Scene: {scene_name}"),
            (None, Some(entities)) => entities,
            (None, None) => {
                if self.project_name.trim().is_empty() {
                    "Idle".to_string()
                } else {
                    "No scene open".to_string()
                }
            }
        };

        truncate_field(&raw, MAX_ACTIVITY_FIELD_LEN)
    }

    /// Formats [`Self::elapsed_seconds`] as `M:SS` or `H:MM:SS`.
    pub fn format_elapsed(&self) -> String {
        let hours = self.elapsed_seconds / 3600;
        let minutes = (self.elapsed_seconds % 3600) / 60;
        let seconds = self.elapsed_seconds % 60;

        if hours > 0 {
            format!("{hours}:{minutes:02}:{seconds:02}")
        } else {
            format!("{minutes}:{seconds:02}")
        }
    }
}

/// Manages Discord Rich Presence configuration, state, and JSON payload formatting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscordPresence {
    app_id: String,
    enabled: bool,
    large_image_key: String,
    large_image_text: String,
    current_state: Option<PresenceState>,
}

impl DiscordPresence {
    /// Creates a new enabled [`DiscordPresence`] formatter for the given Discord application ID.
    pub fn new(app_id: impl Into<String>) -> Self {
        Self {
            app_id: app_id.into(),
            enabled: true,
            large_image_key: DEFAULT_LARGE_IMAGE_KEY.to_string(),
            large_image_text: DEFAULT_LARGE_IMAGE_TEXT.to_string(),
            current_state: None,
        }
    }

    /// Overrides the large asset key and hover text used in activity payloads.
    pub fn with_assets(
        mut self,
        large_image_key: impl Into<String>,
        large_image_text: impl Into<String>,
    ) -> Self {
        self.large_image_key = large_image_key.into();
        self.large_image_text = truncate_field(&large_image_text.into(), MAX_ACTIVITY_FIELD_LEN);
        self
    }

    /// Returns the configured Discord application ID.
    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    /// Returns whether Rich Presence updates are currently enabled.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Enables or disables Rich Presence updates.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Returns the most recently recorded [`PresenceState`], if any.
    pub fn current_state(&self) -> Option<&PresenceState> {
        self.current_state.as_ref()
    }

    /// Stores a new [`PresenceState`] snapshot.
    pub fn update(&mut self, state: PresenceState) {
        self.current_state = Some(state);
    }

    /// Clears the current [`PresenceState`] snapshot.
    pub fn clear(&mut self) {
        self.current_state = None;
    }

    /// Builds the Discord Rich Presence `activity` object as a [`serde_json::Value`]
    /// using an explicit Unix timestamp (`now_unix_secs`) for deterministic output.
    pub fn build_activity_value(&self, state: &PresenceState, now_unix_secs: u64) -> Value {
        let start_timestamp = now_unix_secs.saturating_sub(state.elapsed_seconds);

        json!({
            "details": state.format_details(),
            "state": state.format_state(),
            "timestamps": {
                "start": start_timestamp
            },
            "assets": {
                "large_image": self.large_image_key,
                "large_text": self.large_image_text
            }
        })
    }

    /// Formats the Discord Rich Presence `activity` JSON using the current system clock.
    pub fn build_activity_json(&self, state: &PresenceState) -> String {
        self.build_activity_json_at(state, current_unix_seconds())
    }

    /// Formats the Discord Rich Presence `activity` JSON using an explicit Unix timestamp.
    pub fn build_activity_json_at(&self, state: &PresenceState, now_unix_secs: u64) -> String {
        let value = self.build_activity_value(state, now_unix_secs);
        serde_json::to_string(&value).unwrap_or_else(|_| "{}".to_string())
    }

    /// Builds a full Discord IPC `SET_ACTIVITY` command envelope as a [`serde_json::Value`].
    pub fn build_ipc_payload(
        &self,
        state: &PresenceState,
        pid: u32,
        nonce: &str,
        now_unix_secs: u64,
    ) -> Value {
        let activity = self.build_activity_value(state, now_unix_secs);

        json!({
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": pid,
                "activity": activity
            },
            "nonce": nonce
        })
    }

    /// Formats a full Discord IPC `SET_ACTIVITY` command envelope as JSON.
    pub fn build_ipc_json(
        &self,
        state: &PresenceState,
        pid: u32,
        nonce: &str,
        now_unix_secs: u64,
    ) -> String {
        let value = self.build_ipc_payload(state, pid, nonce, now_unix_secs);
        serde_json::to_string(&value).unwrap_or_else(|_| "{}".to_string())
    }
}

fn current_unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn truncate_field(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() && max_chars >= 3 {
        let mut truncated: String = value.chars().take(max_chars - 3).collect();
        truncated.push_str("...");
        truncated
    } else {
        collected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_json_includes_project_scene_entities_and_elapsed() {
        let presence = DiscordPresence::new("123456789012345678");
        let state = PresenceState::new("CairnDemo")
            .with_scene("level_01.scene")
            .with_entity_count(42)
            .with_elapsed_seconds(300);

        let now = 1_700_000_500;
        let json_str = presence.build_activity_json_at(&state, now);
        let parsed: Value = serde_json::from_str(&json_str).expect("valid JSON");

        assert_eq!(parsed["details"], "Editing CairnDemo");
        assert_eq!(parsed["state"], "Scene: level_01.scene (42 entities)");
        assert_eq!(parsed["timestamps"]["start"], now - 300);
        assert_eq!(parsed["assets"]["large_image"], DEFAULT_LARGE_IMAGE_KEY);
        assert_eq!(parsed["assets"]["large_text"], DEFAULT_LARGE_IMAGE_TEXT);
    }

    #[test]
    fn activity_json_uses_current_clock() {
        let presence = DiscordPresence::new("app-id");
        let state = PresenceState::new("MyGame").with_elapsed_seconds(60);

        let before = current_unix_seconds();
        let json_str = presence.build_activity_json(&state);
        let after = current_unix_seconds();

        let parsed: Value = serde_json::from_str(&json_str).expect("valid JSON");
        let start = parsed["timestamps"]["start"].as_u64().expect("start u64");

        assert!(start >= before.saturating_sub(60));
        assert!(start <= after.saturating_sub(60));
    }

    #[test]
    fn singular_entity_count_and_missing_scene() {
        let state = PresenceState::new("Sandbox").with_entity_count(1);
        assert_eq!(state.format_details(), "Editing Sandbox");
        assert_eq!(state.format_state(), "1 entity");

        let no_scene = PresenceState::new("Sandbox");
        assert_eq!(no_scene.format_state(), "No scene open");
    }

    #[test]
    fn hub_idle_state_formatting() {
        let state = PresenceState::default();
        assert_eq!(state.format_details(), "Browsing Cairn Hub");
        assert_eq!(state.format_state(), "Idle");
    }

    #[test]
    fn elapsed_formatting_handles_minutes_and_hours() {
        assert_eq!(
            PresenceState::default()
                .with_elapsed_seconds(5)
                .format_elapsed(),
            "0:05"
        );
        assert_eq!(
            PresenceState::default()
                .with_elapsed_seconds(754)
                .format_elapsed(),
            "12:34"
        );
        assert_eq!(
            PresenceState::default()
                .with_elapsed_seconds(3723)
                .format_elapsed(),
            "1:02:03"
        );
    }

    #[test]
    fn elapsed_underflow_saturates_to_zero() {
        let presence = DiscordPresence::new("app-id");
        let state = PresenceState::new("Test").with_elapsed_seconds(9999);
        let value = presence.build_activity_value(&state, 100);
        assert_eq!(value["timestamps"]["start"], 0);
    }

    #[test]
    fn truncates_long_fields_on_utf8_boundaries() {
        let long_name = "é".repeat(200);
        let state = PresenceState::new(long_name.clone()).with_scene(long_name);

        let details = state.format_details();
        let secondary = state.format_state();

        assert_eq!(details.chars().count(), MAX_ACTIVITY_FIELD_LEN);
        assert!(details.ends_with("..."));
        assert_eq!(secondary.chars().count(), MAX_ACTIVITY_FIELD_LEN);
        assert!(secondary.ends_with("..."));
    }

    #[test]
    fn ipc_envelope_contains_cmd_args_and_nonce() {
        let presence = DiscordPresence::new("999").with_assets("custom_key", "Custom Cairn");
        let state = PresenceState::new("Arena")
            .with_scene("arena.scene")
            .with_entity_count(12)
            .with_elapsed_seconds(45);

        let raw = presence.build_ipc_json(&state, 4242, "nonce-1", 1000);
        let parsed: Value = serde_json::from_str(&raw).expect("valid JSON");

        assert_eq!(parsed["cmd"], "SET_ACTIVITY");
        assert_eq!(parsed["args"]["pid"], 4242);
        assert_eq!(parsed["nonce"], "nonce-1");
        assert_eq!(parsed["args"]["activity"]["details"], "Editing Arena");
        assert_eq!(
            parsed["args"]["activity"]["state"],
            "Scene: arena.scene (12 entities)"
        );
        assert_eq!(parsed["args"]["activity"]["timestamps"]["start"], 955);
        assert_eq!(
            parsed["args"]["activity"]["assets"]["large_image"],
            "custom_key"
        );
        assert_eq!(
            parsed["args"]["activity"]["assets"]["large_text"],
            "Custom Cairn"
        );
    }

    #[test]
    fn state_management_update_clear_and_toggle() {
        let mut presence = DiscordPresence::new("app-1");
        assert!(presence.is_enabled());
        assert_eq!(presence.app_id(), "app-1");
        assert!(presence.current_state().is_none());

        let state = PresenceState::new("Proto");
        presence.update(state.clone());
        assert_eq!(presence.current_state(), Some(&state));

        presence.set_enabled(false);
        assert!(!presence.is_enabled());

        presence.clear();
        assert!(presence.current_state().is_none());
    }

    #[test]
    fn whitespace_scene_is_treated_as_none() {
        let state = PresenceState::new("Game").with_scene("   ");
        assert!(state.scene_name.is_none());
        assert_eq!(state.format_state(), "No scene open");
    }

    #[test]
    fn presence_state_serde_round_trip() {
        let state = PresenceState::new("Cairn")
            .with_scene("main.scene")
            .with_entity_count(7)
            .with_elapsed_seconds(120);

        let serialized = serde_json::to_string(&state).expect("serialize");
        let deserialized: PresenceState = serde_json::from_str(&serialized).expect("deserialize");
        assert_eq!(deserialized, state);
    }
}
