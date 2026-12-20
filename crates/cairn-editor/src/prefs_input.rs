//! Unity-style Input & Keybinds preferences for the Cairn editor.
//!
//! Provides [`InputPrefs`] and [`KeybindEntry`] with `serde` defaults,
//! keybind lookup/mutation helpers, range validation/sanitization, and
//! default restoration.

use serde::{Deserialize, Serialize};

/// Minimum camera fly speed in world units per second.
pub const MIN_FLY_SPEED: f32 = 0.1;
/// Maximum camera fly speed in world units per second.
pub const MAX_FLY_SPEED: f32 = 100.0;
/// Minimum camera sprint/boost speed multiplier.
pub const MIN_BOOST_MULTIPLIER: f32 = 1.0;
/// Maximum camera sprint/boost speed multiplier.
pub const MAX_BOOST_MULTIPLIER: f32 = 10.0;
/// Minimum mouse look sensitivity multiplier.
pub const MIN_MOUSE_SENSITIVITY: f32 = 0.05;
/// Maximum mouse look sensitivity multiplier.
pub const MAX_MOUSE_SENSITIVITY: f32 = 10.0;
/// Minimum scroll-wheel zoom speed multiplier.
pub const MIN_SCROLL_ZOOM_SPEED: f32 = 0.1;
/// Maximum scroll-wheel zoom speed multiplier.
pub const MAX_SCROLL_ZOOM_SPEED: f32 = 10.0;

/// Single action-to-shortcut entry in [`InputPrefs::keybinds`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeybindEntry {
    /// Logical editor action name (e.g. `"Move"`, `"Save"`, `"Play"`).
    pub action: String,
    /// Human-readable shortcut string (e.g. `"W"`, `"Ctrl+S"`).
    pub binding: String,
}

impl KeybindEntry {
    /// Creates a new keybind entry from an action name and binding string.
    pub fn new(action: impl Into<String>, binding: impl Into<String>) -> Self {
        Self {
            action: action.into(),
            binding: binding.into(),
        }
    }
}

/// Unity-style Input & Keybinds preferences for viewport navigation and shortcuts.
///
/// Annotated with `#[serde(default)]` so partial or older preference files
/// fall back to [`Default`] for any missing fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputPrefs {
    /// Base viewport fly camera speed in world units per second.
    pub fly_speed: f32,
    /// Speed multiplier applied while holding the boost key (e.g. Shift).
    pub boost_multiplier: f32,
    /// Viewport mouse look sensitivity multiplier.
    pub mouse_sensitivity: f32,
    /// Invert vertical mouse look axis when orbiting or flying.
    pub invert_y: bool,
    /// Mouse wheel zoom/dolly speed multiplier.
    pub scroll_zoom_speed: f32,
    /// Lock and hide the cursor while holding the right mouse button in the viewport.
    pub lock_cursor_on_rmb: bool,
    /// Configurable editor action bindings.
    pub keybinds: Vec<KeybindEntry>,
}

impl Default for InputPrefs {
    fn default() -> Self {
        Self {
            fly_speed: 6.0,
            boost_multiplier: 2.5,
            mouse_sensitivity: 1.0,
            invert_y: false,
            scroll_zoom_speed: 1.0,
            lock_cursor_on_rmb: true,
            keybinds: default_keybinds(),
        }
    }
}

impl InputPrefs {
    /// Creates a new [`InputPrefs`] populated with default settings and keybinds.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the shortcut binding string for `action`, matching ASCII case-insensitively.
    pub fn find_binding(&self, action: &str) -> Option<&str> {
        let target = action.trim();
        self.keybinds
            .iter()
            .find(|entry| entry.action.eq_ignore_ascii_case(target))
            .map(|entry| entry.binding.as_str())
    }

    /// Sets the shortcut binding for `action`, updating an existing entry or
    /// appending a new one if the action is not yet present.
    pub fn set_binding(&mut self, action: &str, binding: &str) {
        let clean_action = action.trim();
        if clean_action.is_empty() {
            return;
        }
        let clean_binding = binding.trim().to_string();

        if let Some(entry) = self
            .keybinds
            .iter_mut()
            .find(|entry| entry.action.eq_ignore_ascii_case(clean_action))
        {
            entry.binding = clean_binding;
        } else {
            self.keybinds
                .push(KeybindEntry::new(clean_action, clean_binding));
        }
    }

    /// Clamps numeric preferences to valid bounds, replaces non-finite floats
    /// with defaults, trims whitespace, and removes empty or duplicate keybind actions.
    pub fn validate(&mut self) {
        let defaults = Self::default();
        self.fly_speed = sanitize_f32(
            self.fly_speed,
            MIN_FLY_SPEED,
            MAX_FLY_SPEED,
            defaults.fly_speed,
        );
        self.boost_multiplier = sanitize_f32(
            self.boost_multiplier,
            MIN_BOOST_MULTIPLIER,
            MAX_BOOST_MULTIPLIER,
            defaults.boost_multiplier,
        );
        self.mouse_sensitivity = sanitize_f32(
            self.mouse_sensitivity,
            MIN_MOUSE_SENSITIVITY,
            MAX_MOUSE_SENSITIVITY,
            defaults.mouse_sensitivity,
        );
        self.scroll_zoom_speed = sanitize_f32(
            self.scroll_zoom_speed,
            MIN_SCROLL_ZOOM_SPEED,
            MAX_SCROLL_ZOOM_SPEED,
            defaults.scroll_zoom_speed,
        );

        let mut cleaned: Vec<KeybindEntry> = Vec::with_capacity(self.keybinds.len());
        for mut entry in self.keybinds.drain(..) {
            entry.action = entry.action.trim().to_string();
            entry.binding = entry.binding.trim().to_string();
            if entry.action.is_empty() {
                continue;
            }
            if let Some(existing) = cleaned
                .iter_mut()
                .find(|e| e.action.eq_ignore_ascii_case(&entry.action))
            {
                existing.binding = entry.binding;
            } else {
                cleaned.push(entry);
            }
        }
        self.keybinds = cleaned;
    }

