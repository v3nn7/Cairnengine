//! Action and axis input binding map with deadzone, invert, chord matching,
//! rebind conflict checking, and serde serialization.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Logical identifier for a physical input control across devices.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", content = "name")]
pub enum InputCode {
    /// Keyboard key (for example `"W"`, `"Space"`, `"ControlLeft"`).
    Key(String),
    /// Mouse button (for example `"Left"`, `"Right"`, `"Middle"`).
    MouseButton(String),
    /// Gamepad digital button (for example `"South"`, `"LeftBumper"`).
    GamepadButton(String),
    /// Gamepad analog axis (for example `"LeftX"`, `"RightTrigger"`).
    GamepadAxis(String),
    /// Mouse analog axis (for example `"DeltaX"`, `"WheelY"`).
    MouseAxis(String),
}

impl InputCode {
    /// Creates a keyboard key code.
    pub fn key(name: impl Into<String>) -> Self {
        Self::Key(name.into())
    }

    /// Creates a mouse button code.
    pub fn mouse_button(name: impl Into<String>) -> Self {
        Self::MouseButton(name.into())
    }

    /// Creates a gamepad button code.
    pub fn gamepad_button(name: impl Into<String>) -> Self {
        Self::GamepadButton(name.into())
    }

    /// Creates a gamepad analog axis code.
    pub fn gamepad_axis(name: impl Into<String>) -> Self {
        Self::GamepadAxis(name.into())
    }

    /// Creates a mouse analog axis code.
    pub fn mouse_axis(name: impl Into<String>) -> Self {
        Self::MouseAxis(name.into())
    }
}

/// Normalized set of simultaneous inputs forming a single trigger or chord.
///
/// Codes are deduplicated and sorted on construction so chord equality,
/// hashing, and conflict checks are order-independent.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct InputChord {
    codes: Vec<InputCode>,
}

impl InputChord {
    /// Builds a normalized chord from any iterator of [`InputCode`] values.
    pub fn new(codes: impl IntoIterator<Item = InputCode>) -> Self {
        let unique: BTreeSet<InputCode> = codes.into_iter().collect();
        Self {
            codes: unique.into_iter().collect(),
        }
    }

    /// Builds a single-input chord.
    pub fn single(code: InputCode) -> Self {
        Self { codes: vec![code] }
    }

    /// Returns the sorted, deduplicated input codes in this chord.
    pub fn codes(&self) -> &[InputCode] {
        &self.codes
    }

    /// Returns `true` if this chord contains no input codes.
    pub fn is_empty(&self) -> bool {
        self.codes.is_empty()
    }

    /// Returns the number of distinct input codes in this chord.
    pub fn len(&self) -> usize {
        self.codes.len()
    }

    /// Returns `true` if every code in this chord is currently present in `active`.
    pub fn is_active(&self, active: &BTreeSet<InputCode>) -> bool {
        !self.codes.is_empty() && self.codes.iter().all(|code| active.contains(code))
    }

    /// Returns `true` if `other` contains every code in `self` and at least one more.
    pub fn is_strict_subset_of(&self, other: &InputChord) -> bool {
        self.codes.len() < other.codes.len()
            && self.codes.iter().all(|code| other.codes.contains(code))
    }
}

/// A single trigger binding attached to a logical action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionBinding {
    /// Required input chord to trigger the action.
    pub chord: InputChord,
}

impl ActionBinding {
    /// Creates a new action binding for `chord`.
    pub fn new(chord: InputChord) -> Self {
        Self { chord }
    }
}

/// Source contributing a value to a logical input axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum AxisSource {
    /// Reads a continuous analog input (stick, trigger, mouse delta).
    Analog {
        /// Analog input control to sample.
        code: InputCode,
        /// Per-source radial/linear deadzone in `[0.0, 1.0)`.
        #[serde(default)]
        deadzone: f32,
        /// Multiplier applied after deadzone rescaling.
        #[serde(default = "default_sensitivity")]
        sensitivity: f32,
        /// Negates this source's contribution when `true`.
        #[serde(default)]
        invert: bool,
    },
    /// Converts a pair of digital chords into a `-1.0 / 0.0 / +1.0` axis value.
    Composite {
        /// Chord contributing `-1.0` while active.
        negative: InputChord,
        /// Chord contributing `+1.0` while active.
        positive: InputChord,
        /// Multiplier applied to the combined digital direction.
        #[serde(default = "default_sensitivity")]
        sensitivity: f32,
        /// Negates this source's contribution when `true`.
        #[serde(default)]
        invert: bool,
    },
}

