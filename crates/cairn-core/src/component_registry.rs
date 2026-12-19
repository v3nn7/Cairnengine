//! Dynamic component schema registry for Inspector auto-UI generation.
//!
//! Stores component metadata, categorization, typed field definitions
//! (`Float`, `Int`, `Bool`, `Vec3`, `Color`, `String`, `Enum`), constraints,
//! and default values so editor UIs and serializers can discover and validate
//! component layouts dynamically.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;

use glam::Vec3;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Logical grouping used by the Inspector and "Add Component" menu.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
)]
pub enum ComponentCategory {
    /// Fundamental entity components such as transforms and tags.
    Core,
    /// Meshes, lights, cameras, materials, and probes.
    Rendering,
    /// Rigidbodies, colliders, joints, and physics helpers.
    Physics,
    /// Audio emitters, listeners, and reverb zones.
    Audio,
    /// Skeletal animators, IK, and procedural motion.
    Animation,
    /// General gameplay logic and interactive entities.
    Gameplay,
    /// Navigation, steering, and behavior components.
    Ai,
    /// Canvas, layout, and HUD components.
    Ui,
    /// Replication and network identity components.
    Networking,
    /// Streaming, weather, terrain, and world systems.
    World,
    /// Particles, decals, and visual effects.
    Fx,
    /// Stats, quests, inventory, and RPG progression.
    Rpg,
    /// Script bindings and runtime extensions.
    Scripting,
    /// User-defined or plugin-provided category.
    Custom,
}

impl ComponentCategory {
    /// All known categories in display order.
    pub const ALL: &'static [Self] = &[
        Self::Core,
        Self::Rendering,
        Self::Physics,
        Self::Audio,
        Self::Animation,
        Self::Gameplay,
        Self::Ai,
        Self::Ui,
        Self::Networking,
        Self::World,
        Self::Fx,
        Self::Rpg,
        Self::Scripting,
        Self::Custom,
    ];

    /// Human-readable category label for UI display.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Core => "Core",
            Self::Rendering => "Rendering",
            Self::Physics => "Physics",
            Self::Audio => "Audio",
            Self::Animation => "Animation",
            Self::Gameplay => "Gameplay",
            Self::Ai => "AI",
            Self::Ui => "UI",
            Self::Networking => "Networking",
            Self::World => "World",
            Self::Fx => "FX",
            Self::Rpg => "RPG",
            Self::Scripting => "Scripting",
            Self::Custom => "Custom",
        }
    }
}

/// Supported Inspector field types and their UI editing constraints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FieldType {
    /// Single-precision floating-point scalar.
    Float {
        /// Optional minimum value.
        min: Option<f32>,
        /// Optional maximum value.
        max: Option<f32>,
        /// Drag/increment step size.
        step: f32,
    },
    /// Signed 64-bit integer scalar.
    Int {
        /// Optional minimum value.
        min: Option<i64>,
        /// Optional maximum value.
        max: Option<i64>,
        /// Drag/increment step size.
        step: i64,
    },
    /// Boolean checkbox.
    Bool,
    /// 3-component floating-point vector.
    Vec3 {
        /// Optional per-axis minimum value.
        min: Option<f32>,
        /// Optional per-axis maximum value.
        max: Option<f32>,
        /// Drag/increment step size.
        step: f32,
    },
    /// Normalized linear RGBA color (components in `0.0..=1.0`).
    Color {
        /// Whether the Inspector exposes an alpha channel control.
        has_alpha: bool,
    },
    /// UTF-8 text input.
    String {
        /// Optional maximum byte/character length hint for the UI.
        max_len: Option<usize>,
        /// Whether to render a multi-line text area.
        multiline: bool,
    },
    /// Closed set of named choices rendered as a dropdown.
    Enum {
        /// Ordered list of valid variant labels.
        variants: Vec<String>,
    },
}

impl FieldType {
    /// Unbounded float field with a sensible default step.
    #[must_use]
    pub const fn float() -> Self {
        Self::Float {
            min: None,
            max: None,
            step: 0.1,
        }
    }

    /// Bounded float field.
    #[must_use]
    pub const fn float_range(min: f32, max: f32, step: f32) -> Self {
        Self::Float {
            min: Some(min),
            max: Some(max),
            step,
        }
    }

    /// Unbounded integer field with step `1`.
    #[must_use]
    pub const fn int() -> Self {
        Self::Int {
            min: None,
            max: None,
            step: 1,
        }
    }

    /// Bounded integer field.
    #[must_use]
    pub const fn int_range(min: i64, max: i64, step: i64) -> Self {
        Self::Int {
            min: Some(min),
            max: Some(max),
            step,
        }
    }

    /// Boolean field.
    #[must_use]
    pub const fn bool() -> Self {
        Self::Bool
    }

    /// Unbounded 3D vector field.
    #[must_use]
    pub const fn vec3() -> Self {
        Self::Vec3 {
            min: None,
            max: None,
            step: 0.1,
        }
    }

    /// RGB color picker without an alpha channel.
    #[must_use]
    pub const fn color_rgb() -> Self {
        Self::Color { has_alpha: false }
    }

    /// RGBA color picker with an alpha channel.
    #[must_use]
    pub const fn color_rgba() -> Self {
        Self::Color { has_alpha: true }
    }

    /// Single-line string field.
    #[must_use]
    pub const fn string() -> Self {
        Self::String {
            max_len: None,
            multiline: false,
        }
    }

