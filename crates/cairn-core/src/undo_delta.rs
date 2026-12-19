//! Generic command-based undo/redo history with a bounded stack.

use std::collections::VecDeque;

/// A reversible command operating on a target state of type `T`.
pub trait EditorCommand<T> {
    /// Applies the command mutation to `target`.
    fn execute(&mut self, target: &mut T);

    /// Reverts the command mutation on `target`.
    fn undo(&mut self, target: &mut T);

    /// Human-readable label describing the command (for UI menus/tooltips).
    fn label(&self) -> &str;
}

/// Bounded undo/redo stack for [`EditorCommand`] instances operating on `T`.
pub struct CommandHistory<T> {
    undo_stack: VecDeque<Box<dyn EditorCommand<T>>>,
    redo_stack: Vec<Box<dyn EditorCommand<T>>>,
    max_depth: usize,
}

impl<T> CommandHistory<T> {
    /// Default maximum number of commands retained on the undo stack.
    pub const DEFAULT_MAX_DEPTH: usize = 128;

    /// Creates a new empty `CommandHistory` retaining at most `max_depth` undo entries.
    ///
    /// A `max_depth` of `0` executes commands without recording them.
    pub fn new(max_depth: usize) -> Self {
        Self {
            undo_stack: VecDeque::with_capacity(max_depth.min(Self::DEFAULT_MAX_DEPTH)),
            redo_stack: Vec::new(),
            max_depth,
        }
    }

    /// Executes `cmd` against `target`, clears the redo stack, and records it for undo.
    ///
    /// If the undo stack is already at `max_depth`, the oldest command is evicted.
    pub fn push_exec<C: EditorCommand<T> + 'static>(&mut self, cmd: C, target: &mut T) {
        self.push_exec_boxed(Box::new(cmd), target);
    }

    /// Executes a pre-boxed command against `target`, clears the redo stack, and records it.
    ///
    /// If the undo stack is already at `max_depth`, the oldest command is evicted.
    pub fn push_exec_boxed(&mut self, mut cmd: Box<dyn EditorCommand<T>>, target: &mut T) {
        cmd.execute(target);
        self.redo_stack.clear();
        if self.max_depth == 0 {
            return;
        }
        if self.undo_stack.len() == self.max_depth {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(cmd);
    }

    /// Undoes the most recent command on `target`, returning its label if one was undone.
    pub fn undo(&mut self, target: &mut T) -> Option<&str> {
        let mut cmd = self.undo_stack.pop_back()?;
        cmd.undo(target);
        self.redo_stack.push(cmd);
        self.redo_stack.last().map(|c| c.label())
    }

    /// Redoes the most recently undone command on `target`, returning its label if one was redone.
    pub fn redo(&mut self, target: &mut T) -> Option<&str> {
        let mut cmd = self.redo_stack.pop()?;
        cmd.execute(target);
        self.undo_stack.push_back(cmd);
        self.undo_stack.back().map(|c| c.label())
    }

    /// Returns `true` if there is at least one command available to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Returns `true` if there is at least one command available to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Returns the number of commands currently on the undo stack.
    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    /// Returns the number of commands currently on the redo stack.
    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    /// Returns the maximum number of commands retained on the undo stack.
    pub fn max_depth(&self) -> usize {
        self.max_depth
    }

    /// Returns the label of the next command that would be undone, if any.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo_stack.back().map(|c| c.label())
    }

    /// Returns the label of the next command that would be redone, if any.
    pub fn redo_label(&self) -> Option<&str> {
        self.redo_stack.last().map(|c| c.label())
    }

    /// Removes all commands from both the undo and redo stacks.
    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }
}