const fn default_sensitivity() -> f32 {
    1.0
}

const fn default_clamp() -> bool {
    true
}

impl AxisSource {
    /// Creates an analog axis source with default sensitivity (`1.0`), no deadzone, and no invert.
    pub fn analog(code: InputCode) -> Self {
        Self::Analog {
            code,
            deadzone: 0.0,
            sensitivity: 1.0,
            invert: false,
        }
    }

    /// Creates a composite digital axis source from negative and positive chords.
    pub fn composite(negative: InputChord, positive: InputChord) -> Self {
        Self::Composite {
            negative,
            positive,
            sensitivity: 1.0,
            invert: false,
        }
    }
}

/// Logical axis binding aggregating one or more analog or composite sources.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxisBinding {
    /// Input sources summed together to compute this axis value.
    pub sources: Vec<AxisSource>,
    /// Axis-level deadzone applied after summing sources, in `[0.0, 1.0)`.
    #[serde(default)]
    pub deadzone: f32,
    /// Axis-level sensitivity multiplier applied after deadzone rescaling.
    #[serde(default = "default_sensitivity")]
    pub sensitivity: f32,
    /// Axis-level inversion applied after sensitivity scaling.
    #[serde(default)]
    pub invert: bool,
    /// When `true`, clamps the final evaluated value to `[-1.0, 1.0]`.
    #[serde(default = "default_clamp")]
    pub clamp: bool,
}

impl Default for AxisBinding {
    fn default() -> Self {
        Self {
            sources: Vec::new(),
            deadzone: 0.0,
            sensitivity: 1.0,
            invert: false,
            clamp: true,
        }
    }
}

impl AxisBinding {
    /// Creates a new axis binding with the given sources and default modifiers.
    pub fn new(sources: Vec<AxisSource>) -> Self {
        Self {
            sources,
            ..Self::default()
        }
    }

    /// Sets the axis-level deadzone.
    pub fn with_deadzone(mut self, deadzone: f32) -> Self {
        self.deadzone = deadzone;
        self
    }

    /// Sets the axis-level sensitivity multiplier.
    pub fn with_sensitivity(mut self, sensitivity: f32) -> Self {
        self.sensitivity = sensitivity;
        self
    }

    /// Sets whether the final axis value is inverted.
    pub fn with_invert(mut self, invert: bool) -> Self {
        self.invert = invert;
        self
    }

    /// Sets whether the final axis value is clamped to `[-1.0, 1.0]`.
    pub fn with_clamp(mut self, clamp: bool) -> Self {
        self.clamp = clamp;
        self
    }
}

/// Describes an existing binding that conflicts with a candidate rebind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindingConflict {
    /// Another action is already bound to the same chord.
    Action {
        /// Name of the conflicting action.
        action: String,
        /// The conflicting chord.
        chord: InputChord,
    },
    /// Another axis composite source is already bound to the same chord.
    CompositeAxis {
        /// Name of the conflicting axis.
        axis: String,
        /// The conflicting chord.
        chord: InputChord,
    },
    /// Another axis analog source is already bound to the same input code.
    AnalogAxis {
        /// Name of the conflicting axis.
        axis: String,
        /// The conflicting analog input code.
        code: InputCode,
    },
}

/// Error returned when a bind or rebind operation is rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebindError {
    /// The supplied chord contained no input codes.
    EmptyChord,
    /// The binding conflicted with one or more existing bindings.
    Conflict(Vec<BindingConflict>),
    /// The referenced axis does not exist in the map.
    UnknownAxis(String),
}