    /// Multi-line string field.
    #[must_use]
    pub const fn multiline_string() -> Self {
        Self::String {
            max_len: None,
            multiline: true,
        }
    }

    /// Enum dropdown built from string slices.
    #[must_use]
    pub fn enum_of(variants: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::Enum {
            variants: variants.into_iter().map(Into::into).collect(),
        }
    }

    /// Concise type label for diagnostics and Inspector headers.
    #[must_use]
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::Float { .. } => "Float",
            Self::Int { .. } => "Int",
            Self::Bool => "Bool",
            Self::Vec3 { .. } => "Vec3",
            Self::Color { .. } => "Color",
            Self::String { .. } => "String",
            Self::Enum { .. } => "Enum",
        }
    }
}

/// Concrete runtime value corresponding to a [`FieldType`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FieldValue {
    /// Floating-point scalar value.
    Float(f32),
    /// Signed 64-bit integer value.
    Int(i64),
    /// Boolean value.
    Bool(bool),
    /// 3D vector value stored as `[x, y, z]`.
    Vec3([f32; 3]),
    /// RGBA color stored as `[r, g, b, a]`.
    Color([f32; 4]),
    /// UTF-8 string value.
    String(String),
    /// Selected enum variant name.
    Enum(String),
}

impl FieldValue {
    /// Creates a [`FieldValue::Vec3`] from a [`glam::Vec3`].
    #[must_use]
    pub const fn from_vec3(v: Vec3) -> Self {
        Self::Vec3([v.x, v.y, v.z])
    }

    /// Returns this value as a [`glam::Vec3`] if it is [`FieldValue::Vec3`].
    #[must_use]
    pub const fn as_vec3(&self) -> Option<Vec3> {
        match self {
            Self::Vec3(arr) => Some(Vec3::new(arr[0], arr[1], arr[2])),
            _ => None,
        }
    }

    /// Returns `true` if this value matches the given [`FieldType`] and its
    /// variant/finiteness rules (range clamping is handled separately).
    #[must_use]
    pub fn matches_type(&self, field_type: &FieldType) -> bool {
        match (self, field_type) {
            (Self::Float(v), FieldType::Float { .. }) => v.is_finite(),
            (Self::Int(_), FieldType::Int { .. }) => true,
            (Self::Bool(_), FieldType::Bool) => true,
            (Self::Vec3(v), FieldType::Vec3 { .. }) => v.iter().all(|c| c.is_finite()),
            (Self::Color(c), FieldType::Color { .. }) => c.iter().all(|ch| ch.is_finite()),
            (Self::String(_), FieldType::String { .. }) => true,
            (Self::Enum(selected), FieldType::Enum { variants }) => {
                variants.iter().any(|v| v == selected)
            }
            _ => false,
        }
    }

    /// Clamps numeric/vector/color components to the bounds declared on
    /// `field_type`. Non-matching variants are returned unchanged.
    #[must_use]
    pub fn clamp_to_type(&self, field_type: &FieldType) -> Self {
        match (self, field_type) {
            (Self::Float(v), FieldType::Float { min, max, .. }) => {
                Self::Float(clamp_f32(*v, *min, *max))
            }
            (Self::Int(v), FieldType::Int { min, max, .. }) => {
                let mut out = *v;
                if let Some(lo) = min {
                    out = out.max(*lo);
                }
                if let Some(hi) = max {
                    out = out.min(*hi);
                }
                Self::Int(out)
            }
            (Self::Vec3(v), FieldType::Vec3 { min, max, .. }) => Self::Vec3([
                clamp_f32(v[0], *min, *max),
                clamp_f32(v[1], *min, *max),
                clamp_f32(v[2], *min, *max),
            ]),
            (Self::Color(c), FieldType::Color { has_alpha }) => {
                let a = if *has_alpha {
                    c[3].clamp(0.0, 1.0)
                } else {
                    1.0
                };
                Self::Color([
                    c[0].clamp(0.0, 1.0),
                    c[1].clamp(0.0, 1.0),
                    c[2].clamp(0.0, 1.0),
                    a,
                ])
            }
            other => other.0.clone(),
        }
    }

    /// Converts this value into a plain [`serde_json::Value`].
    #[must_use]
    pub fn to_json_value(&self) -> Value {
        match self {
            Self::Float(v) => serde_json::json!(v),
            Self::Int(v) => serde_json::json!(v),
            Self::Bool(v) => Value::Bool(*v),
            Self::Vec3(v) => serde_json::json!(v),
            Self::Color(c) => serde_json::json!(c),
            Self::String(s) | Self::Enum(s) => Value::String(s.clone()),
        }
    }

