//! Lightweight `AnimatorStateMachine` for driving clip transitions from runtime parameters.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TransitionCondition {
    FloatGreater { param: String, threshold: f32 },
    FloatLess { param: String, threshold: f32 },
    BoolEquals { param: String, expected: bool },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateTransition {
    pub from: String,
    pub to: String,
    pub condition: TransitionCondition,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AnimatorStateMachine {
    pub current_state: String,
    pub floats: BTreeMap<String, f32>,
    pub bools: BTreeMap<String, bool>,
    pub transitions: Vec<StateTransition>,
}

impl AnimatorStateMachine {
    pub fn new(initial_state: impl Into<String>) -> Self {
        Self {
            current_state: initial_state.into(),
            floats: BTreeMap::new(),
            bools: BTreeMap::new(),
            transitions: Vec::new(),
        }
    }

    pub fn set_float(&mut self, name: impl Into<String>, value: f32) {
        self.floats.insert(name.into(), value);
    }

    pub fn set_bool(&mut self, name: impl Into<String>, value: bool) {
        self.bools.insert(name.into(), value);
    }

    pub fn add_transition(
        &mut self,
        from: impl Into<String>,
        to: impl Into<String>,
        condition: TransitionCondition,
    ) {
        self.transitions.push(StateTransition {
            from: from.into(),
            to: to.into(),
            condition,
        });
    }

    /// Evaluates outgoing transitions from `current_state` and returns `true` if state changed.
    pub fn tick(&mut self) -> bool {
        for tr in &self.transitions {
            if tr.from != self.current_state {
                continue;
            }
            let matched = match &tr.condition {
                TransitionCondition::FloatGreater { param, threshold } => {
                    self.floats.get(param).is_some_and(|v| *v > *threshold)
                }
                TransitionCondition::FloatLess { param, threshold } => {
                    self.floats.get(param).is_some_and(|v| *v < *threshold)
                }
                TransitionCondition::BoolEquals { param, expected } => {
                    self.bools.get(param).is_some_and(|v| *v == *expected)
                }
            };
            if matched {
                self.current_state = tr.to.clone();
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animator_state_machine_transitions_on_speed_and_jump() {
        let mut sm = AnimatorStateMachine::new("Idle");
        sm.add_transition(
            "Idle",
            "Run",
            TransitionCondition::FloatGreater {
                param: "speed".into(),
                threshold: 0.1,
            },
        );
        sm.add_transition(
            "Run",
            "Jump",
            TransitionCondition::BoolEquals {
                param: "grounded".into(),
                expected: false,
            },
        );

        assert!(!sm.tick());
        sm.set_float("speed", 3.2);
        assert!(sm.tick());
        assert_eq!(sm.current_state, "Run");

        sm.set_bool("grounded", false);
        assert!(sm.tick());
        assert_eq!(sm.current_state, "Jump");
    }
}