impl fmt::Display for RebindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyChord => write!(f, "cannot bind an empty input chord"),
            Self::Conflict(conflicts) => {
                write!(
                    f,
                    "binding conflicts with {} existing binding(s)",
                    conflicts.len()
                )
            }
            Self::UnknownAxis(name) => write!(f, "unknown axis '{name}'"),
        }
    }
}

impl std::error::Error for RebindError {}

/// Point-in-time hardware input state evaluated against an [`InputBindingMap`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InputSnapshot {
    pressed: BTreeSet<InputCode>,
    axes: BTreeMap<InputCode, f32>,
}

impl InputSnapshot {
    /// Creates an empty input snapshot with no pressed controls or axis values.
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks a digital input code as pressed.
    pub fn press(&mut self, code: InputCode) {
        self.pressed.insert(code);
    }

    /// Marks a digital input code as released.
    pub fn release(&mut self, code: &InputCode) {
        self.pressed.remove(code);
    }

    /// Sets the raw value of an analog input axis.
    pub fn set_axis(&mut self, code: InputCode, value: f32) {
        self.axes.insert(code, value);
    }

    /// Returns `true` if `code` is currently pressed.
    pub fn is_pressed(&self, code: &InputCode) -> bool {
        self.pressed.contains(code)
    }

    /// Returns the raw value for an analog axis, defaulting to `0.0`.
    pub fn axis_raw(&self, code: &InputCode) -> f32 {
        self.axes.get(code).copied().unwrap_or(0.0)
    }

    /// Returns all currently pressed digital input codes.
    pub fn pressed_codes(&self) -> &BTreeSet<InputCode> {
        &self.pressed
    }

    /// Clears all pressed states and analog axis values.
    pub fn clear(&mut self) {
        self.pressed.clear();
        self.axes.clear();
    }
}

/// Applies a symmetric linear deadzone to `value`, rescaling the remaining range to `[0, 1]`.
///
/// Non-finite values return `0.0`. `deadzone` is clamped to `[0.0, 1.0]`; a deadzone
/// of `1.0` always yields `0.0`.
pub fn apply_deadzone(value: f32, deadzone: f32) -> f32 {
    if !value.is_finite() {
        return 0.0;
    }
    let dz = if deadzone.is_finite() {
        deadzone.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let abs = value.abs();
    if abs <= dz || dz >= 1.0 {
        return 0.0;
    }
    value.signum() * ((abs - dz) / (1.0 - dz))
}

/// Serializable map of logical actions and axes to physical input bindings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InputBindingMap {
    actions: BTreeMap<String, Vec<ActionBinding>>,
    axes: BTreeMap<String, AxisBinding>,
}

impl InputBindingMap {
    /// Creates an empty binding map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a chord binding to `action`, ignoring duplicates without conflict checking.
    pub fn bind_action(
        &mut self,
        action: impl Into<String>,
        chord: InputChord,
    ) -> Result<(), RebindError> {
        if chord.is_empty() {
            return Err(RebindError::EmptyChord);
        }
        let binding = ActionBinding::new(chord);
        let list = self.actions.entry(action.into()).or_default();
        if !list.contains(&binding) {
            list.push(binding);
        }
        Ok(())
    }

    /// Replaces all bindings for `action` with `chord` after checking for conflicts.
    ///
    /// Returns the action's previous bindings on success.
    pub fn rebind_action(
        &mut self,
        action: impl Into<String>,
        chord: InputChord,
    ) -> Result<Vec<ActionBinding>, RebindError> {
        if chord.is_empty() {
            return Err(RebindError::EmptyChord);
        }
        let action = action.into();
        let conflicts = self.find_chord_conflicts(&chord, Some(&action));
        if !conflicts.is_empty() {
            return Err(RebindError::Conflict(conflicts));
        }
        let previous = self
            .actions
            .insert(action, vec![ActionBinding::new(chord)])
            .unwrap_or_default();
        Ok(previous)
    }