    /// Parses a plain [`serde_json::Value`] according to `field_type`.
    #[must_use]
    pub fn from_json_value(field_type: &FieldType, value: &Value) -> Option<Self> {
        match field_type {
            FieldType::Float { .. } => {
                let v = value.as_f64()? as f32;
                v.is_finite().then_some(Self::Float(v))
            }
            FieldType::Int { .. } => value.as_i64().map(Self::Int),
            FieldType::Bool => value.as_bool().map(Self::Bool),
            FieldType::Vec3 { .. } => {
                let arr = value.as_array()?;
                if arr.len() != 3 {
                    return None;
                }
                let x = arr[0].as_f64()? as f32;
                let y = arr[1].as_f64()? as f32;
                let z = arr[2].as_f64()? as f32;
                (x.is_finite() && y.is_finite() && z.is_finite()).then_some(Self::Vec3([x, y, z]))
            }
            FieldType::Color { .. } => {
                let arr = value.as_array()?;
                if arr.len() != 3 && arr.len() != 4 {
                    return None;
                }
                let r = arr[0].as_f64()? as f32;
                let g = arr[1].as_f64()? as f32;
                let b = arr[2].as_f64()? as f32;
                let a = if arr.len() == 4 {
                    arr[3].as_f64()? as f32
                } else {
                    1.0
                };
                (r.is_finite() && g.is_finite() && b.is_finite() && a.is_finite())
                    .then_some(Self::Color([r, g, b, a]))
            }
            FieldType::String { .. } => value.as_str().map(|s| Self::String(s.to_owned())),
            FieldType::Enum { variants } => {
                let selected = value.as_str()?;
                variants
                    .iter()
                    .any(|v| v == selected)
                    .then(|| Self::Enum(selected.to_owned()))
            }
        }
    }
}

fn clamp_f32(value: f32, min: Option<f32>, max: Option<f32>) -> f32 {
    let mut out = value;
    if let Some(lo) = min {
        out = out.max(lo);
    }
    if let Some(hi) = max {
        out = out.min(hi);
    }
    out
}

/// Metadata and default definition for a single Inspector field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldSchema {
    /// Serialization / lookup key (unique within a component).
    pub name: String,
    /// Human-readable label shown in the Inspector.
    pub label: String,
    /// Optional tooltip / help description.
    pub tooltip: String,
    /// Field data type and UI constraints.
    pub field_type: FieldType,
    /// Default value used when instantiating or resetting the field.
    pub default_value: FieldValue,
    /// If `true`, the Inspector displays the value without allowing edits.
    pub read_only: bool,
    /// Optional collapsible subsection name within the component header.
    pub group: Option<String>,
}

impl FieldSchema {
    /// Creates a new editable field schema with no tooltip or group.
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        label: impl Into<String>,
        field_type: FieldType,
        default_value: FieldValue,
    ) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            tooltip: String::new(),
            field_type,
            default_value,
            read_only: false,
            group: None,
        }
    }

    /// Sets the tooltip text.
    #[must_use]
    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = tooltip.into();
        self
    }

    /// Sets the Inspector subgroup name.
    #[must_use]
    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// Marks whether this field is read-only in the Inspector.
    #[must_use]
    pub const fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// Validates this field schema in the context of `component_id`.
    pub fn validate(&self, component_id: &str) -> Result<(), RegistryError> {
        if self.name.trim().is_empty() {
            return Err(RegistryError::EmptyFieldName {
                component: component_id.to_owned(),
            });
        }

        match &self.field_type {
            FieldType::Float { min, max, step } => {
                if !step.is_finite()
                    || *step <= 0.0
                    || min.is_some_and(|v| !v.is_finite())
                    || max.is_some_and(|v| !v.is_finite())
                {
                    return Err(RegistryError::NonFiniteNumber {
                        component: component_id.to_owned(),
                        field: self.name.clone(),
                    });
                }
                if let (Some(lo), Some(hi)) = (min, max)
                    && lo > hi
                {
                    return Err(RegistryError::InvalidRange {
                        component: component_id.to_owned(),
                        field: self.name.clone(),
                    });
                }
            }
            FieldType::Int { min, max, step } => {
                if *step <= 0 {
                    return Err(RegistryError::InvalidRange {
                        component: component_id.to_owned(),
                        field: self.name.clone(),
                    });
                }
                if let (Some(lo), Some(hi)) = (min, max)
                    && lo > hi
                {
                    return Err(RegistryError::InvalidRange {
                        component: component_id.to_owned(),
                        field: self.name.clone(),
                    });
                }
            }
            FieldType::Vec3 { min, max, step } => {
                if !step.is_finite()
                    || *step <= 0.0
                    || min.is_some_and(|v| !v.is_finite())
                    || max.is_some_and(|v| !v.is_finite())
                {
                    return Err(RegistryError::NonFiniteNumber {
                        component: component_id.to_owned(),
                        field: self.name.clone(),
                    });
                }
                if let (Some(lo), Some(hi)) = (min, max)
                    && lo > hi
                {
                    return Err(RegistryError::InvalidRange {
                        component: component_id.to_owned(),
                        field: self.name.clone(),
                    });
                }
            }
            FieldType::Enum { variants } => {
                if variants.is_empty() || variants.iter().any(|v| v.trim().is_empty()) {
                    return Err(RegistryError::EmptyEnumVariants {
                        component: component_id.to_owned(),
                        field: self.name.clone(),
                    });
                }
            }
            FieldType::Bool | FieldType::Color { .. } | FieldType::String { .. } => {}
        }

        if !self.default_value.matches_type(&self.field_type) {
            return Err(RegistryError::DefaultTypeMismatch {
                component: component_id.to_owned(),
                field: self.name.clone(),
            });
        }

        Ok(())
    }
}

/// Complete schema describing a component type for Inspector auto-UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentSchema {
    /// Stable unique identifier (e.g., `"core.transform"`).
    pub type_id: String,
    /// Human-readable component name shown in the editor.
    pub display_name: String,
    /// Category used for menu organization and filtering.
    pub category: ComponentCategory,
    /// Short documentation summary.
    pub description: String,
    /// Optional icon identifier for editor tooling.
    pub icon: Option<String>,
    /// Whether an entity may carry more than one instance of this component.
    pub allow_multiple: bool,
    /// Schema revision number for migration tooling.
    pub version: u32,
    /// Ordered list of Inspector fields.
    pub fields: Vec<FieldSchema>,
}

