//! Profile and context routing on top of Cairn's existing physical input maps.
//! Keep a Router per player. Read a complete snapshot once per simulation tick.

mod settings;
pub use settings::{Context, Profile, Settings};

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use cairn_base::gamepad::{DeadzoneConfig, GamepadButton, GamepadState};
use cairn_base::input_actions::{InputCode, InputSnapshot};

use crate::PlayInput;

#[cfg(test)]
mod tests;

// The strings are part of the on-disk format. Do not depend on Debug formatting.
const BUTTONS: [(GamepadButton, &str); GamepadButton::ALL.len()] = {
    use GamepadButton::*;
    [
        (South, "South"),
        (East, "East"),
        (West, "West"),
        (North, "North"),
        (LeftBumper, "LeftBumper"),
        (RightBumper, "RightBumper"),
        (LeftTrigger, "LeftTrigger"),
        (RightTrigger, "RightTrigger"),
        (Select, "Select"),
        (Start, "Start"),
        (LeftStick, "LeftStick"),
        (RightStick, "RightStick"),
        (DPadUp, "DPadUp"),
        (DPadDown, "DPadDown"),
        (DPadLeft, "DPadLeft"),
        (DPadRight, "DPadRight"),
        (Guide, "Guide"),
    ]
};

const PAD_AXES: [&str; 6] = [
    "LeftX",
    "LeftY",
    "RightX",
    "RightY",
    "LeftTrigger",
    "RightTrigger",
];

fn pad_snapshot(pad: &GamepadState, stick: DeadzoneConfig) -> InputSnapshot {
    let mut snapshot = InputSnapshot::new();
    if !pad.connected {
        return snapshot;
    }
    // One radial filter, with settings owned by the player, before mapping components.
    let left = stick.apply(pad.left_stick_raw);
    let right = stick.apply(pad.right_stick_raw);
    let trigger = |value: f32| {
        if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let values = [
        left.x,
        left.y,
        right.x,
        right.y,
        trigger(pad.left_trigger),
        trigger(pad.right_trigger),
    ];
    for (axis, value) in PAD_AXES.into_iter().zip(values) {
        snapshot.set_axis(InputCode::gamepad_axis(axis), value);
    }
    for (button, name) in BUTTONS {
        let analog_down = match button {
            GamepadButton::LeftTrigger => trigger(pad.left_trigger) >= 0.5,
            GamepadButton::RightTrigger => trigger(pad.right_trigger) >= 0.5,
            _ => false,
        };
        if pad.pressed(button) || analog_down {
            snapshot.press(InputCode::gamepad_button(name));
        }
    }
    snapshot
}

/// Actions and axes for one scope. Edges are computed after combining alternative bindings.
#[derive(Clone, Debug)]
pub struct Frame {
    profile: Profile,
    context: Context,
    held: BTreeSet<String>,
    previous: BTreeSet<String>,
    axes: BTreeMap<String, f32>,
}

impl Frame {
    pub fn held(&self, action: &str) -> bool {
        self.held.contains(action)
    }

    pub fn just_pressed(&self, action: &str) -> bool {
        self.held(action) && !self.previous.contains(action)
    }

    pub fn just_released(&self, action: &str) -> bool {
        self.previous.contains(action) && !self.held(action)
    }

    pub fn axis(&self, name: &str) -> f32 {
        self.axes.get(name).copied().unwrap_or(0.0)
    }

    /// The current PlaySession accepts digital movement and per-tick look deltas.
    /// UI frames must never advance the gameplay simulation through this adapter.
    pub fn play_input(&self, dt: f32) -> Option<PlayInput> {
        if self.context == Context::Ui {
            return None;
        }
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        let x = self.axis("move_x");
        let y = self.axis("move_y");
        let look = |axis| {
            let value = self.axis(axis);
            match self.profile {
                Profile::KeyboardMouse if self.held("look") => value,
                Profile::KeyboardMouse => 0.0,
                Profile::Gamepad => {
                    let delta = value * 600.0 * dt;
                    if delta.is_finite() { delta } else { 0.0 }
                }
            }
        };
        Some(PlayInput {
            forward: y > 0.2,
            backward: y < -0.2,
            left: x < -0.2,
            right: x > 0.2,
            jump: self.just_pressed("jump"),
            look_dx: look("look_x"),
            look_dy: look("look_y"),
            dt,
        })
    }
}

#[derive(Default, Debug)]
pub struct Router {
    frame: Option<Frame>,
    previous_controls: BTreeSet<InputCode>,
    blocked: BTreeSet<InputCode>,
}

impl Router {
    /// Pass both devices even when only one profile is selected. On a route change,
    /// held buttons stay blocked until released, while fresh presses work immediately.
    pub fn sample(
        &mut self,
        settings: &Settings,
        context: Context,
        keyboard_mouse: &InputSnapshot,
        pad: &GamepadState,
    ) -> &Frame {
        let profile = settings.active();
        let previous = match self.frame.take() {
            Some(frame) if (frame.profile, frame.context) == (profile, context) => frame.held,
            Some(_) => {
                self.blocked = std::mem::take(&mut self.previous_controls);
                BTreeSet::new()
            }
            None => BTreeSet::new(),
        };
        let gamepad = pad_snapshot(pad, settings.stick());
        self.previous_controls
            .clone_from(keyboard_mouse.pressed_codes());
        self.previous_controls
            .extend(gamepad.pressed_codes().iter().cloned());
        self.blocked
            .retain(|code| self.previous_controls.contains(code));

        let mut snapshot = match profile {
            Profile::KeyboardMouse => Cow::Borrowed(keyboard_mouse),
            Profile::Gamepad => Cow::Owned(gamepad),
        };
        for code in &self.blocked {
            if snapshot.is_pressed(code) {
                snapshot.to_mut().release(code);
            }
        }
        let map = settings.map(profile, context);
        let held = map.matched_actions(&snapshot);
        let axes = map
            .axis_names()
            .map(|name| {
                let value = map.axis_value(name, &snapshot);
                (name.to_owned(), if value.is_finite() { value } else { 0.0 })
            })
            .collect();
        self.frame.insert(Frame {
            profile,
            context,
            held,
            previous,
            axes,
        })
    }
}
