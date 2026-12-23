use std::collections::BTreeMap;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;

use anyhow::{Context as _, Result, bail, ensure};
use cairn_base::gamepad::DeadzoneConfig;
use cairn_base::input_actions::{
    AxisBinding, AxisSource, InputBindingMap, InputChord, InputCode, RebindError,
};
use serde::{Deserialize, Serialize};

use super::{BUTTONS, PAD_AXES};

const VERSION: u32 = 1;
const MAX_BYTES: u64 = 256 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    KeyboardMouse,
    Gamepad,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Context {
    Gameplay,
    Ui,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Maps {
    gameplay: InputBindingMap,
    ui: InputBindingMap,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    active: Profile,
    keyboard_mouse: Maps,
    gamepad: Maps,
    stick: DeadzoneConfig,
}

/// Validated, persistent preferences. The UI state and pressed controls are transient.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings(Document);

impl Default for Settings {
    fn default() -> Self {
        Self(Document {
            version: VERSION,
            active: Profile::KeyboardMouse,
            keyboard_mouse: defaults(Profile::KeyboardMouse),
            gamepad: defaults(Profile::Gamepad),
            stick: DeadzoneConfig::default(),
        })
    }
}

impl Settings {
    pub fn active(&self) -> Profile {
        self.0.active
    }

    pub fn select(&mut self, profile: Profile) {
        self.0.active = profile;
    }

    pub fn stick(&self) -> DeadzoneConfig {
        self.0.stick
    }

    pub fn set_stick(&mut self, config: DeadzoneConfig) -> Result<()> {
        validate_stick(config)?;
        self.0.stick = config;
        Ok(())
    }

    /// Use the map's find_chord_conflicts / find_axis_conflicts for a UI preview.
    pub fn map(&self, profile: Profile, context: Context) -> &InputBindingMap {
        let maps = match profile {
            Profile::KeyboardMouse => &self.0.keyboard_mouse,
            Profile::Gamepad => &self.0.gamepad,
        };
        match context {
            Context::Gameplay => &maps.gameplay,
            Context::Ui => &maps.ui,
        }
    }

    /// Apply a batch atomically. Native rebind errors retain their conflict details.
    /// A final check also covers unchecked bind_axis/bind_action, swaps and imports.
    pub fn edit<T>(
        &mut self,
        profile: Profile,
        context: Context,
        change: impl FnOnce(&mut InputBindingMap) -> Result<T, RebindError>,
    ) -> Result<T> {
        let mut candidate = self.map(profile, context).clone();
        let output = change(&mut candidate)?;
        validate_map(profile, &candidate)?;
        let maps = match profile {
            Profile::KeyboardMouse => &mut self.0.keyboard_mouse,
            Profile::Gamepad => &mut self.0.gamepad,
        };
        match context {
            Context::Gameplay => maps.gameplay = candidate,
            Context::Ui => maps.ui = candidate,
        }
        Ok(output)
    }

    pub fn from_json(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "input settings exceed {MAX_BYTES} bytes"
        );
        let settings = Self(serde_json::from_slice(bytes)?);
        ensure!(
            settings.0.version == VERSION,
            "unsupported input settings version {}",
            settings.0.version
        );
        validate_stick(settings.stick())?;
        for profile in [Profile::KeyboardMouse, Profile::Gamepad] {
            for context in [Context::Gameplay, Context::Ui] {
                validate_map(profile, settings.map(profile, context))
                    .with_context(|| format!("invalid {profile:?} {context:?} map"))?;
            }
        }
        Ok(settings)
    }

    pub fn to_json(&self) -> Result<Vec<u8>> {
        let bytes = serde_json::to_vec_pretty(&self.0)?;
        ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "input settings exceed {MAX_BYTES} bytes"
        );
        Ok(bytes)
    }

    /// Missing preferences use defaults. An unreadable or corrupt file is left intact.
    pub fn load_or_default(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(|| format!("open {}", path.display())),
        };
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        Self::from_json(&bytes).with_context(|| format!("load {}", path.display()))
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        cairn_base::atomic_write(path.as_ref(), &self.to_json()?)
    }
}

fn validate_stick(config: DeadzoneConfig) -> Result<()> {
    // Reject values that the base filter would silently adjust.
    ensure!(
        (0.0..=0.999).contains(&config.inner)
            && (config.inner + 0.0001..=1.0).contains(&config.outer)
            && config.curve.is_finite()
            && config.curve > 0.0,
        "invalid stick dead zone or response curve"
    );
    Ok(())
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.trim() == name && !name.chars().any(char::is_control)
}

