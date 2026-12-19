//! Unity-style General editor preferences for the Cairn editor.
//!
//! Provides [`GeneralPrefs`] with `serde` defaults, range validation/clamping,
//! and default restoration for general editor workflow settings.

use serde::{Deserialize, Serialize};

/// Minimum allowed auto-save interval in seconds.
pub const MIN_AUTO_SAVE_INTERVAL_SECS: u32 = 15;
/// Maximum allowed auto-save interval in seconds (1 hour).
pub const MAX_AUTO_SAVE_INTERVAL_SECS: u32 = 3600;
/// Minimum retained undo history entries.
pub const MIN_UNDO_HISTORY_LIMIT: usize = 10;
/// Maximum retained undo history entries.
pub const MAX_UNDO_HISTORY_LIMIT: usize = 10_000;
/// Default BCP 47 locale tag for editor UI strings.
pub const DEFAULT_LOCALE: &str = "en-US";

/// Unity-style General editor preferences.
///
/// Annotated with `#[serde(default)]` so partial or legacy preference files
/// fall back to [`Default`] for any missing fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralPrefs {
    /// Enable periodic background scene auto-saving.
    pub auto_save_enabled: bool,
    /// Interval between automatic saves in seconds.
    pub auto_save_interval_secs: u32,
    /// Reopen the previously active scene when launching the editor.
    pub reopen_last_scene: bool,
    /// Prompt for confirmation before quitting with unsaved changes.
    pub confirm_on_quit: bool,
    /// Maximum number of operations retained in the undo/redo history stack.
    pub undo_history_limit: usize,
    /// Preferred editor UI locale tag (e.g., `"en-US"`).
    pub locale: String,
    /// Show hover tooltips for editor controls and properties.
    pub show_tooltips: bool,
    /// Draw 3D gizmo billboard icons (lights, cameras, audio sources) in the viewport.
    pub show_gizmo_icons: bool,
    /// Display collaborator viewport camera frustums and avatars in the scene view.
    pub show_collab_cameras: bool,
}

impl Default for GeneralPrefs {
    fn default() -> Self {
        Self {
            auto_save_enabled: true,
            auto_save_interval_secs: 300,
            reopen_last_scene: true,
            confirm_on_quit: true,
            undo_history_limit: 200,
            locale: DEFAULT_LOCALE.to_owned(),
            show_tooltips: true,
            show_gizmo_icons: true,
            show_collab_cameras: true,
        }
    }
}

impl GeneralPrefs {
    /// Create a new [`GeneralPrefs`] populated with default values.
    pub fn new() -> Self {
        Self::default()
    }

    /// Clamp numeric preferences to valid bounds and normalize the locale tag.
    pub fn validate(&mut self) {
        self.auto_save_interval_secs = self
            .auto_save_interval_secs
            .clamp(MIN_AUTO_SAVE_INTERVAL_SECS, MAX_AUTO_SAVE_INTERVAL_SECS);
        self.undo_history_limit = self
            .undo_history_limit
            .clamp(MIN_UNDO_HISTORY_LIMIT, MAX_UNDO_HISTORY_LIMIT);

        let trimmed_locale = self.locale.trim();
        if trimmed_locale.is_empty() {
            self.locale = DEFAULT_LOCALE.to_owned();
        } else if trimmed_locale.len() != self.locale.len() {
            self.locale = trimmed_locale.to_owned();
        }
    }

    /// Restore all fields to their [`Default`] values.
    pub fn reset_defaults(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_expected_and_pass_validation() {
        let prefs = GeneralPrefs::default();
        assert!(prefs.auto_save_enabled);
        assert_eq!(prefs.auto_save_interval_secs, 300);
        assert!(prefs.reopen_last_scene);
        assert!(prefs.confirm_on_quit);
        assert_eq!(prefs.undo_history_limit, 200);
        assert_eq!(prefs.locale, DEFAULT_LOCALE);
        assert!(prefs.show_tooltips);
        assert!(prefs.show_gizmo_icons);
        assert!(prefs.show_collab_cameras);

        let mut validated = prefs.clone();
        validated.validate();
        assert_eq!(validated, prefs);
    }

    #[test]
    fn validate_clamps_bounds_and_normalizes_locale() {
        let mut low = GeneralPrefs {
            auto_save_enabled: false,
            auto_save_interval_secs: 0,
            reopen_last_scene: false,
            confirm_on_quit: false,
            undo_history_limit: 1,
            locale: "   ".to_owned(),
            show_tooltips: false,
            show_gizmo_icons: false,
            show_collab_cameras: false,
        };
        low.validate();
        assert_eq!(low.auto_save_interval_secs, MIN_AUTO_SAVE_INTERVAL_SECS);
        assert_eq!(low.undo_history_limit, MIN_UNDO_HISTORY_LIMIT);
        assert_eq!(low.locale, DEFAULT_LOCALE);
        assert!(!low.auto_save_enabled);
        assert!(!low.reopen_last_scene);
        assert!(!low.confirm_on_quit);
        assert!(!low.show_tooltips);
        assert!(!low.show_gizmo_icons);
        assert!(!low.show_collab_cameras);

        let mut high = GeneralPrefs {
            auto_save_interval_secs: 99_999,
            undo_history_limit: 500_000,
            locale: "  pl-PL \n".to_owned(),
            ..GeneralPrefs::default()
        };
        high.validate();
        assert_eq!(high.auto_save_interval_secs, MAX_AUTO_SAVE_INTERVAL_SECS);
        assert_eq!(high.undo_history_limit, MAX_UNDO_HISTORY_LIMIT);
        assert_eq!(high.locale, "pl-PL");
    }

    #[test]
    fn reset_defaults_restores_all_fields() {
        let mut prefs = GeneralPrefs {
            auto_save_enabled: false,
            auto_save_interval_secs: 60,
            reopen_last_scene: false,
            confirm_on_quit: false,
            undo_history_limit: 42,
            locale: "ja-JP".to_owned(),
            show_tooltips: false,
            show_gizmo_icons: false,
            show_collab_cameras: false,
        };
        prefs.reset_defaults();
        assert_eq!(prefs, GeneralPrefs::default());
    }

    #[test]
    fn serde_json_round_trip_and_missing_field_defaults() {
        let original = GeneralPrefs {
            auto_save_enabled: false,
            auto_save_interval_secs: 120,
            reopen_last_scene: false,
            confirm_on_quit: true,
            undo_history_limit: 512,
            locale: "de-DE".to_owned(),
            show_tooltips: false,
            show_gizmo_icons: true,
            show_collab_cameras: false,
        };

        let json = serde_json::to_string(&original).expect("serialize GeneralPrefs");
        let decoded: GeneralPrefs = serde_json::from_str(&json).expect("deserialize GeneralPrefs");
        assert_eq!(decoded, original);

        let empty_decoded: GeneralPrefs =
            serde_json::from_str("{}").expect("deserialize empty JSON object");
        assert_eq!(empty_decoded, GeneralPrefs::default());

        let partial_decoded: GeneralPrefs = serde_json::from_str(
            r#"{"auto_save_enabled":false,"undo_history_limit":75,"locale":"fr-FR"}"#,
        )
        .expect("deserialize partial JSON");
        assert!(!partial_decoded.auto_save_enabled);
        assert_eq!(partial_decoded.undo_history_limit, 75);
        assert_eq!(partial_decoded.locale, "fr-FR");
        assert_eq!(
            partial_decoded.auto_save_interval_secs,
            GeneralPrefs::default().auto_save_interval_secs
        );
        assert!(partial_decoded.reopen_last_scene);
        assert!(partial_decoded.show_collab_cameras);
    }
}
