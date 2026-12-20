//! Global Hub and Editor hotkey registry.
//!
//! Provides modifier normalization, platform-aware shortcut parsing and display,
//! context-scoped conflict detection, rebinding APIs (strict, swap, and force),
//! JSON override persistence, and Markdown cheat-sheet export.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Normalized keyboard modifier state.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Modifiers {
    /// Control key (`Ctrl`, `Control`, `Ctl`).
    pub ctrl: bool,
    /// Alt / Option key (`Alt`, `Opt`, `Option`).
    pub alt: bool,
    /// Shift key (`Shift`, `Shft`).
    pub shift: bool,
    /// Meta / Command / Super / Windows key (`Meta`, `Cmd`, `Command`, `Super`, `Win`).
    pub meta: bool,
}

impl Modifiers {
    /// No modifiers pressed.
    pub const NONE: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
        meta: false,
    };

    /// Only Control pressed.
    pub const CTRL: Self = Self {
        ctrl: true,
        alt: false,
        shift: false,
        meta: false,
    };

    /// Only Alt / Option pressed.
    pub const ALT: Self = Self {
        ctrl: false,
        alt: true,
        shift: false,
        meta: false,
    };

    /// Only Shift pressed.
    pub const SHIFT: Self = Self {
        ctrl: false,
        alt: false,
        shift: true,
        meta: false,
    };

    /// Only Meta / Command / Super pressed.
    pub const META: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
        meta: true,
    };

    /// Creates a new [`Modifiers`] value with explicit flags.
    #[must_use]
    pub const fn new(ctrl: bool, alt: bool, shift: bool, meta: bool) -> Self {
        Self {
            ctrl,
            alt,
            shift,
            meta,
        }
    }

    /// Returns `true` if no modifier keys are active.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        !self.ctrl && !self.alt && !self.shift && !self.meta
    }

    /// Returns a copy with Control enabled.
    #[must_use]
    pub const fn with_ctrl(mut self) -> Self {
        self.ctrl = true;
        self
    }

    /// Returns a copy with Alt / Option enabled.
    #[must_use]
    pub const fn with_alt(mut self) -> Self {
        self.alt = true;
        self
    }

    /// Returns a copy with Shift enabled.
    #[must_use]
    pub const fn with_shift(mut self) -> Self {
        self.shift = true;
        self
    }

    /// Returns a copy with Meta / Command / Super enabled.
    #[must_use]
    pub const fn with_meta(mut self) -> Self {
        self.meta = true;
        self
    }

    /// Returns the canonical primary modifier for the specified platform (`Meta` on macOS, `Ctrl` otherwise).
    #[must_use]
    pub const fn primary_for_platform(is_macos: bool) -> Self {
        if is_macos { Self::META } else { Self::CTRL }
    }

    /// Returns the active modifier names in canonical order (`Ctrl`, `Alt`, `Shift`, `Meta`).
    #[must_use]
    pub fn canonical_tokens(self) -> Vec<&'static str> {
        self.tokens_for_platform(false)
    }

    /// Returns active modifier names formatted for the target platform.
    #[must_use]
    pub fn tokens_for_platform(self, is_macos: bool) -> Vec<&'static str> {
        let mut out = Vec::with_capacity(4);
        if self.ctrl {
            out.push("Ctrl");
        }
        if self.alt {
            out.push(if is_macos { "Opt" } else { "Alt" });
        }
        if self.shift {
            out.push("Shift");
        }
        if self.meta {
            out.push(if is_macos { "Cmd" } else { "Meta" });
        }
        out
    }

    /// Normalizes a single modifier token alias into `self`.
    ///
    /// Returns `true` if `token` was recognized as a modifier.
    fn apply_token(&mut self, token: &str, is_macos: bool) -> bool {
        match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "ctl" => {
                self.ctrl = true;
                true
            }
            "alt" | "option" | "opt" => {
                self.alt = true;
                true
            }
            "shift" | "shft" => {
                self.shift = true;
                true
            }
            "meta" | "cmd" | "command" | "super" | "win" | "windows" => {
                self.meta = true;
                true
            }
            "primary" | "cmdorctrl" | "ctrlcmd" => {
                if is_macos {
                    self.meta = true;
                } else {
                    self.ctrl = true;
                }
                true
            }
            _ => false,
        }
    }
}

impl fmt::Display for Modifiers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.canonical_tokens().join("+"))
    }
}

/// A normalized keyboard shortcut chord combining modifiers and a canonical key name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct KeyChord {
    /// Active modifier keys.
    pub modifiers: Modifiers,
    /// Canonical key name (e.g. `"S"`, `"F5"`, `"Space"`, `"Enter"`).
    pub key: String,
}

impl KeyChord {
    /// Creates a new [`KeyChord`], normalizing the key name to its canonical representation.
    #[must_use]
    pub fn new(modifiers: Modifiers, key: impl AsRef<str>) -> Self {
        Self {
            modifiers,
            key: normalize_key_name(key.as_ref()),
        }
    }

