//! Screen navigation stack with modal input-blocking semantics.

use serde::{Deserialize, Serialize};

/// A single entry on the [`UiScreens`] navigation stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenEntry {
    /// Identifier of the screen (for example `"main_menu"`, `"hud"`, or `"pause"`).
    pub id: String,
    /// When `true`, this screen blocks input from reaching lower screens or gameplay.
    pub modal: bool,
}

impl ScreenEntry {
    /// Creates a new screen entry with an explicit `modal` flag.
    pub fn new(id: impl Into<String>, modal: bool) -> Self {
        Self {
            id: id.into(),
            modal,
        }
    }

    /// Creates a non-modal screen entry.
    pub fn normal(id: impl Into<String>) -> Self {
        Self::new(id, false)
    }

    /// Creates a modal screen entry.
    pub fn modal(id: impl Into<String>) -> Self {
        Self::new(id, true)
    }
}

/// Stack-based UI screen navigator supporting modal overlays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiScreens {
    stack: Vec<ScreenEntry>,
}

impl UiScreens {
    /// Creates an empty screen navigation stack.
    pub fn new() -> Self {
        Self { stack: Vec::new() }
    }

    /// Creates a navigation stack initialized with a root screen.
    pub fn with_root(entry: ScreenEntry) -> Self {
        Self { stack: vec![entry] }
    }

    /// Pushes a screen onto the top of the stack, making it the active screen.
    pub fn push(&mut self, entry: ScreenEntry) {
        self.stack.push(entry);
    }

    /// Pops and returns the active screen, or `None` if the stack is empty.
    pub fn pop(&mut self) -> Option<ScreenEntry> {
        self.stack.pop()
    }

    /// Replaces the active screen with `entry` and returns the previous screen.
    ///
    /// If the stack is empty, `entry` is pushed as the new active screen and `None` is returned.
    pub fn replace(&mut self, entry: ScreenEntry) -> Option<ScreenEntry> {
        if let Some(top) = self.stack.last_mut() {
            Some(std::mem::replace(top, entry))
        } else {
            self.stack.push(entry);
            None
        }
    }

    /// Removes all screens above the root screen (index `0`) and returns them in push order.
    ///
    /// If the stack has zero or one screen, it is left unchanged and an empty `Vec` is returned.
    pub fn pop_to_root(&mut self) -> Vec<ScreenEntry> {
        if self.stack.len() <= 1 {
            Vec::new()
        } else {
            self.stack.drain(1..).collect()
        }
    }

    /// Removes all screens from the stack.
    pub fn clear(&mut self) {
        self.stack.clear();
    }

    /// Returns the currently active (topmost) screen, if any.
    pub fn active_screen(&self) -> Option<&ScreenEntry> {
        self.stack.last()
    }

    /// Returns the root (bottommost) screen, if any.
    pub fn root(&self) -> Option<&ScreenEntry> {
        self.stack.first()
    }

    /// Returns `true` if any screen currently on the stack has `modal == true`.
    pub fn is_input_blocked_by_modal(&self) -> bool {
        self.stack.iter().any(|entry| entry.modal)
    }

    /// Returns the full stack ordered from root (index `0`) to active screen (last).
    pub fn stack(&self) -> &[ScreenEntry] {
        &self.stack
    }

    /// Returns the number of screens currently on the stack.
    pub fn len(&self) -> usize {
        self.stack.len()
    }

    /// Returns `true` if the stack contains no screens.
    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_stack_defaults() {
        let mut screens = UiScreens::new();
        assert!(screens.is_empty());
        assert_eq!(screens.len(), 0);
        assert_eq!(screens.active_screen(), None);
        assert_eq!(screens.root(), None);
        assert!(!screens.is_input_blocked_by_modal());
        assert_eq!(screens.pop(), None);
        assert!(screens.pop_to_root().is_empty());
    }

    #[test]
    fn push_pop_and_active_screen() {
        let mut screens = UiScreens::with_root(ScreenEntry::normal("main_menu"));
        assert_eq!(screens.len(), 1);
        assert_eq!(screens.active_screen().unwrap().id, "main_menu");
        assert!(!screens.is_input_blocked_by_modal());

        screens.push(ScreenEntry::normal("settings"));
        assert_eq!(screens.len(), 2);
        assert_eq!(screens.active_screen().unwrap().id, "settings");
        assert_eq!(screens.root().unwrap().id, "main_menu");

        let popped = screens.pop().unwrap();
        assert_eq!(popped, ScreenEntry::normal("settings"));
        assert_eq!(screens.active_screen().unwrap().id, "main_menu");
    }

    #[test]
    fn modal_blocks_input_even_below_top() {
        let mut screens = UiScreens::with_root(ScreenEntry::normal("hud"));
        assert!(!screens.is_input_blocked_by_modal());

        screens.push(ScreenEntry::modal("pause"));
        assert!(screens.is_input_blocked_by_modal());

        // Pushing a non-modal screen on top of a modal still keeps input blocked.
        screens.push(ScreenEntry::normal("audio_options"));
        assert_eq!(screens.active_screen().unwrap().id, "audio_options");
        assert!(screens.is_input_blocked_by_modal());

        screens.pop();
        assert!(screens.is_input_blocked_by_modal());

        screens.pop();
        assert!(!screens.is_input_blocked_by_modal());
    }

    #[test]
    fn replace_top_and_empty_stack() {
        let mut screens = UiScreens::new();
        assert_eq!(screens.replace(ScreenEntry::normal("title")), None);
        assert_eq!(screens.len(), 1);
        assert_eq!(screens.active_screen().unwrap().id, "title");

        let prev = screens.replace(ScreenEntry::modal("confirm_exit"));
        assert_eq!(prev, Some(ScreenEntry::normal("title")));
        assert_eq!(screens.len(), 1);
        assert_eq!(screens.active_screen().unwrap().id, "confirm_exit");
        assert!(screens.is_input_blocked_by_modal());

        let prev = screens.replace(ScreenEntry::normal("gameplay"));
        assert_eq!(prev, Some(ScreenEntry::modal("confirm_exit")));
        assert!(!screens.is_input_blocked_by_modal());
    }

    #[test]
    fn pop_to_root_preserves_root_and_clears_modals() {
        let mut screens = UiScreens::with_root(ScreenEntry::normal("hud"));
        screens.push(ScreenEntry::modal("pause"));
        screens.push(ScreenEntry::normal("settings"));
        screens.push(ScreenEntry::modal("confirm_quit"));

        let removed = screens.pop_to_root();
        assert_eq!(
            removed,
            vec![
                ScreenEntry::modal("pause"),
                ScreenEntry::normal("settings"),
                ScreenEntry::modal("confirm_quit"),
            ]
        );
        assert_eq!(screens.len(), 1);
        assert_eq!(screens.active_screen().unwrap().id, "hud");
        assert!(!screens.is_input_blocked_by_modal());

        // Calling pop_to_root again is a no-op.
        assert!(screens.pop_to_root().is_empty());
        assert_eq!(screens.len(), 1);
    }

    #[test]
    fn serde_round_trip() {
        let mut screens = UiScreens::with_root(ScreenEntry::normal("hud"));
        screens.push(ScreenEntry::modal("inventory"));

        let json = serde_json::to_string(&screens).unwrap();
        let decoded: UiScreens = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, screens);
    }
}