impl ComponentSchema {
    /// Creates an empty component schema with default flags.
    #[must_use]
    pub fn new(
        type_id: impl Into<String>,
        display_name: impl Into<String>,
        category: ComponentCategory,
    ) -> Self {
        Self {
            type_id: type_id.into(),
            display_name: display_name.into(),
            category,
            description: String::new(),
            icon: None,
            allow_multiple: false,
            version: 1,
            fields: Vec::new(),
        }
    }

    /// Sets the component description.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// Sets the optional icon key.
    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Sets whether multiple instances are allowed on one entity.
    #[must_use]
    pub const fn allow_multiple(mut self, allow: bool) -> Self {
        self.allow_multiple = allow;
        self
    }

    /// Sets the schema version number.
    #[must_use]
    pub const fn with_version(mut self, version: u32) -> Self {
        self.version = version;
        self
    }

    /// Appends a field schema.
    #[must_use]
    pub fn with_field(mut self, field: FieldSchema) -> Self {
        self.fields.push(field);
        self
    }

    /// Looks up a field definition by name.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&FieldSchema> {
        self.fields.iter().find(|f| f.name == name)
    }

    /// Builds a map populated with each field's default value.
    #[must_use]
    pub fn default_values(&self) -> BTreeMap<String, FieldValue> {
        self.fields
            .iter()
            .map(|f| (f.name.clone(), f.default_value.clone()))
            .collect()
    }

    /// Builds a JSON object populated with each field's default value.
    #[must_use]
    pub fn default_json(&self) -> Value {
        let mut obj = Map::with_capacity(self.fields.len());
        for field in &self.fields {
            obj.insert(field.name.clone(), field.default_value.to_json_value());
        }
        Value::Object(obj)
    }

    /// Validates this schema's identifier, field uniqueness, ranges, and defaults.
    pub fn validate(&self) -> Result<(), RegistryError> {
        if self.type_id.trim().is_empty() {
            return Err(RegistryError::EmptyTypeId);
        }

        let mut seen = BTreeSet::new();
        for field in &self.fields {
            field.validate(&self.type_id)?;
            if !seen.insert(field.name.as_str()) {
                return Err(RegistryError::DuplicateField {
                    component: self.type_id.clone(),
                    field: field.name.clone(),
                });
            }
        }

        Ok(())
    }
}

/// Errors produced by [`ComponentRegistry`] registration and validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    /// Component `type_id` was empty or whitespace-only.
    EmptyTypeId,
    /// A component with the same `type_id` is already registered.
    DuplicateTypeId(String),
    /// A field name was empty or whitespace-only.
    EmptyFieldName {
        /// Owning component type ID.
        component: String,
    },
    /// Two fields in the same component share a name.
    DuplicateField {
        /// Owning component type ID.
        component: String,
        /// Duplicate field name.
        field: String,
    },
    /// A field's default value does not match its declared [`FieldType`].
    DefaultTypeMismatch {
        /// Owning component type ID.
        component: String,
        /// Field name.
        field: String,
    },
    /// A numeric range or step constraint is invalid (e.g. `min > max`).
    InvalidRange {
        /// Owning component type ID.
        component: String,
        /// Field name.
        field: String,
    },
    /// A float or vector constraint contained `NaN`, infinity, or non-positive step.
    NonFiniteNumber {
        /// Owning component type ID.
        component: String,
        /// Field name.
        field: String,
    },
    /// An enum field declared no variants or an empty variant label.
    EmptyEnumVariants {
        /// Owning component type ID.
        component: String,
        /// Field name.
        field: String,
    },
    /// Requested component type ID is not present in the registry.
    UnknownComponent(String),
    /// A value for an enum field is not one of the declared variants.
    InvalidEnumVariant {
        /// Owning component type ID.
        component: String,
        /// Field name.
        field: String,
        /// Offending variant string.
        value: String,
    },
    /// A runtime instance supplied a value whose type does not match the schema.
    InvalidFieldType {
        /// Owning component type ID.
        component: String,
        /// Field name.
        field: String,
    },
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTypeId => write!(f, "component type_id must not be empty"),
            Self::DuplicateTypeId(id) => write!(f, "component '{id}' is already registered"),
            Self::EmptyFieldName { component } => {
                write!(f, "component '{component}' has a field with an empty name")
            }
            Self::DuplicateField { component, field } => {
                write!(f, "component '{component}' has duplicate field '{field}'")
            }
            Self::DefaultTypeMismatch { component, field } => write!(
                f,
                "default value mismatch for '{component}.{field}'"
            ),
            Self::InvalidRange { component, field } => {
                write!(f, "invalid range constraint for '{component}.{field}'")
            }
            Self::NonFiniteNumber { component, field } => write!(
                f,
                "non-finite or non-positive numeric constraint for '{component}.{field}'"
            ),
            Self::EmptyEnumVariants { component, field } => {
                write!(f, "enum field '{component}.{field}' must declare non-empty variants")
            }
            Self::UnknownComponent(id) => write!(f, "unknown component '{id}'"),
            Self::InvalidEnumVariant {
                component,
                field,
                value,
            } => write!(
                f,
                "invalid enum variant '{value}' for '{component}.{field}'"
            ),
            Self::InvalidFieldType { component, field } => {
                write!(f, "invalid value type for '{component}.{field}'")
            }
        }
    }
}