    /// Parses a shortcut specification string using the host OS convention for `Primary`.
    pub fn parse(spec: &str) -> Result<Self, ShortcutError> {
        Self::parse_with_platform(spec, cfg!(target_os = "macos"))
    }

    /// Parses a shortcut specification string with an explicit platform choice for `Primary`.
    ///
    /// Accepts `+`-separated tokens (e.g. `"Ctrl+Shift+S"`, `"command+opt+k"`, `"Ctrl++"`).
    pub fn parse_with_platform(spec: &str, is_macos: bool) -> Result<Self, ShortcutError> {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return Err(ShortcutError::EmptySpec);
        }

        // Handle literal `+` key at the end (e.g. `Ctrl++` or `Ctrl+Shift++` or `+`).
        let (parts, trailing_plus) = if trimmed == "+" {
            (Vec::new(), true)
        } else if let Some(prefix) = trimmed.strip_suffix("++") {
            let split = prefix
                .split('+')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>();
            (split, true)
        } else {
            let split = trimmed
                .split('+')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>();
            (split, false)
        };

        if trailing_plus {
            let mut modifiers = Modifiers::NONE;
            for token in parts {
                if !modifiers.apply_token(token, is_macos) {
                    return Err(ShortcutError::UnknownModifier(token.to_string()));
                }
            }
            return Ok(Self {
                modifiers,
                key: "+".to_string(),
            });
        }

        let Some((last, mod_tokens)) = parts.split_last() else {
            return Err(ShortcutError::EmptySpec);
        };

        let mut modifiers = Modifiers::NONE;
        for token in mod_tokens {
            if !modifiers.apply_token(token, is_macos) {
                return Err(ShortcutError::UnknownModifier((*token).to_string()));
            }
        }

        // Reject specs that contain only modifiers (e.g. "Ctrl+Shift").
        let mut probe = Modifiers::NONE;
        if probe.apply_token(last, is_macos) {
            return Err(ShortcutError::MissingKey(trimmed.to_string()));
        }

        let key = normalize_key_name(last);
        if key.is_empty() {
            return Err(ShortcutError::MissingKey(trimmed.to_string()));
        }

        Ok(Self { modifiers, key })
    }

    /// Formats the chord using platform-specific modifier labels.
    #[must_use]
    pub fn display_for_platform(&self, is_macos: bool) -> String {
        let mut tokens = self.modifiers.tokens_for_platform(is_macos);
        tokens.push(&self.key);
        tokens.join("+")
    }
}

impl fmt::Display for KeyChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display_for_platform(false))
    }
}

impl FromStr for KeyChord {
    type Err = ShortcutError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Normalizes common key aliases and casing to a canonical display token.
#[must_use]
pub fn normalize_key_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    match trimmed.to_ascii_lowercase().as_str() {
        "esc" | "escape" => "Escape".to_string(),
        "ret" | "return" | "enter" => "Enter".to_string(),
        "space" | "spacebar" | "spc" => "Space".to_string(),
        "tab" => "Tab".to_string(),
        "bs" | "back" | "backspace" => "Backspace".to_string(),
        "del" | "delete" => "Delete".to_string(),
        "ins" | "insert" => "Insert".to_string(),
        "home" => "Home".to_string(),
        "end" => "End".to_string(),
        "pgup" | "pageup" | "page_up" => "PageUp".to_string(),
        "pgdn" | "pgdown" | "pagedown" | "page_down" => "PageDown".to_string(),
        "up" | "arrowup" => "Up".to_string(),
        "down" | "arrowdown" => "Down".to_string(),
        "left" | "arrowleft" => "Left".to_string(),
        "right" | "arrowright" => "Right".to_string(),
        "plus" => "+".to_string(),
        "minus" => "-".to_string(),
        "comma" => ",".to_string(),
        "period" | "dot" => ".".to_string(),
        "slash" => "/".to_string(),
        "backslash" => "\\".to_string(),
        "semicolon" => ";".to_string(),
        "quote" | "apostrophe" => "'".to_string(),
        "grave" | "backtick" | "tilde" => "`".to_string(),
        "bracketleft" | "lbracket" => "[".to_string(),
        "bracketright" | "rbracket" => "]".to_string(),
        lower => {
            if lower.len() == 1 {
                lower.to_ascii_uppercase()
            } else if let Some(num) = lower.strip_prefix('f')
                && !num.is_empty()
                && num.bytes().all(|b| b.is_ascii_digit())
            {
                format!("F{num}")
            } else {
                // Title-case unknown multi-character keys for consistency.
                let mut chars = lower.chars();
                match chars.next() {
                    Some(first) => {
                        let mut out = String::with_capacity(lower.len());
                        out.push(first.to_ascii_uppercase());
                        out.push_str(chars.as_str());
                        out
                    }
                    None => String::new(),
                }
            }
        }
    }
}