fn validate_map(profile: Profile, map: &InputBindingMap) -> Result<()> {
    // Deserializing InputChord bypasses its normalizing constructor.
    let mut used = BTreeMap::new();
    let mut claim = |owner: &str, chord: &InputChord, analog: bool| -> Result<()> {
        ensure!(
            !chord.is_empty() && chord.codes().windows(2).all(|pair| pair[0] < pair[1]),
            "{owner} has an empty or noncanonical chord"
        );
        for code in chord.codes() {
            let supported = match (profile, analog, code) {
                (
                    Profile::KeyboardMouse,
                    false,
                    InputCode::Key(name) | InputCode::MouseButton(name),
                )
                | (Profile::KeyboardMouse, true, InputCode::MouseAxis(name)) => valid_name(name),
                (Profile::Gamepad, false, InputCode::GamepadButton(name)) => {
                    BUTTONS.iter().any(|(_, button)| name == button)
                }
                (Profile::Gamepad, true, InputCode::GamepadAxis(name)) => {
                    PAD_AXES.contains(&name.as_str())
                }
                _ => false,
            };
            ensure!(supported, "invalid {profile:?} input {code:?} for {owner}");
        }
        // The adapter also emits a digital press from each analog trigger.
        // Both spellings address the same physical control in this scope.
        let physical = match chord.codes() {
            [InputCode::GamepadAxis(name)]
                if matches!(name.as_str(), "LeftTrigger" | "RightTrigger") =>
            {
                InputChord::single(InputCode::gamepad_button(name))
            }
            _ => chord.clone(),
        };
        if let Some(first) = used.insert(physical, owner.to_owned()) {
            bail!(
                "binding conflict between {first} and {owner} on {:?}",
                chord.codes()
            );
        }
        Ok(())
    };
    for action in map.action_names() {
        ensure!(
            valid_name(action) && !map.action_bindings(action).is_empty(),
            "invalid or empty action {action:?}"
        );
        for binding in map.action_bindings(action) {
            claim(action, &binding.chord, false)?;
        }
    }
    for axis in map.axis_names() {
        let binding = map
            .axis_binding(axis)
            .expect("axis_names returns registered axes");
        ensure!(
            valid_name(axis) && !binding.sources.is_empty(),
            "invalid or empty axis {axis:?}"
        );
        let modifiers = |deadzone: f32, sensitivity: f32| {
            ensure!(
                (0.0..1.0).contains(&deadzone) && sensitivity.is_finite() && sensitivity >= 0.0,
                "invalid modifiers on {axis}"
            );
            Ok::<_, anyhow::Error>(())
        };
        modifiers(binding.deadzone, binding.sensitivity)?;
        for source in &binding.sources {
            match source {
                AxisSource::Analog {
                    code,
                    deadzone,
                    sensitivity,
                    ..
                } => {
                    modifiers(*deadzone, *sensitivity)?;
                    claim(axis, &InputChord::single(code.clone()), true)?;
                }
                AxisSource::Composite {
                    negative,
                    positive,
                    sensitivity,
                    ..
                } => {
                    modifiers(0.0, *sensitivity)?;
                    claim(axis, negative, false)?;
                    claim(axis, positive, false)?;
                }
            }
        }
    }
    Ok(())
}

fn defaults(profile: Profile) -> Maps {
    let mut gameplay = InputBindingMap::new();
    let mut ui = InputBindingMap::new();
    let bind = |map: &mut InputBindingMap, action: &str, code| {
        map.bind_action(action, InputChord::single(code))
            .expect("one input");
    };
    let pair = |neg, pos| AxisSource::composite(InputChord::single(neg), InputChord::single(pos));
    let key = |name: &str| InputCode::key(name);
    let pad = |name: &str| InputCode::gamepad_button(name);
    let stick = |name: &str| AxisSource::analog(InputCode::gamepad_axis(name));

    match profile {
        Profile::KeyboardMouse => {
            bind(&mut gameplay, "jump", key("Space"));
            bind(&mut gameplay, "pause", key("Escape"));
            bind(&mut gameplay, "fire", InputCode::mouse_button("Left"));
            bind(&mut gameplay, "look", InputCode::mouse_button("Right"));
            bind(&mut ui, "confirm", key("Enter"));
            bind(&mut ui, "confirm", InputCode::mouse_button("Left"));
            bind(&mut ui, "cancel", key("Escape"));
            gameplay.bind_axis("move_x", AxisBinding::new(vec![pair(key("A"), key("D"))]));
            gameplay.bind_axis("move_y", AxisBinding::new(vec![pair(key("S"), key("W"))]));
            ui.bind_axis(
                "nav_x",
                AxisBinding::new(vec![pair(key("ArrowLeft"), key("ArrowRight"))]),
            );
            ui.bind_axis(
                "nav_y",
                AxisBinding::new(vec![pair(key("ArrowDown"), key("ArrowUp"))]),
            );
            for (name, delta) in [("look_x", "DeltaX"), ("look_y", "DeltaY")] {
                gameplay.bind_axis(
                    name,
                    AxisBinding::new(vec![AxisSource::analog(InputCode::mouse_axis(delta))])
                        .with_clamp(false),
                );
            }
        }
        Profile::Gamepad => {
            bind(&mut gameplay, "jump", pad("South"));
            bind(&mut gameplay, "pause", pad("Start"));
            bind(&mut gameplay, "fire", pad("RightTrigger"));
            bind(&mut ui, "confirm", pad("South"));
            bind(&mut ui, "cancel", pad("East"));
            bind(&mut ui, "cancel", pad("Start"));
            for (movement, nav, axis, neg, pos) in [
                ("move_x", "nav_x", "LeftX", "DPadLeft", "DPadRight"),
                ("move_y", "nav_y", "LeftY", "DPadDown", "DPadUp"),
            ] {
                let binding = AxisBinding::new(vec![stick(axis), pair(pad(neg), pad(pos))]);
                gameplay.bind_axis(movement, binding.clone());
                ui.bind_axis(nav, binding);
            }
            gameplay.bind_axis("look_x", AxisBinding::new(vec![stick("RightX")]));
            gameplay.bind_axis(
                "look_y",
                AxisBinding::new(vec![stick("RightY")]).with_invert(true),
            );
        }
    }
    Maps { gameplay, ui }
}