    /// Replaces the binding at `slot` for `action` (or appends if `slot >= len`) after
    /// checking for conflicts against other actions and composite axes.
    pub fn rebind_action_slot(
        &mut self,
        action: impl Into<String>,
        slot: usize,
        chord: InputChord,
    ) -> Result<Option<ActionBinding>, RebindError> {
        if chord.is_empty() {
            return Err(RebindError::EmptyChord);
        }
        let action = action.into();
        let conflicts = self.find_chord_conflicts(&chord, Some(&action));
        if !conflicts.is_empty() {
            return Err(RebindError::Conflict(conflicts));
        }
        let list = self.actions.entry(action).or_default();
        let replacement = ActionBinding::new(chord);
        if slot < list.len() {
            Ok(Some(std::mem::replace(&mut list[slot], replacement)))
        } else {
            list.push(replacement);
            Ok(None)
        }
    }

    /// Removes all bindings for `action`, returning them if the action existed.
    pub fn unbind_action(&mut self, action: &str) -> Option<Vec<ActionBinding>> {
        self.actions.remove(action)
    }

    /// Removes a specific chord from `action`, returning `true` if it was present.
    pub fn unbind_chord(&mut self, action: &str, chord: &InputChord) -> bool {
        let Some(list) = self.actions.get_mut(action) else {
            return false;
        };
        let before = list.len();
        list.retain(|b| &b.chord != chord);
        list.len() != before
    }