/// Scope in which a shortcut is active and checked for conflicts.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ShortcutContext {
    /// Active everywhere; conflicts with every other context on the same chord.
    Global,
    /// Project Hub launcher window.
    Hub,
    /// 3D/2D scene viewport.
    Viewport,
    /// Scene hierarchy / outliner panel.
    SceneTree,
    /// Property inspector panel.
    Inspector,
    /// Animation / sequencer timeline panel.
    Timeline,
    /// Log / command console panel.
    Console,
    /// Custom plugin or editor panel context.
    Custom(String),
}

impl ShortcutContext {
    /// Returns `true` if two contexts can be active simultaneously and therefore conflict.
    #[must_use]
    pub fn overlaps(&self, other: &Self) -> bool {
        self == other || *self == Self::Global || *other == Self::Global
    }
}

impl fmt::Display for ShortcutContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Global => f.write_str("Global"),
            Self::Hub => f.write_str("Hub"),
            Self::Viewport => f.write_str("Viewport"),
            Self::SceneTree => f.write_str("Scene Tree"),
            Self::Inspector => f.write_str("Inspector"),
            Self::Timeline => f.write_str("Timeline"),
            Self::Console => f.write_str("Console"),
            Self::Custom(name) => f.write_str(name),
        }
    }
}

/// Metadata and binding state for a single registered shortcut action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutAction {
    /// Stable unique identifier (e.g. `"file.save"`).
    pub id: String,
    /// Human-readable label shown in menus and cheat sheets.
    pub label: String,
    /// Grouping category (e.g. `"File"`, `"Edit"`, `"Viewport"`).
    pub category: String,
    /// Active scope for conflict checking and lookup.
    pub context: ShortcutContext,
    /// Built-in default binding, if any.
    pub default_chord: Option<KeyChord>,
    /// Currently active binding, if any.
    pub current_chord: Option<KeyChord>,
    /// Short explanation of what the action does.
    pub description: String,
}

impl ShortcutAction {
    /// Constructs a new action with `current_chord` initialized to `default_chord`.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        category: impl Into<String>,
        context: ShortcutContext,
        default_chord: Option<KeyChord>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            category: category.into(),
            context,
            current_chord: default_chord.clone(),
            default_chord,
            description: description.into(),
        }
    }

    /// Returns `true` if the active binding differs from the default binding.
    #[must_use]
    pub fn is_modified(&self) -> bool {
        self.current_chord != self.default_chord
    }
}

/// Describes a conflict between two registered shortcut actions sharing a chord and overlapping context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutConflict {
    /// Conflicting normalized chord.
    pub chord: KeyChord,
    /// First action ID.
    pub action_a: String,
    /// First action context.
    pub context_a: ShortcutContext,
    /// Second action ID.
    pub action_b: String,
    /// Second action context.
    pub context_b: ShortcutContext,
}

/// Errors produced when parsing, registering, or rebinding shortcuts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShortcutError {
    /// Input shortcut string was empty or whitespace-only.
    EmptySpec,
    /// Input shortcut string had modifiers but no key.
    MissingKey(String),
    /// Unrecognized modifier token before the final key.
    UnknownModifier(String),
    /// Referenced action ID is not registered.
    ActionNotFound(String),
    /// Attempted to register an action ID that already exists.
    DuplicateAction(String),
    /// Binding conflicts with an existing action in an overlapping context.
    Conflict {
        /// Conflicting chord.
        chord: KeyChord,
        /// Existing action holding the chord.
        existing_action: String,
        /// Context of the existing action.
        existing_context: ShortcutContext,
        /// Action being registered or rebound.
        target_action: String,
        /// Context of the target action.
        target_context: ShortcutContext,
    },
    /// Swap rebind failed because more than one existing action conflicted.
    MultipleConflicts {
        /// Conflicting chord.
        chord: KeyChord,
        /// Action IDs currently bound to the conflicting chord in overlapping contexts.
        conflicting_actions: Vec<String>,
    },
}

impl fmt::Display for ShortcutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptySpec => f.write_str("shortcut specification cannot be empty"),
            Self::MissingKey(spec) => write!(f, "shortcut specification '{spec}' is missing a key"),
            Self::UnknownModifier(tok) => write!(f, "unknown modifier token '{tok}'"),
            Self::ActionNotFound(id) => write!(f, "shortcut action '{id}' is not registered"),
            Self::DuplicateAction(id) => write!(f, "shortcut action '{id}' is already registered"),
            Self::Conflict {
                chord,
                existing_action,
                existing_context,
                target_action,
                target_context,
            } => write!(
                f,
                "shortcut '{chord}' for '{target_action}' ({target_context}) conflicts with '{existing_action}' ({existing_context})"
            ),
            Self::MultipleConflicts {
                chord,
                conflicting_actions,
            } => write!(
                f,
                "cannot swap '{chord}' because multiple actions conflict: {}",
                conflicting_actions.join(", ")
            ),
        }
    }
}