    /// Restores all input preferences and keybinds to [`Default`].
    pub fn reset_defaults(&mut self) {
        *self = Self::default();
    }
}

fn default_keybinds() -> Vec<KeybindEntry> {
    vec![
        KeybindEntry::new("Move", "W"),
        KeybindEntry::new("Rotate", "E"),
        KeybindEntry::new("Scale", "R"),
        KeybindEntry::new("Save", "Ctrl+S"),
        KeybindEntry::new("Undo", "Ctrl+Z"),
        KeybindEntry::new("Redo", "Ctrl+Y"),
        KeybindEntry::new("Duplicate", "Ctrl+D"),
        KeybindEntry::new("Focus", "F"),
        KeybindEntry::new("Play", "Ctrl+P"),
    ]
}

fn sanitize_f32(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_contains_expected_values_and_core_bindings() {
        let prefs = InputPrefs::default();

        assert_eq!(prefs.fly_speed, 6.0);
        assert_eq!(prefs.boost_multiplier, 2.5);
        assert_eq!(prefs.mouse_sensitivity, 1.0);
        assert!(!prefs.invert_y);
        assert_eq!(prefs.scroll_zoom_speed, 1.0);
        assert!(prefs.lock_cursor_on_rmb);

        for (action, expected) in [
            ("Move", "W"),
            ("Rotate", "E"),
            ("Scale", "R"),
            ("Save", "Ctrl+S"),
            ("Undo", "Ctrl+Z"),
            ("Redo", "Ctrl+Y"),
            ("Duplicate", "Ctrl+D"),
            ("Focus", "F"),
            ("Play", "Ctrl+P"),
        ] {
            assert_eq!(
                prefs.find_binding(action),
                Some(expected),
                "missing or unexpected default binding for {action}"
            );
        }
    }

    #[test]
    fn find_and_set_binding_updates_existing_and_adds_new() {
        let mut prefs = InputPrefs::default();

        assert_eq!(prefs.find_binding("focus"), Some("F"));
        assert_eq!(prefs.find_binding("NonExistent"), None);

        prefs.set_binding("Focus", "Shift+F");
        assert_eq!(prefs.find_binding("Focus"), Some("Shift+F"));
        assert_eq!(prefs.keybinds.len(), 9);

        prefs.set_binding("SnapToGrid", "Ctrl+G");
        assert_eq!(prefs.find_binding("SnapToGrid"), Some("Ctrl+G"));
        assert_eq!(prefs.keybinds.len(), 10);

        // Blank action names should be ignored.
        prefs.set_binding("   ", "X");
        assert_eq!(prefs.keybinds.len(), 10);
    }

    #[test]
    fn validate_clamps_out_of_range_and_non_finite_values() {
        let defaults = InputPrefs::default();
        let mut prefs = InputPrefs {
            fly_speed: -10.0,
            boost_multiplier: 999.0,
            mouse_sensitivity: f32::NAN,
            invert_y: true,
            scroll_zoom_speed: f32::INFINITY,
            lock_cursor_on_rmb: false,
            keybinds: vec![
                KeybindEntry::new("  ", "X"),
                KeybindEntry::new(" Move ", " W "),
                KeybindEntry::new("move", "G"),
                KeybindEntry::new("Save", " Ctrl+S "),
            ],
        };

        prefs.validate();

        assert_eq!(prefs.fly_speed, MIN_FLY_SPEED);
        assert_eq!(prefs.boost_multiplier, MAX_BOOST_MULTIPLIER);
        assert_eq!(prefs.mouse_sensitivity, defaults.mouse_sensitivity);
        assert_eq!(prefs.scroll_zoom_speed, defaults.scroll_zoom_speed);
        assert!(prefs.invert_y);
        assert!(!prefs.lock_cursor_on_rmb);

        assert_eq!(prefs.keybinds.len(), 2);
        assert_eq!(prefs.find_binding("Move"), Some("G"));
        assert_eq!(prefs.find_binding("Save"), Some("Ctrl+S"));
    }

    #[test]
    fn reset_defaults_restores_original_state() {
        let mut prefs = InputPrefs {
            fly_speed: 25.0,
            boost_multiplier: 5.0,
            mouse_sensitivity: 2.5,
            invert_y: true,
            scroll_zoom_speed: 3.0,
            lock_cursor_on_rmb: false,
            keybinds: vec![KeybindEntry::new("Move", "G")],
        };

        prefs.reset_defaults();
        assert_eq!(prefs, InputPrefs::default());
    }

    #[test]
    fn serde_roundtrip_and_partial_defaults() {
        let mut prefs = InputPrefs {
            invert_y: true,
            ..Default::default()
        };
        prefs.set_binding("Play", "F5");

        let json = serde_json::to_string(&prefs).expect("serialize InputPrefs");
        let parsed: InputPrefs = serde_json::from_str(&json).expect("deserialize InputPrefs");
        assert_eq!(parsed, prefs);

        let partial: InputPrefs =
            serde_json::from_str(r#"{"fly_speed": 12.0}"#).expect("deserialize partial InputPrefs");
        assert_eq!(partial.fly_speed, 12.0);
        assert_eq!(
            partial.boost_multiplier,
            InputPrefs::default().boost_multiplier
        );
        assert_eq!(partial.keybinds, InputPrefs::default().keybinds);
    }
}