    /// Returns all bindings registered for `action`.
    pub fn action_bindings(&self, action: &str) -> &[ActionBinding] {
        self.actions.get(action).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Returns all registered action names in sorted order.
    pub fn action_names(&self) -> impl Iterator<Item = &str> {
        self.actions.keys().map(String::as_str)
    }

    /// Registers or replaces an axis binding.
    pub fn bind_axis(&mut self, axis: impl Into<String>, binding: AxisBinding) {
        self.axes.insert(axis.into(), binding);
    }

    /// Returns the axis binding for `axis`, if registered.
    pub fn axis_binding(&self, axis: &str) -> Option<&AxisBinding> {
        self.axes.get(axis)
    }

    /// Removes an axis binding, returning it if it existed.
    pub fn unbind_axis(&mut self, axis: &str) -> Option<AxisBinding> {
        self.axes.remove(axis)
    }

    /// Returns all registered axis names in sorted order.
    pub fn axis_names(&self) -> impl Iterator<Item = &str> {
        self.axes.keys().map(String::as_str)
    }

    /// Replaces a source slot on an existing axis after checking for conflicts.
    pub fn rebind_axis_source(
        &mut self,
        axis: &str,
        source_index: usize,
        new_source: AxisSource,
    ) -> Result<Option<AxisSource>, RebindError> {
        if !self.axes.contains_key(axis) {
            return Err(RebindError::UnknownAxis(axis.to_owned()));
        }
        let conflicts = match &new_source {
            AxisSource::Analog { code, .. } => self.find_axis_conflicts(code, Some(axis)),
            AxisSource::Composite {
                negative, positive, ..
            } => {
                if negative.is_empty() || positive.is_empty() {
                    return Err(RebindError::EmptyChord);
                }
                let mut found = self.find_chord_conflicts(negative, None);
                found.extend(self.find_chord_conflicts(positive, None));
                found.retain(
                    |c| !matches!(c, BindingConflict::CompositeAxis { axis: a, .. } if a == axis),
                );
                found
            }
        };
        if !conflicts.is_empty() {
            return Err(RebindError::Conflict(conflicts));
        }
        let binding = self
            .axes
            .get_mut(axis)
            .ok_or_else(|| RebindError::UnknownAxis(axis.to_owned()))?;
        if source_index < binding.sources.len() {
            Ok(Some(std::mem::replace(
                &mut binding.sources[source_index],
                new_source,
            )))
        } else {
            binding.sources.push(new_source);
            Ok(None)
        }
    }

    /// Finds all existing action or composite-axis bindings that exactly match `chord`.
    pub fn find_chord_conflicts(
        &self,
        chord: &InputChord,
        exclude_action: Option<&str>,
    ) -> Vec<BindingConflict> {
        let mut conflicts = Vec::new();
        if chord.is_empty() {
            return conflicts;
        }
        for (action, bindings) in &self.actions {
            if exclude_action == Some(action.as_str()) {
                continue;
            }
            if bindings.iter().any(|b| &b.chord == chord) {
                conflicts.push(BindingConflict::Action {
                    action: action.clone(),
                    chord: chord.clone(),
                });
            }
        }
        for (axis, binding) in &self.axes {
            for source in &binding.sources {
                if let AxisSource::Composite {
                    negative, positive, ..
                } = source
                    && (negative == chord || positive == chord)
                {
                    conflicts.push(BindingConflict::CompositeAxis {
                        axis: axis.clone(),
                        chord: chord.clone(),
                    });
                }
            }
        }
        conflicts
    }

    /// Finds all existing analog axis bindings that reference `code`.
    pub fn find_axis_conflicts(
        &self,
        code: &InputCode,
        exclude_axis: Option<&str>,
    ) -> Vec<BindingConflict> {
        let mut conflicts = Vec::new();
        for (axis, binding) in &self.axes {
            if exclude_axis == Some(axis.as_str()) {
                continue;
            }
            for source in &binding.sources {
                if let AxisSource::Analog { code: existing, .. } = source
                    && existing == code
                {
                    conflicts.push(BindingConflict::AnalogAxis {
                        axis: axis.clone(),
                        code: code.clone(),
                    });
                }
            }
        }
        conflicts
    }

    /// Returns `true` if any chord bound to `action` is currently active in `snapshot`.
    pub fn is_action_active(&self, action: &str, snapshot: &InputSnapshot) -> bool {
        self.action_bindings(action)
            .iter()
            .any(|binding| binding.chord.is_active(snapshot.pressed_codes()))
    }

    /// Returns all currently active actions, resolving chord specificity so that a longer
    /// matching chord suppresses any matching chord that is its strict subset.
    ///
    /// For example, if `"Ctrl+S"` and `"S"` are both bound and both Ctrl and S are pressed,
    /// only the action bound to `"Ctrl+S"` is returned.
    pub fn matched_actions(&self, snapshot: &InputSnapshot) -> BTreeSet<String> {
        let active = snapshot.pressed_codes();
        let mut matches: Vec<(&str, &InputChord)> = Vec::new();
        for (action, bindings) in &self.actions {
            for binding in bindings {
                if binding.chord.is_active(active) {
                    matches.push((action.as_str(), &binding.chord));
                }
            }
        }

        let mut winners = BTreeSet::new();
        for &(action, chord) in &matches {
            let shadowed = matches
                .iter()
                .any(|&(_, other)| chord.is_strict_subset_of(other));
            if !shadowed {
                winners.insert(action.to_owned());
            }
        }
        winners
    }

    /// Evaluates the current value of `axis` against `snapshot`.
    ///
    /// Returns `0.0` if `axis` is unknown.
    pub fn axis_value(&self, axis: &str, snapshot: &InputSnapshot) -> f32 {
        let Some(binding) = self.axes.get(axis) else {
            return 0.0;
        };
        let active = snapshot.pressed_codes();
        let mut sum = 0.0_f32;
        for source in &binding.sources {
            let contribution = match source {
                AxisSource::Analog {
                    code,
                    deadzone,
                    sensitivity,
                    invert,
                } => {
                    let raw = snapshot.axis_raw(code);
                    let mut v = apply_deadzone(raw, *deadzone) * *sensitivity;
                    if *invert {
                        v = -v;
                    }
                    v
                }
                AxisSource::Composite {
                    negative,
                    positive,
                    sensitivity,
                    invert,
                } => {
                    let pos = if positive.is_active(active) { 1.0 } else { 0.0 };
                    let neg = if negative.is_active(active) { 1.0 } else { 0.0 };
                    let mut v = (pos - neg) * *sensitivity;
                    if *invert {
                        v = -v;
                    }
                    v
                }
            };
            if contribution.is_finite() {
                sum += contribution;
            }
        }
        let mut value = apply_deadzone(sum, binding.deadzone) * binding.sensitivity;
        if binding.invert {
            value = -value;
        }
        if binding.clamp {
            value = value.clamp(-1.0, 1.0);
        }
        value
    }

    /// Serializes this binding map to pretty JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a binding map from JSON.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-5, "expected {b}, got {a}");
    }