impl std::error::Error for ShortcutError {}

/// Central registry of Hub and Editor keyboard shortcuts.
#[derive(Debug, Clone, Default)]
pub struct ShortcutRegistry {
    actions: BTreeMap<String, ShortcutAction>,
}

impl ShortcutRegistry {
    /// Creates an empty shortcut registry.
    #[must_use]
    pub fn new() -> Self {
        Self {
            actions: BTreeMap::new(),
        }
    }

    /// Creates a registry populated with standard Cairn Hub and Editor default shortcuts.
    #[must_use]
    pub fn with_defaults() -> Self {
        let mut reg = Self::new();
        let defaults = [
            (
                "hub.new_project",
                "New Project",
                "Hub",
                ShortcutContext::Hub,
                "Ctrl+N",
                "Open the new project wizard",
            ),
            (
                "hub.open_project",
                "Open Project",
                "Hub",
                ShortcutContext::Hub,
                "Ctrl+O",
                "Open an existing Cairn project",
            ),
            (
                "hub.command_palette",
                "Command Palette",
                "Global",
                ShortcutContext::Global,
                "Ctrl+Shift+P",
                "Open quick command search",
            ),
            (
                "file.save",
                "Save Scene",
                "File",
                ShortcutContext::Global,
                "Ctrl+S",
                "Save the active scene",
            ),
            (
                "file.save_as",
                "Save Scene As",
                "File",
                ShortcutContext::Global,
                "Ctrl+Shift+S",
                "Save the active scene to a new path",
            ),
            (
                "edit.undo",
                "Undo",
                "Edit",
                ShortcutContext::Global,
                "Ctrl+Z",
                "Undo the last action",
            ),
            (
                "edit.redo",
                "Redo",
                "Edit",
                ShortcutContext::Global,
                "Ctrl+Shift+Z",
                "Redo the previously undone action",
            ),
            (
                "edit.duplicate",
                "Duplicate Selection",
                "Edit",
                ShortcutContext::Viewport,
                "Ctrl+D",
                "Duplicate selected entities",
            ),
            (
                "edit.delete",
                "Delete Selection",
                "Edit",
                ShortcutContext::Viewport,
                "Delete",
                "Delete selected entities",
            ),
            (
                "viewport.translate",
                "Translate Tool",
                "Viewport",
                ShortcutContext::Viewport,
                "W",
                "Activate the move gizmo",
            ),
            (
                "viewport.rotate",
                "Rotate Tool",
                "Viewport",
                ShortcutContext::Viewport,
                "E",
                "Activate the rotate gizmo",
            ),
            (
                "viewport.scale",
                "Scale Tool",
                "Viewport",
                ShortcutContext::Viewport,
                "R",
                "Activate the scale gizmo",
            ),
            (
                "viewport.focus",
                "Focus Selection",
                "Viewport",
                ShortcutContext::Viewport,
                "F",
                "Frame the selected entity in the camera",
            ),
            (
                "playback.toggle",
                "Play / Pause",
                "Playback",
                ShortcutContext::Global,
                "F5",
                "Toggle play-in-editor simulation",
            ),
            (
                "playback.step",
                "Step Frame",
                "Playback",
                ShortcutContext::Timeline,
                "Space",
                "Advance or pause timeline playback",
            ),
            (
                "view.toggle_console",
                "Toggle Console",
                "View",
                ShortcutContext::Global,
                "Ctrl+`",
                "Show or hide the console panel",
            ),
            (
                "help.cheat_sheet",
                "Keyboard Shortcuts",
                "Help",
                ShortcutContext::Global,
                "F1",
                "Display the shortcut cheat sheet",
            ),
        ];

        for (id, label, category, context, spec, desc) in defaults {
            let chord = KeyChord::parse_with_platform(spec, false).ok();
            let _ = reg.register(ShortcutAction::new(
                id, label, category, context, chord, desc,
            ));
        }

        reg
    }