impl<T> Default for CommandHistory<T> {
    fn default() -> Self {
        Self::new(Self::DEFAULT_MAX_DEPTH)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct AddCommand {
        delta: i32,
        label: String,
    }

    impl AddCommand {
        fn new(delta: i32) -> Self {
            Self {
                delta,
                label: format!("Add {delta}"),
            }
        }
    }

    impl EditorCommand<i32> for AddCommand {
        fn execute(&mut self, target: &mut i32) {
            *target += self.delta;
        }

        fn undo(&mut self, target: &mut i32) {
            *target -= self.delta;
        }

        fn label(&self) -> &str {
            &self.label
        }
    }

    struct SetTextCommand {
        new_value: String,
        prev_value: Option<String>,
    }

    impl SetTextCommand {
        fn new(new_value: impl Into<String>) -> Self {
            Self {
                new_value: new_value.into(),
                prev_value: None,
            }
        }
    }

    impl EditorCommand<String> for SetTextCommand {
        fn execute(&mut self, target: &mut String) {
            self.prev_value = Some(std::mem::replace(target, self.new_value.clone()));
        }

        fn undo(&mut self, target: &mut String) {
            if let Some(prev) = self.prev_value.take() {
                *target = prev;
            }
        }

        fn label(&self) -> &str {
            "Set Text"
        }
    }

    #[test]
    fn push_exec_undo_redo_roundtrip() {
        let mut value = 0;
        let mut history = CommandHistory::new(16);

        assert!(!history.can_undo());
        assert!(!history.can_redo());
        assert_eq!(history.undo(&mut value), None);
        assert_eq!(history.redo(&mut value), None);

        history.push_exec(AddCommand::new(5), &mut value);
        history.push_exec(AddCommand::new(3), &mut value);
        assert_eq!(value, 8);
        assert!(history.can_undo());
        assert!(!history.can_redo());
        assert_eq!(history.undo_len(), 2);
        assert_eq!(history.undo_label(), Some("Add 3"));

        assert_eq!(history.undo(&mut value), Some("Add 3"));
        assert_eq!(value, 5);
        assert!(history.can_undo());
        assert!(history.can_redo());
        assert_eq!(history.redo_label(), Some("Add 3"));

        assert_eq!(history.undo(&mut value), Some("Add 5"));
        assert_eq!(value, 0);
        assert!(!history.can_undo());
        assert_eq!(history.redo_len(), 2);

        assert_eq!(history.redo(&mut value), Some("Add 5"));
        assert_eq!(value, 5);
        assert_eq!(history.redo(&mut value), Some("Add 3"));
        assert_eq!(value, 8);
        assert!(!history.can_redo());
        assert_eq!(history.redo(&mut value), None);
    }

    #[test]
    fn push_exec_clears_redo_stack() {
        let mut value = 10;
        let mut history = CommandHistory::default();

        history.push_exec(AddCommand::new(1), &mut value);
        history.push_exec(AddCommand::new(2), &mut value);
        assert_eq!(history.undo(&mut value), Some("Add 2"));
        assert!(history.can_redo());

        history.push_exec(AddCommand::new(100), &mut value);
        assert_eq!(value, 111);
        assert!(!history.can_redo());
        assert_eq!(history.redo_len(), 0);
        assert_eq!(history.undo_len(), 2);
    }

    #[test]
    fn bounded_stack_evicts_oldest() {
        let mut value = 0;
        let mut history = CommandHistory::new(2);

        history.push_exec(AddCommand::new(1), &mut value);
        history.push_exec(AddCommand::new(2), &mut value);
        history.push_exec(AddCommand::new(4), &mut value);
        assert_eq!(value, 7);
        assert_eq!(history.undo_len(), 2);
        assert_eq!(history.max_depth(), 2);

        assert_eq!(history.undo(&mut value), Some("Add 4"));
        assert_eq!(value, 3);
        assert_eq!(history.undo(&mut value), Some("Add 2"));
        assert_eq!(value, 1);
        assert_eq!(history.undo(&mut value), None);
        assert_eq!(value, 1);
    }

    #[test]
    fn zero_capacity_executes_without_recording() {
        let mut value = 0;
        let mut history = CommandHistory::new(0);

        history.push_exec(AddCommand::new(7), &mut value);
        assert_eq!(value, 7);
        assert!(!history.can_undo());
        assert!(!history.can_redo());
        assert_eq!(history.undo_len(), 0);
    }

    #[test]
    fn stateful_command_captures_previous_value_and_clear() {
        let mut text = String::from("hello");
        let mut history = CommandHistory::new(4);

        history.push_exec_boxed(Box::new(SetTextCommand::new("world")), &mut text);
        assert_eq!(text, "world");
        assert_eq!(history.undo(&mut text), Some("Set Text"));
        assert_eq!(text, "hello");
        assert_eq!(history.redo(&mut text), Some("Set Text"));
        assert_eq!(text, "world");

        history.clear();
        assert!(!history.can_undo());
        assert!(!history.can_redo());
        assert_eq!(history.undo_len(), 0);
        assert_eq!(history.redo_len(), 0);
    }
}