impl Error for RegistryError {}

/// Dynamic registry of component schemas keyed by `type_id`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ComponentRegistry {
    schemas: BTreeMap<String, ComponentSchema>,
}

impl ComponentRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self {
            schemas: BTreeMap::new(),
        }
    }

    /// Creates a registry pre-populated with core built-in engine component schemas.
    #[must_use]
    pub fn with_builtins() -> Self {
        let mut registry = Self::new();
        for schema in builtin_schemas() {
            let _ = registry.register(schema);
        }
        registry
    }

    /// Validates and registers a new component schema. Fails if `type_id` already exists.
    pub fn register(&mut self, schema: ComponentSchema) -> Result<(), RegistryError> {
        schema.validate()?;
        if self.schemas.contains_key(&schema.type_id) {
            return Err(RegistryError::DuplicateTypeId(schema.type_id));
        }
        self.schemas.insert(schema.type_id.clone(), schema);
        Ok(())
    }

    /// Validates and registers a schema, replacing any previous entry with the same `type_id`.
    pub fn register_or_replace(
        &mut self,
        schema: ComponentSchema,
    ) -> Result<Option<ComponentSchema>, RegistryError> {
        schema.validate()?;
        Ok(self.schemas.insert(schema.type_id.clone(), schema))
    }

    /// Removes and returns the schema for `type_id`, if registered.
    pub fn unregister(&mut self, type_id: &str) -> Option<ComponentSchema> {
        self.schemas.remove(type_id)
    }

    /// Looks up a registered schema by `type_id`.
    #[must_use]
    pub fn get(&self, type_id: &str) -> Option<&ComponentSchema> {
        self.schemas.get(type_id)
    }

    /// Returns `true` if `type_id` is registered.
    #[must_use]
    pub fn contains(&self, type_id: &str) -> bool {
        self.schemas.contains_key(type_id)
    }

    /// Returns the number of registered component schemas.
    #[must_use]
    pub fn len(&self) -> usize {
        self.schemas.len()
    }

    /// Returns `true` if no component schemas are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.schemas.is_empty()
    }

    /// Iterates over all registered schemas in deterministic `type_id` order.
    pub fn iter(&self) -> impl Iterator<Item = &ComponentSchema> {
        self.schemas.values()
    }

    /// Returns all schemas belonging to `category`, sorted by display name.
    #[must_use]
    pub fn by_category(&self, category: ComponentCategory) -> Vec<&ComponentSchema> {
        let mut out: Vec<_> = self
            .schemas
            .values()
            .filter(|s| s.category == category)
            .collect();
        out.sort_by(|a, b| a.display_name.cmp(&b.display_name));
        out
    }

    /// Returns the distinct categories currently represented in the registry,
    /// sorted in [`ComponentCategory`] display order.
    #[must_use]
    pub fn categories_in_use(&self) -> Vec<ComponentCategory> {
        let set: BTreeSet<_> = self.schemas.values().map(|s| s.category).collect();
        set.into_iter().collect()
    }

    /// Searches schemas case-insensitively by `type_id`, `display_name`,
    /// `description`, or category label.
    #[must_use]
    pub fn search(&self, query: &str) -> Vec<&ComponentSchema> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self.schemas.values().collect();
        }
        self.schemas
            .values()
            .filter(|s| {
                s.type_id.to_ascii_lowercase().contains(&q)
                    || s.display_name.to_ascii_lowercase().contains(&q)
                    || s.description.to_ascii_lowercase().contains(&q)
                    || s.category.label().to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    /// Creates a default field-value map for the given component `type_id`.
    pub fn instantiate_defaults(
        &self,
        type_id: &str,
    ) -> Result<BTreeMap<String, FieldValue>, RegistryError> {
        let schema = self
            .get(type_id)
            .ok_or_else(|| RegistryError::UnknownComponent(type_id.to_owned()))?;
        Ok(schema.default_values())
    }

    /// Validates that every provided field value matches its schema type (and
    /// enum variant membership, if applicable).
    pub fn validate_instance(
        &self,
        type_id: &str,
        values: &BTreeMap<String, FieldValue>,
    ) -> Result<(), RegistryError> {
        let schema = self
            .get(type_id)
            .ok_or_else(|| RegistryError::UnknownComponent(type_id.to_owned()))?;

        for (field_name, value) in values {
            let Some(field_schema) = schema.field(field_name) else {
                continue;
            };
            if let (FieldValue::Enum(selected), FieldType::Enum { variants }) =
                (value, &field_schema.field_type)
                && !variants.iter().any(|v| v == selected)
            {
                return Err(RegistryError::InvalidEnumVariant {
                    component: type_id.to_owned(),
                    field: field_name.clone(),
                    value: selected.clone(),
                });
            }
            if !value.matches_type(&field_schema.field_type) {
                return Err(RegistryError::InvalidFieldType {
                    component: type_id.to_owned(),
                    field: field_name.clone(),
                });
            }
        }
        Ok(())
    }

    /// Inserts default values for any fields missing from `values` and returns
    /// the number of fields inserted.
    pub fn fill_missing_defaults(
        &self,
        type_id: &str,
        values: &mut BTreeMap<String, FieldValue>,
    ) -> Result<usize, RegistryError> {
        let schema = self
            .get(type_id)
            .ok_or_else(|| RegistryError::UnknownComponent(type_id.to_owned()))?;

        let mut added = 0;
        for field in &schema.fields {
            if !values.contains_key(&field.name) {
                values.insert(field.name.clone(), field.default_value.clone());
                added += 1;
            }
        }
        Ok(added)
    }

    /// Serializes the registry to pretty-printed JSON.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a registry from JSON.
    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }
}