    /// Returns the number of registered actions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.actions.len()
    }

    /// Returns `true` if no actions are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    /// Registers a new action, rejecting duplicate IDs and conflicting bindings.
    pub fn register(&mut self, action: ShortcutAction) -> Result<(), ShortcutError> {
        if self.actions.contains_key(&action.id) {
            return Err(ShortcutError::DuplicateAction(action.id));
        }
        if let Some(chord) = &action.current_chord {
            for existing in self.actions.values() {
                if existing.context.overlaps(&action.context)
                    && existing.current_chord.as_ref() == Some(chord)
                {
                    return Err(ShortcutError::Conflict {
                        chord: chord.clone(),
                        existing_action: existing.id.clone(),
                        existing_context: existing.context.clone(),
                        target_action: action.id,
                        target_context: action.context,
                    });
                }
            }
        }
        self.actions.insert(action.id.clone(), action);
        Ok(())
    }

    /// Registers a new action without checking for chord conflicts (duplicate IDs are still rejected).
    ///
    /// Useful when importing external user configurations before running [`Self::detect_conflicts`].
    pub fn register_unchecked(&mut self, action: ShortcutAction) -> Result<(), ShortcutError> {
        if self.actions.contains_key(&action.id) {
            return Err(ShortcutError::DuplicateAction(action.id));
        }
        self.actions.insert(action.id.clone(), action);
        Ok(())
    }

    /// Removes an action by ID and returns it if present.
    pub fn unregister(&mut self, id: &str) -> Option<ShortcutAction> {
        self.actions.remove(id)
    }

    /// Returns an action by ID.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&ShortcutAction> {
        self.actions.get(id)
    }

    /// Iterates over all registered actions in deterministic ID order.
    pub fn actions(&self) -> impl Iterator<Item = &ShortcutAction> {
        self.actions.values()
    }

    /// Looks up the active action matching `chord` within `context`.
    ///
    /// An exact context match takes precedence over a [`ShortcutContext::Global`] binding.
    #[must_use]
    pub fn lookup(&self, chord: &KeyChord, context: &ShortcutContext) -> Option<&ShortcutAction> {
        let mut global_fallback = None;
        for action in self.actions.values() {
            if action.current_chord.as_ref() != Some(chord) {
                continue;
            }
            if &action.context == context {
                return Some(action);
            }
            if action.context == ShortcutContext::Global && global_fallback.is_none() {
                global_fallback = Some(action);
            }
        }
        global_fallback
    }

    /// Returns all currently active conflicts across the registry.
    #[must_use]
    pub fn detect_conflicts(&self) -> Vec<ShortcutConflict> {
        let entries: Vec<&ShortcutAction> = self.actions.values().collect();
        let mut conflicts = Vec::new();
        for i in 0..entries.len() {
            let Some(chord_a) = &entries[i].current_chord else {
                continue;
            };
            for action_b in &entries[i + 1..] {
                if action_b.current_chord.as_ref() == Some(chord_a)
                    && entries[i].context.overlaps(&action_b.context)
                {
                    conflicts.push(ShortcutConflict {
                        chord: chord_a.clone(),
                        action_a: entries[i].id.clone(),
                        context_a: entries[i].context.clone(),
                        action_b: action_b.id.clone(),
                        context_b: action_b.context.clone(),
                    });
                }
            }
        }
        conflicts
    }

    /// Returns conflicts that would occur if `id` were bound to `chord`.
    #[must_use]
    pub fn conflicts_for(&self, id: &str, chord: &KeyChord) -> Vec<ShortcutConflict> {
        let Some(target) = self.actions.get(id) else {
            return Vec::new();
        };
        let mut conflicts = Vec::new();
        for other in self.actions.values() {
            if other.id == id {
                continue;
            }
            if other.current_chord.as_ref() == Some(chord)
                && target.context.overlaps(&other.context)
            {
                conflicts.push(ShortcutConflict {
                    chord: chord.clone(),
                    action_a: target.id.clone(),
                    context_a: target.context.clone(),
                    action_b: other.id.clone(),
                    context_b: other.context.clone(),
                });
            }
        }
        conflicts
    }

    /// Rebinds `id` to `new_chord` (or unbinds it when `None`), failing on conflicts.
    ///
    /// Returns the previous chord.
    pub fn rebind(
        &mut self,
        id: &str,
        new_chord: Option<KeyChord>,
    ) -> Result<Option<KeyChord>, ShortcutError> {
        let Some(target) = self.actions.get(id) else {
            return Err(ShortcutError::ActionNotFound(id.to_string()));
        };
        let target_context = target.context.clone();

        if let Some(chord) = &new_chord {
            for other in self.actions.values() {
                if other.id != id
                    && other.context.overlaps(&target_context)
                    && other.current_chord.as_ref() == Some(chord)
                {
                    return Err(ShortcutError::Conflict {
                        chord: chord.clone(),
                        existing_action: other.id.clone(),
                        existing_context: other.context.clone(),
                        target_action: id.to_string(),
                        target_context,
                    });
                }
            }
        }

        let target = self
            .actions
            .get_mut(id)
            .ok_or_else(|| ShortcutError::ActionNotFound(id.to_string()))?;
        Ok(std::mem::replace(&mut target.current_chord, new_chord))
    }

    /// Rebinds `id` to `new_chord`, swapping bindings if exactly one conflicting action exists.
    ///
    /// Returns the ID of the swapped action, or `None` if no conflict occurred.
    pub fn rebind_swap(
        &mut self,
        id: &str,
        new_chord: KeyChord,
    ) -> Result<Option<String>, ShortcutError> {
        let Some(target) = self.actions.get(id) else {
            return Err(ShortcutError::ActionNotFound(id.to_string()));
        };
        let target_context = target.context.clone();
        let old_chord = target.current_chord.clone();

        let conflicting: Vec<String> = self
            .actions
            .values()
            .filter(|other| {
                other.id != id
                    && other.context.overlaps(&target_context)
                    && other.current_chord.as_ref() == Some(&new_chord)
            })
            .map(|other| other.id.clone())
            .collect();

        if conflicting.len() > 1 {
            return Err(ShortcutError::MultipleConflicts {
                chord: new_chord,
                conflicting_actions: conflicting,
            });
        }

        let swapped = conflicting.into_iter().next();
        if let Some(other_id) = &swapped
            && let Some(other) = self.actions.get_mut(other_id)
        {
            other.current_chord = old_chord;
        }
        if let Some(target) = self.actions.get_mut(id) {
            target.current_chord = Some(new_chord);
        }
        Ok(swapped)
    }

    /// Rebinds `id` to `new_chord`, unbinding any conflicting actions.
    ///
    /// Returns the IDs of all actions that were unbound due to conflict.
    pub fn rebind_force(
        &mut self,
        id: &str,
        new_chord: Option<KeyChord>,
    ) -> Result<Vec<String>, ShortcutError> {
        let Some(target) = self.actions.get(id) else {
            return Err(ShortcutError::ActionNotFound(id.to_string()));
        };
        let target_context = target.context.clone();
        let mut unbound = Vec::new();

        if let Some(chord) = &new_chord {
            let to_clear: Vec<String> = self
                .actions
                .values()
                .filter(|other| {
                    other.id != id
                        && other.context.overlaps(&target_context)
                        && other.current_chord.as_ref() == Some(chord)
                })
                .map(|other| other.id.clone())
                .collect();

            for other_id in to_clear {
                if let Some(other) = self.actions.get_mut(&other_id) {
                    other.current_chord = None;
                    unbound.push(other_id);
                }
            }
        }

        if let Some(target) = self.actions.get_mut(id) {
            target.current_chord = new_chord;
        }
        Ok(unbound)
    }

    /// Resets a single action back to its default chord, checking for conflicts.
    pub fn reset_action(&mut self, id: &str) -> Result<Option<KeyChord>, ShortcutError> {
        let default = self
            .actions
            .get(id)
            .ok_or_else(|| ShortcutError::ActionNotFound(id.to_string()))?
            .default_chord
            .clone();
        self.rebind(id, default)
    }

    /// Resets all registered actions back to their default chords.
    pub fn reset_all(&mut self) {
        for action in self.actions.values_mut() {
            action.current_chord = action.default_chord.clone();
        }
    }

    /// Returns a map containing only actions whose active binding differs from their default.
    #[must_use]
    pub fn modified_bindings(&self) -> BTreeMap<String, Option<KeyChord>> {
        self.actions
            .values()
            .filter(|a| a.is_modified())
            .map(|a| (a.id.clone(), a.current_chord.clone()))
            .collect()
    }

    /// Applies a map of user binding overrides.
    ///
    /// Invalid or conflicting entries are collected and returned without aborting other valid overrides.
    pub fn apply_overrides(
        &mut self,
        overrides: &BTreeMap<String, Option<KeyChord>>,
    ) -> Result<(), Vec<ShortcutError>> {
        let mut errors = Vec::new();
        for (id, chord) in overrides {
            if let Err(err) = self.rebind(id, chord.clone()) {
                errors.push(err);
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// Serializes modified bindings as pretty-printed JSON.
    pub fn to_overrides_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(&self.modified_bindings())
    }

    /// Deserializes and applies binding overrides from JSON.
    pub fn apply_overrides_json(&mut self, json: &str) -> Result<(), String> {
        let overrides: BTreeMap<String, Option<KeyChord>> = serde_json::from_str(json)
            .map_err(|e| format!("failed to parse overrides JSON: {e}"))?;
        self.apply_overrides(&overrides).map_err(|errs| {
            errs.into_iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("; ")
        })
    }

    /// Exports the registry as a Markdown cheat sheet using standard non-macOS labels.
    #[must_use]
    pub fn export_markdown_cheat_sheet(&self) -> String {
        self.export_markdown_cheat_sheet_for_platform(false, true)
    }

    /// Exports the registry as a Markdown cheat sheet grouped by category.
    #[must_use]
    pub fn export_markdown_cheat_sheet_for_platform(
        &self,
        is_macos: bool,
        include_unbound: bool,
    ) -> String {
        let mut by_category: BTreeMap<&str, Vec<&ShortcutAction>> = BTreeMap::new();
        for action in self.actions.values() {
            if !include_unbound && action.current_chord.is_none() {
                continue;
            }
            by_category
                .entry(action.category.as_str())
                .or_default()
                .push(action);
        }

        let mut out = String::from("# Keyboard Shortcuts\n\n");
        if by_category.is_empty() {
            out.push_str("_No shortcuts registered._\n");
            return out;
        }

        for (category, mut actions) in by_category {
            actions.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.id.cmp(&b.id)));
            out.push_str(&format!("## {}\n\n", escape_md(category)));
            out.push_str("| Action | Shortcut | Context | Description |\n");
            out.push_str("| --- | --- | --- | --- |\n");
            for action in actions {
                let chord_text = match &action.current_chord {
                    Some(chord) => {
                        format!("`{}`", escape_md(&chord.display_for_platform(is_macos)))
                    }
                    None => "_Unbound_".to_string(),
                };
                out.push_str(&format!(
                    "| {} | {} | {} | {} |\n",
                    escape_md(&action.label),
                    chord_text,
                    escape_md(&action.context.to_string()),
                    escape_md(&action.description),
                ));
            }
            out.push('\n');
        }

        let conflicts = self.detect_conflicts();
        if !conflicts.is_empty() {
            out.push_str("## Conflicts\n\n");
            for c in conflicts {
                out.push_str(&format!(
                    "- `{}`: `{}` ({}) conflicts with `{}` ({})\n",
                    escape_md(&c.chord.display_for_platform(is_macos)),
                    escape_md(&c.action_a),
                    escape_md(&c.context_a.to_string()),
                    escape_md(&c.action_b),
                    escape_md(&c.context_b.to_string()),
                ));
            }
        }

        out
    }
}