    #[test]
    fn chord_normalizes_order_and_duplicates() {
        let a = InputChord::new([
            InputCode::key("S"),
            InputCode::key("ControlLeft"),
            InputCode::key("S"),
        ]);
        let b = InputChord::new([InputCode::key("ControlLeft"), InputCode::key("S")]);
        assert_eq!(a, b);
        assert_eq!(a.len(), 2);
        assert!(!a.is_empty());
        assert!(InputChord::new([]).is_empty());
    }

    #[test]
    fn deadzone_rescales_and_handles_edge_cases() {
        approx_eq(apply_deadzone(0.0, 0.2), 0.0);
        approx_eq(apply_deadzone(0.15, 0.2), 0.0);
        approx_eq(apply_deadzone(0.2, 0.2), 0.0);
        approx_eq(apply_deadzone(-0.2, 0.2), 0.0);
        approx_eq(apply_deadzone(0.6, 0.2), 0.5);
        approx_eq(apply_deadzone(-0.6, 0.2), -0.5);
        approx_eq(apply_deadzone(1.0, 0.2), 1.0);
        approx_eq(apply_deadzone(-1.0, 0.2), -1.0);
        approx_eq(apply_deadzone(0.5, 1.0), 0.0);
        approx_eq(apply_deadzone(0.5, 2.0), 0.0);
        approx_eq(apply_deadzone(f32::NAN, 0.2), 0.0);
        approx_eq(apply_deadzone(f32::INFINITY, 0.2), 0.0);
        approx_eq(apply_deadzone(0.5, -0.5), 0.5);
    }

    #[test]
    fn chord_matching_prefers_more_specific_chord() {
        let mut map = InputBindingMap::new();
        map.bind_action("move_back", InputChord::single(InputCode::key("S")))
            .unwrap();
        map.bind_action(
            "save",
            InputChord::new([InputCode::key("ControlLeft"), InputCode::key("S")]),
        )
        .unwrap();
        map.bind_action("jump", InputChord::single(InputCode::key("Space")))
            .unwrap();

        let mut snap = InputSnapshot::new();
        snap.press(InputCode::key("S"));
        let active = map.matched_actions(&snap);
        assert!(active.contains("move_back"));
        assert!(!active.contains("save"));

        snap.press(InputCode::key("ControlLeft"));
        snap.press(InputCode::key("Space"));
        let active = map.matched_actions(&snap);
        assert!(!active.contains("move_back"));
        assert!(active.contains("save"));
        assert!(active.contains("jump"));
        // Low-level query still reports the raw subset binding as active.
        assert!(map.is_action_active("move_back", &snap));
    }

    #[test]
    fn analog_axis_applies_deadzone_sensitivity_invert_and_clamp() {
        let mut map = InputBindingMap::new();
        let stick = InputCode::gamepad_axis("LeftX");
        map.bind_axis(
            "move_x",
            AxisBinding::new(vec![AxisSource::Analog {
                code: stick.clone(),
                deadzone: 0.2,
                sensitivity: 1.5,
                invert: true,
            }])
            .with_clamp(true),
        );

        let mut snap = InputSnapshot::new();
        snap.set_axis(stick.clone(), 0.1);
        approx_eq(map.axis_value("move_x", &snap), 0.0);

        snap.set_axis(stick.clone(), 0.6);
        // (0.6 - 0.2) / 0.8 = 0.5 -> * 1.5 = 0.75 -> invert = -0.75
        approx_eq(map.axis_value("move_x", &snap), -0.75);

        snap.set_axis(stick, 1.0);
        // Clamped to -1.0 after sensitivity 1.5 and invert.
        approx_eq(map.axis_value("move_x", &snap), -1.0);
        approx_eq(map.axis_value("missing_axis", &snap), 0.0);
    }