fn builtin_schemas() -> Vec<ComponentSchema> {
    vec![
        ComponentSchema::new("core.transform", "Transform", ComponentCategory::Core)
            .with_description("Local position, Euler rotation (degrees), and scale.")
            .with_icon("transform")
            .with_field(
                FieldSchema::new(
                    "position",
                    "Position",
                    FieldType::vec3(),
                    FieldValue::from_vec3(Vec3::ZERO),
                )
                .with_tooltip("World or parent-relative position in meters."),
            )
            .with_field(
                FieldSchema::new(
                    "rotation",
                    "Rotation",
                    FieldType::Vec3 {
                        min: None,
                        max: None,
                        step: 0.5,
                    },
                    FieldValue::from_vec3(Vec3::ZERO),
                )
                .with_tooltip("Euler angles in degrees."),
            )
            .with_field(
                FieldSchema::new(
                    "scale",
                    "Scale",
                    FieldType::Vec3 {
                        min: Some(0.001),
                        max: None,
                        step: 0.05,
                    },
                    FieldValue::from_vec3(Vec3::ONE),
                )
                .with_tooltip("Non-zero scale factor per axis."),
            ),
        ComponentSchema::new("render.camera", "Camera", ComponentCategory::Rendering)
            .with_description("Perspective or orthographic rendering viewpoint.")
            .with_icon("camera")
            .with_field(FieldSchema::new(
                "fov_degrees",
                "Field of View",
                FieldType::float_range(10.0, 150.0, 0.5),
                FieldValue::Float(60.0),
            ))
            .with_field(FieldSchema::new(
                "near",
                "Near Clip",
                FieldType::float_range(0.001, 100.0, 0.01),
                FieldValue::Float(0.1),
            ))
            .with_field(FieldSchema::new(
                "far",
                "Far Clip",
                FieldType::float_range(1.0, 100_000.0, 10.0),
                FieldValue::Float(1000.0),
            ))
            .with_field(FieldSchema::new(
                "primary",
                "Primary",
                FieldType::bool(),
                FieldValue::Bool(true),
            )),
        ComponentSchema::new("render.light", "Light", ComponentCategory::Rendering)
            .with_description("Directional, point, or spot light source.")
            .with_icon("light")
            .with_field(FieldSchema::new(
                "kind",
                "Type",
                FieldType::enum_of(["Directional", "Point", "Spot"]),
                FieldValue::Enum("Point".to_owned()),
            ))
            .with_field(FieldSchema::new(
                "color",
                "Color",
                FieldType::color_rgb(),
                FieldValue::Color([1.0, 1.0, 1.0, 1.0]),
            ))
            .with_field(FieldSchema::new(
                "intensity",
                "Intensity",
                FieldType::float_range(0.0, 1000.0, 0.1),
                FieldValue::Float(1.0),
            ))
            .with_field(FieldSchema::new(
                "cast_shadows",
                "Cast Shadows",
                FieldType::bool(),
                FieldValue::Bool(true),
            )),
        ComponentSchema::new("physics.rigidbody", "Rigidbody", ComponentCategory::Physics)
            .with_description("Dynamic or kinematic physics body.")
            .with_icon("physics")
            .with_field(FieldSchema::new(
                "body_type",
                "Body Type",
                FieldType::enum_of(["Dynamic", "Kinematic", "Static"]),
                FieldValue::Enum("Dynamic".to_owned()),
            ))
            .with_field(FieldSchema::new(
                "mass",
                "Mass",
                FieldType::float_range(0.001, 100_000.0, 0.1),
                FieldValue::Float(1.0),
            ))
            .with_field(FieldSchema::new(
                "use_gravity",
                "Use Gravity",
                FieldType::bool(),
                FieldValue::Bool(true),
            )),
        ComponentSchema::new("physics.box_collider", "Box Collider", ComponentCategory::Physics)
            .with_description("Axis-aligned box collision shape.")
            .with_icon("collider")
            .allow_multiple(true)
            .with_field(FieldSchema::new(
                "half_extents",
                "Half Extents",
                FieldType::Vec3 {
                    min: Some(0.001),
                    max: None,
                    step: 0.05,
                },
                FieldValue::from_vec3(Vec3::splat(0.5)),
            ))
            .with_field(FieldSchema::new(
                "is_trigger",
                "Is Trigger",
                FieldType::bool(),
                FieldValue::Bool(false),
            )),
        ComponentSchema::new("audio.source", "Audio Source", ComponentCategory::Audio)
            .with_description("3D or 2D audio clip emitter.")
            .with_icon("audio")
            .allow_multiple(true)
            .with_field(FieldSchema::new(
                "clip",
                "Clip Path",
                FieldType::string(),
                FieldValue::String(String::new()),
            ))
            .with_field(FieldSchema::new(
                "volume",
                "Volume",
                FieldType::float_range(0.0, 2.0, 0.05),
                FieldValue::Float(1.0),
            ))
            .with_field(FieldSchema::new(
                "looping",
                "Loop",
                FieldType::bool(),
                FieldValue::Bool(false),
            )),
        ComponentSchema::new("scripting.script", "Script", ComponentCategory::Scripting)
            .with_description("Attaches a dynamic script module to the entity.")
            .with_icon("script")
            .allow_multiple(true)
            .with_field(FieldSchema::new(
                "module",
                "Module",
                FieldType::string(),
                FieldValue::String(String::new()),
            ))
            .with_field(FieldSchema::new(
                "enabled",
                "Enabled",
                FieldType::bool(),
                FieldValue::Bool(true),
            ))
            .with_field(FieldSchema::new(
                "priority",
                "Execution Order",
                FieldType::int_range(-1000, 1000, 1),
                FieldValue::Int(0),
            )),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_schema() -> ComponentSchema {
        ComponentSchema::new("gameplay.health", "Health", ComponentCategory::Gameplay)
            .with_description("Tracks hit points and damage resistance.")
            .with_icon("heart")
            .with_field(
                FieldSchema::new(
                    "max_hp",
                    "Max HP",
                    FieldType::int_range(1, 10_000, 1),
                    FieldValue::Int(100),
                )
                .with_group("Vitals"),
            )
            .with_field(
                FieldSchema::new(
                    "regen_rate",
                    "Regen Rate",
                    FieldType::float_range(0.0, 100.0, 0.5),
                    FieldValue::Float(2.5),
                )
                .with_group("Vitals"),
            )
            .with_field(FieldSchema::new(
                "invulnerable",
                "Invulnerable",
                FieldType::bool(),
                FieldValue::Bool(false),
            ))
            .with_field(FieldSchema::new(
                "tint",
                "Damage Tint",
                FieldType::color_rgba(),
                FieldValue::Color([1.0, 0.0, 0.0, 0.5]),
            ))
            .with_field(FieldSchema::new(
                "mode",
                "Death Mode",
                FieldType::enum_of(["Destroy", "Respawn", "Ragdoll"]),
                FieldValue::Enum("Respawn".to_owned()),
            ))
            .with_field(FieldSchema::new(
                "spawn_offset",
                "Spawn Offset",
                FieldType::vec3(),
                FieldValue::from_vec3(Vec3::new(0.0, 1.0, 0.0)),
            ))
            .with_field(FieldSchema::new(
                "notes",
                "Notes",
                FieldType::multiline_string(),
                FieldValue::String(String::new()),
            ))
    }

    #[test]
    fn builtins_are_valid_and_queryable() {
        let registry = ComponentRegistry::with_builtins();
        assert_eq!(registry.len(), 7);
        assert!(!registry.is_empty());
        assert!(registry.contains("core.transform"));
        assert!(registry.contains("render.light"));

        let rendering = registry.by_category(ComponentCategory::Rendering);
        assert_eq!(rendering.len(), 2);
        assert_eq!(rendering[0].display_name, "Camera");
        assert_eq!(rendering[1].display_name, "Light");

        let categories = registry.categories_in_use();
        assert!(categories.contains(&ComponentCategory::Core));
        assert!(categories.contains(&ComponentCategory::Physics));
        assert!(categories.contains(&ComponentCategory::Audio));
        assert!(categories.contains(&ComponentCategory::Scripting));
    }

    #[test]
    fn register_rejects_duplicates_and_invalid_schemas() {
        let mut registry = ComponentRegistry::new();
        registry.register(sample_schema()).unwrap();
        assert_eq!(
            registry.register(sample_schema()),
            Err(RegistryError::DuplicateTypeId("gameplay.health".to_owned()))
        );

        let empty_id = ComponentSchema::new("   ", "Empty", ComponentCategory::Custom);
        assert_eq!(registry.register(empty_id), Err(RegistryError::EmptyTypeId));

        let duplicate_field = ComponentSchema::new("x.dup", "Dup", ComponentCategory::Custom)
            .with_field(FieldSchema::new(
                "a",
                "A",
                FieldType::bool(),
                FieldValue::Bool(false),
            ))
            .with_field(FieldSchema::new(
                "a",
                "A2",
                FieldType::bool(),
                FieldValue::Bool(true),
            ));
        assert_eq!(
            registry.register(duplicate_field),
            Err(RegistryError::DuplicateField {
                component: "x.dup".to_owned(),
                field: "a".to_owned(),
            })
        );

        let mismatch = ComponentSchema::new("x.bad", "Bad", ComponentCategory::Custom).with_field(
            FieldSchema::new("hp", "HP", FieldType::int(), FieldValue::Float(10.0)),
        );
        assert_eq!(
            registry.register(mismatch),
            Err(RegistryError::DefaultTypeMismatch {
                component: "x.bad".to_owned(),
                field: "hp".to_owned(),
            })
        );

        let bad_range = ComponentSchema::new("x.range", "Range", ComponentCategory::Custom)
            .with_field(FieldSchema::new(
                "v",
                "V",
                FieldType::float_range(10.0, 2.0, 0.1),
                FieldValue::Float(5.0),
            ));
        assert_eq!(
            registry.register(bad_range),
            Err(RegistryError::InvalidRange {
                component: "x.range".to_owned(),
                field: "v".to_owned(),
            })
        );

        let empty_enum = ComponentSchema::new("x.enum", "Enum", ComponentCategory::Custom)
            .with_field(FieldSchema::new(
                "e",
                "E",
                FieldType::Enum { variants: vec![] },
                FieldValue::Enum("A".to_owned()),
            ));
        assert_eq!(
            registry.register(empty_enum),
            Err(RegistryError::EmptyEnumVariants {
                component: "x.enum".to_owned(),
                field: "e".to_owned(),
            })
        );

        let non_finite = ComponentSchema::new("x.nan", "NaN", ComponentCategory::Custom)
            .with_field(FieldSchema::new(
                "f",
                "F",
                FieldType::float(),
                FieldValue::Float(f32::NAN),
            ));
        assert_eq!(
            registry.register(non_finite),
            Err(RegistryError::DefaultTypeMismatch {
                component: "x.nan".to_owned(),
                field: "f".to_owned(),
            })
        );
    }

    #[test]
    fn instantiate_validate_and_fill_defaults() {
        let mut registry = ComponentRegistry::new();
        registry.register(sample_schema()).unwrap();

        let mut instance = registry.instantiate_defaults("gameplay.health").unwrap();
        assert_eq!(instance.get("max_hp"), Some(&FieldValue::Int(100)));
        assert_eq!(
            instance.get("spawn_offset").and_then(FieldValue::as_vec3),
            Some(Vec3::new(0.0, 1.0, 0.0))
        );
        registry
            .validate_instance("gameplay.health", &instance)
            .unwrap();

        instance.insert("mode".to_owned(), FieldValue::Enum("Invalid".to_owned()));
        assert_eq!(
            registry.validate_instance("gameplay.health", &instance),
            Err(RegistryError::InvalidEnumVariant {
                component: "gameplay.health".to_owned(),
                field: "mode".to_owned(),
                value: "Invalid".to_owned(),
            })
        );

        instance.insert("mode".to_owned(), FieldValue::Enum("Ragdoll".to_owned()));
        instance.insert("max_hp".to_owned(), FieldValue::Bool(true));
        assert_eq!(
            registry.validate_instance("gameplay.health", &instance),
            Err(RegistryError::InvalidFieldType {
                component: "gameplay.health".to_owned(),
                field: "max_hp".to_owned(),
            })
        );

        let mut partial = BTreeMap::new();
        partial.insert("max_hp".to_owned(), FieldValue::Int(250));
        let added = registry
            .fill_missing_defaults("gameplay.health", &mut partial)
            .unwrap();
        assert_eq!(added, 6);
        assert_eq!(partial.get("max_hp"), Some(&FieldValue::Int(250)));
        assert_eq!(partial.get("invulnerable"), Some(&FieldValue::Bool(false)));
    }

    #[test]
    fn search_and_replace_and_unregister() {
        let mut registry = ComponentRegistry::with_builtins();
        assert_eq!(registry.search("light").len(), 1);
        assert_eq!(registry.search("PHYSICS").len(), 2);
        assert_eq!(registry.search("   ").len(), 7);
        assert!(registry.search("nonexistent_xyz").is_empty());

        let replaced = registry.register_or_replace(sample_schema()).unwrap();
        assert!(replaced.is_none());
        let replaced_again = registry
            .register_or_replace(sample_schema().with_version(2))
            .unwrap();
        assert_eq!(replaced_again.unwrap().version, 1);
        assert_eq!(registry.get("gameplay.health").unwrap().version, 2);

        let removed = registry.unregister("gameplay.health");
        assert!(removed.is_some());
        assert!(!registry.contains("gameplay.health"));
    }

    #[test]
    fn clamp_and_json_value_conversions() {
        let float_t = FieldType::float_range(0.0, 10.0, 0.5);
        assert_eq!(
            FieldValue::Float(15.0).clamp_to_type(&float_t),
            FieldValue::Float(10.0)
        );
        assert_eq!(
            FieldValue::Float(-2.0).clamp_to_type(&float_t),
            FieldValue::Float(0.0)
        );

        let int_t = FieldType::int_range(1, 5, 1);
        assert_eq!(FieldValue::Int(99).clamp_to_type(&int_t), FieldValue::Int(5));

        let rgb_t = FieldType::color_rgb();
        assert_eq!(
            FieldValue::Color([1.5, -0.2, 0.5, 0.3]).clamp_to_type(&rgb_t),
            FieldValue::Color([1.0, 0.0, 0.5, 1.0])
        );

        let vec_t = FieldType::vec3();
        let v = FieldValue::from_vec3(Vec3::new(1.0, 2.0, 3.0));
        let json_v = v.to_json_value();
        assert_eq!(FieldValue::from_json_value(&vec_t, &json_v), Some(v));

        let rgb_json = serde_json::json!([0.2, 0.4, 0.6]);
        assert_eq!(
            FieldValue::from_json_value(&rgb_t, &rgb_json),
            Some(FieldValue::Color([0.2, 0.4, 0.6, 1.0]))
        );

        let enum_t = FieldType::enum_of(["Low", "High"]);
        assert_eq!(
            FieldValue::from_json_value(&enum_t, &serde_json::json!("High")),
            Some(FieldValue::Enum("High".to_owned()))
        );
        assert_eq!(
            FieldValue::from_json_value(&enum_t, &serde_json::json!("Ultra")),
            None
        );
    }

    #[test]
    fn registry_json_round_trip() {
        let mut registry = ComponentRegistry::with_builtins();
        registry.register(sample_schema()).unwrap();

        let json = registry.to_json().unwrap();
        let restored = ComponentRegistry::from_json(&json).unwrap();
        assert_eq!(restored.len(), registry.len());
        assert_eq!(
            restored.get("gameplay.health"),
            registry.get("gameplay.health")
        );
        assert_eq!(
            restored.get("core.transform").unwrap().default_json(),
            registry.get("core.transform").unwrap().default_json()
        );
    }
}