fn escape_md(text: &str) -> String {
    text.replace('|', "\\|")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(spec: &str) -> KeyChord {
        KeyChord::parse_with_platform(spec, false).expect("valid test chord")
    }

    #[test]
    fn normalizes_modifier_aliases_and_order() {
        let a = KeyChord::parse_with_platform("shift + control + s", false).unwrap();
        let b = KeyChord::parse_with_platform("ctl+shft+S", false).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.to_string(), "Ctrl+Shift+S");

        let mac = KeyChord::parse_with_platform("option+command+k", true).unwrap();
        assert_eq!(mac.modifiers, Modifiers::ALT.with_meta());
        assert_eq!(mac.to_string(), "Alt+Meta+K");
        assert_eq!(mac.display_for_platform(true), "Opt+Cmd+K");
    }

    #[test]
    fn normalizes_primary_modifier_per_platform() {
        let win = KeyChord::parse_with_platform("Primary+S", false).unwrap();
        assert_eq!(win.modifiers, Modifiers::CTRL);

        let mac = KeyChord::parse_with_platform("Primary+S", true).unwrap();
        assert_eq!(mac.modifiers, Modifiers::META);
        assert_eq!(mac.display_for_platform(true), "Cmd+S");
    }

    #[test]
    fn normalizes_special_keys_and_plus() {
        assert_eq!(chord("ctrl+esc").to_string(), "Ctrl+Escape");
        assert_eq!(chord("ret").to_string(), "Enter");
        assert_eq!(chord("alt+pgdn").to_string(), "Alt+PageDown");
        assert_eq!(chord("f5").to_string(), "F5");
        assert_eq!(chord("Ctrl++").to_string(), "Ctrl++");
        assert_eq!(chord("Ctrl+Plus").to_string(), "Ctrl++");
        assert_eq!(chord("+").to_string(), "+");
    }

    #[test]
    fn rejects_invalid_specs() {
        assert_eq!(
            KeyChord::parse_with_platform("   ", false),
            Err(ShortcutError::EmptySpec)
        );
        assert!(matches!(
            KeyChord::parse_with_platform("Ctrl+Shift", false),
            Err(ShortcutError::MissingKey(_))
        ));
        assert!(matches!(
            KeyChord::parse_with_platform("Hyper+A", false),
            Err(ShortcutError::UnknownModifier(_))
        ));
    }

    #[test]
    fn defaults_have_no_conflicts() {
        let reg = ShortcutRegistry::with_defaults();
        assert!(!reg.is_empty());
        assert!(reg.detect_conflicts().is_empty());
    }

    #[test]
    fn context_overlap_and_lookup_precedence() {
        let mut reg = ShortcutRegistry::new();
        reg.register(ShortcutAction::new(
            "global.ping",
            "Global Ping",
            "General",
            ShortcutContext::Global,
            Some(chord("P")),
            "Global ping",
        ))
        .unwrap();

        // Global conflicts with specific context on register.
        let err = reg.register(ShortcutAction::new(
            "viewport.ping",
            "Viewport Ping",
            "Viewport",
            ShortcutContext::Viewport,
            Some(chord("P")),
            "Viewport ping",
        ));
        assert!(matches!(err, Err(ShortcutError::Conflict { .. })));

        // Non-overlapping specific contexts may share a chord.
        reg.register(ShortcutAction::new(
            "viewport.tool",
            "Viewport Tool",
            "Viewport",
            ShortcutContext::Viewport,
            Some(chord("T")),
            "Viewport tool",
        ))
        .unwrap();
        reg.register(ShortcutAction::new(
            "timeline.tool",
            "Timeline Tool",
            "Timeline",
            ShortcutContext::Timeline,
            Some(chord("T")),
            "Timeline tool",
        ))
        .unwrap();
        assert!(reg.detect_conflicts().is_empty());

        // Lookup resolves per context and falls back to Global.
        assert_eq!(
            reg.lookup(&chord("T"), &ShortcutContext::Viewport)
                .unwrap()
                .id,
            "viewport.tool"
        );
        assert_eq!(
            reg.lookup(&chord("T"), &ShortcutContext::Timeline)
                .unwrap()
                .id,
            "timeline.tool"
        );
        assert_eq!(
            reg.lookup(&chord("P"), &ShortcutContext::Console)
                .unwrap()
                .id,
            "global.ping"
        );

        // Register unchecked with an exact override and verify lookup prefers exact context.
        reg.register_unchecked(ShortcutAction::new(
            "console.ping",
            "Console Ping",
            "Console",
            ShortcutContext::Console,
            Some(chord("P")),
            "Console ping",
        ))
        .unwrap();
        assert_eq!(
            reg.lookup(&chord("P"), &ShortcutContext::Console)
                .unwrap()
                .id,
            "console.ping"
        );
        assert_eq!(reg.detect_conflicts().len(), 1);
    }

    #[test]
    fn rebind_strict_swap_and_force() {
        let mut reg = ShortcutRegistry::new();
        reg.register(ShortcutAction::new(
            "a",
            "Action A",
            "Cat",
            ShortcutContext::Global,
            Some(chord("Ctrl+A")),
            "A",
        ))
        .unwrap();
        reg.register(ShortcutAction::new(
            "b",
            "Action B",
            "Cat",
            ShortcutContext::Global,
            Some(chord("Ctrl+B")),
            "B",
        ))
        .unwrap();

        // Strict rebind rejects conflict.
        assert!(matches!(
            reg.rebind("a", Some(chord("Ctrl+B"))),
            Err(ShortcutError::Conflict { .. })
        ));

        // Self-rebind is allowed.
        let prev = reg.rebind("a", Some(chord("Ctrl+A"))).unwrap();
        assert_eq!(prev, Some(chord("Ctrl+A")));

        // Swap exchanges chords cleanly.
        let swapped = reg.rebind_swap("a", chord("Ctrl+B")).unwrap();
        assert_eq!(swapped.as_deref(), Some("b"));
        assert_eq!(reg.get("a").unwrap().current_chord, Some(chord("Ctrl+B")));
        assert_eq!(reg.get("b").unwrap().current_chord, Some(chord("Ctrl+A")));

        // Force unbinds the conflicting action.
        let cleared = reg.rebind_force("b", Some(chord("Ctrl+B"))).unwrap();
        assert_eq!(cleared, vec!["a".to_string()]);
        assert_eq!(reg.get("a").unwrap().current_chord, None);
        assert_eq!(reg.get("b").unwrap().current_chord, Some(chord("Ctrl+B")));
    }

    #[test]
    fn reset_and_json_overrides_roundtrip() {
        let mut reg = ShortcutRegistry::with_defaults();
        reg.rebind("file.save", Some(chord("Ctrl+Alt+S"))).unwrap();
        reg.rebind("help.cheat_sheet", None).unwrap();

        assert_eq!(reg.modified_bindings().len(), 2);
        let json = reg.to_overrides_json().unwrap();

        let mut fresh = ShortcutRegistry::with_defaults();
        fresh.apply_overrides_json(&json).unwrap();
        assert_eq!(
            fresh.get("file.save").unwrap().current_chord,
            Some(chord("Ctrl+Alt+S"))
        );
        assert_eq!(fresh.get("help.cheat_sheet").unwrap().current_chord, None);

        fresh.reset_action("file.save").unwrap();
        assert_eq!(
            fresh.get("file.save").unwrap().current_chord,
            Some(chord("Ctrl+S"))
        );

        fresh.reset_all();
        assert!(fresh.modified_bindings().is_empty());
    }

    #[test]
    fn markdown_cheat_sheet_export_and_escaping() {
        let mut reg = ShortcutRegistry::new();
        reg.register(ShortcutAction::new(
            "a",
            "Play | Pause",
            "Playback",
            ShortcutContext::Global,
            Some(chord("Alt+Meta+P")),
            "Toggle playback | audio",
        ))
        .unwrap();
        reg.register(ShortcutAction::new(
            "b",
            "Unbound Action",
            "Playback",
            ShortcutContext::Global,
            None,
            "No key assigned",
        ))
        .unwrap();

        let md_default = reg.export_markdown_cheat_sheet();
        assert!(md_default.contains("# Keyboard Shortcuts"));
        assert!(md_default.contains("## Playback"));
        assert!(md_default.contains("Play \\| Pause"));
        assert!(md_default.contains("`Alt+Meta+P`"));
        assert!(md_default.contains("Toggle playback \\| audio"));
        assert!(md_default.contains("_Unbound_"));

        let md_mac = reg.export_markdown_cheat_sheet_for_platform(true, false);
        assert!(md_mac.contains("`Opt+Cmd+P`"));
        assert!(!md_mac.contains("Unbound Action"));
    }
}