    #[test]
    fn composite_axis_handles_directions_cancel_and_invert() {
        let mut map = InputBindingMap::new();
        map.bind_axis(
            "move_y",
            AxisBinding::new(vec![AxisSource::composite(
                InputChord::single(InputCode::key("S")),
                InputChord::single(InputCode::key("W")),
            )])
            .with_invert(true),
        );

        let mut snap = InputSnapshot::new();
        approx_eq(map.axis_value("move_y", &snap), 0.0);

        snap.press(InputCode::key("W"));
        approx_eq(map.axis_value("move_y", &snap), -1.0);

        snap.press(InputCode::key("S"));
        approx_eq(map.axis_value("move_y", &snap), 0.0);

        snap.release(&InputCode::key("W"));
        approx_eq(map.axis_value("move_y", &snap), 1.0);
    }

    #[test]
    fn rebind_detects_action_and_axis_conflicts() {
        let mut map = InputBindingMap::new();
        let space = InputChord::single(InputCode::key("Space"));
        let e_key = InputChord::single(InputCode::key("E"));
        let w_key = InputChord::single(InputCode::key("W"));
        let s_key = InputChord::single(InputCode::key("S"));

        map.bind_action("jump", space.clone()).unwrap();
        map.bind_action("interact", e_key.clone()).unwrap();
        map.bind_axis(
            "move_y",
            AxisBinding::new(vec![AxisSource::composite(s_key, w_key.clone())]),
        );

        // Empty chord rejected.
        assert_eq!(
            map.rebind_action("jump", InputChord::new([])),
            Err(RebindError::EmptyChord)
        );

        // Conflicting with another action fails and preserves existing binding.
        let err = map.rebind_action("interact", space.clone()).unwrap_err();
        assert_eq!(
            err,
            RebindError::Conflict(vec![BindingConflict::Action {
                action: "jump".into(),
                chord: space.clone(),
            }])
        );
        assert_eq!(map.action_bindings("interact")[0].chord, e_key);

        // Conflicting with a composite axis chord fails.
        let err = map.rebind_action("interact", w_key.clone()).unwrap_err();
        assert_eq!(
            err,
            RebindError::Conflict(vec![BindingConflict::CompositeAxis {
                axis: "move_y".into(),
                chord: w_key,
            }])
        );

        // Self-rebind to the same chord succeeds.
        assert!(map.rebind_action("jump", space).is_ok());

        // Analog axis conflict check.
        let stick = InputCode::gamepad_axis("LeftX");
        map.bind_axis(
            "move_x",
            AxisBinding::new(vec![AxisSource::analog(stick.clone())]),
        );
        map.bind_axis("look_x", AxisBinding::new(vec![]));
        let err = map
            .rebind_axis_source("look_x", 0, AxisSource::analog(stick.clone()))
            .unwrap_err();
        assert_eq!(
            err,
            RebindError::Conflict(vec![BindingConflict::AnalogAxis {
                axis: "move_x".into(),
                code: stick,
            }])
        );
        assert_eq!(
            map.rebind_axis_source(
                "missing",
                0,
                AxisSource::analog(InputCode::mouse_axis("DeltaX"))
            ),
            Err(RebindError::UnknownAxis("missing".into()))
        );
    }

    #[test]
    fn serde_json_round_trip_preserves_map() {
        let mut map = InputBindingMap::new();
        map.bind_action("fire", InputChord::single(InputCode::mouse_button("Left")))
            .unwrap();
        map.bind_action(
            "reload",
            InputChord::new([InputCode::key("R"), InputCode::gamepad_button("West")]),
        )
        .unwrap();
        map.bind_axis(
            "look_x",
            AxisBinding::new(vec![AxisSource::Analog {
                code: InputCode::mouse_axis("DeltaX"),
                deadzone: 0.05,
                sensitivity: 2.0,
                invert: false,
            }])
            .with_clamp(false),
        );

        let json = map.to_json().unwrap();
        let restored = InputBindingMap::from_json(&json).unwrap();
        assert_eq!(map, restored);
    }
}
