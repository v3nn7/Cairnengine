//! Port of Godot 4.x's `Control` layout system: anchors, offsets, grow directions,
//! size flags, anchor presets, min/max size propagation, and the VBox/HBox/Margin/Panel
//! container layout passes.
//!
//! Reference sources (read-only, transcribed verbatim where behavior matters):
//! `scene/gui/control.h`, `scene/gui/control.cpp`, `scene/gui/container.cpp`,
//! `scene/gui/box_container.cpp`, `scene/gui/margin_container.cpp`,
//! `scene/gui/panel_container.cpp`.
//!
//! Scope of this slice: LTR only (every RTL branch of the C++ source is dropped),
//! no theme system (separation/margins are plain fields with Godot default-theme
//! values), no font/text measurement (a widget's virtual minimum size is only its
//! `custom_minimum_size`), no max-size propagation between containers (a node's
//! combined maximum equals its `custom_maximum_size`), and no z-order handling
//! (children keep [`UiNode::children`] order).

use crate::game_ui::{UiNode, UiRect};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One of the four control edges, indexed as in Godot's `Side` enum
/// (Left = 0, Top = 1, Right = 2, Bottom = 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UiSide {
    Left,
    Top,
    Right,
    Bottom,
}

impl UiSide {
    /// Godot side index: 0 = Left, 1 = Top, 2 = Right, 3 = Bottom.
    pub const fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Top => 1,
            Self::Right => 2,
            Self::Bottom => 3,
        }
    }
}

/// 2D size with f32 components (Godot `Size2`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UiSize {
    pub width: f32,
    pub height: f32,
}

impl UiSize {
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    pub const fn zero() -> Self {
        Self {
            width: 0.0,
            height: 0.0,
        }
    }

    /// Extent along `axis` (0 = width/x, 1 = height/y), mirroring Godot's
    /// `Size2[size_index & 1]` indexing used throughout `control.cpp`.
    pub fn extent(&self, axis: usize) -> f32 {
        if axis & 1 == 0 {
            self.width
        } else {
            self.height
        }
    }
}

impl Default for UiSize {
    fn default() -> Self {
        Self::zero()
    }
}

/// How a control grows when its minimum size exceeds the anchor-resolved size
/// (Godot `Control::GrowDirection`). `End` keeps the top-left pinned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum UiGrowDirection {
    Begin,
    #[default]
    End,
    Both,
}

/// Godot `Control::SizeFlags` bit values (control.h:79-88), modeled as a `u8` newtype.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UiSizeFlags(u8);

impl UiSizeFlags {
    pub const SIZE_SHRINK_BEGIN: Self = Self(0);
    pub const SIZE_FILL: Self = Self(1);
    pub const SIZE_EXPAND: Self = Self(2);
    pub const SIZE_SHRINK_CENTER: Self = Self(4);
    pub const SIZE_SHRINK_END: Self = Self(8);
    pub const SIZE_MAXIMIZE: Self = Self(16);
    pub const SIZE_EXPAND_FILL: Self = Self(3);

    /// No flags set (Godot `SIZE_SHRINK_BEGIN`).
    pub const fn empty() -> Self {
        Self(0)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// `true` when every flag in `flags` is also set in `self`.
    pub const fn contains(self, flags: Self) -> bool {
        self.0 & flags.0 == flags.0
    }

    pub const fn insert(&mut self, flags: Self) {
        self.0 |= flags.0;
    }

    pub const fn remove(&mut self, flags: Self) {
        self.0 &= !flags.0;
    }

    pub const fn set(&mut self, flags: Self, enable: bool) {
        if enable {
            self.insert(flags);
        } else {
            self.remove(flags);
        }
    }
}

impl Default for UiSizeFlags {
    /// Godot's default size flag is `SIZE_FILL`.
    fn default() -> Self {
        Self::SIZE_FILL
    }
}

impl std::ops::BitOr for UiSizeFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for UiSizeFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// Child alignment for leftover space in a [`UiContainerKind::VBox`] / [`UiContainerKind::HBox`]
/// (Godot `BoxContainer::AlignmentMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum UiAlignment {
    #[default]
    Begin,
    Center,
    End,
}

/// The 16 anchor presets from Godot's `Control::LayoutPreset` (control.h:124-141).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UiAnchorPreset {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    CenterLeft,
    CenterTop,
    CenterRight,
    CenterBottom,
    Center,
    LeftWide,
    TopWide,
    RightWide,
    BottomWide,
    VCenterWide,
    HCenterWide,
    FullRect,
}

/// Resize mode for [`UiControlLayout::apply_anchor_preset`] (Godot `Control::LayoutPresetMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum UiPresetMode {
    #[default]
    MinSize,
    KeepWidth,
    KeepHeight,
    KeepSize,
}

/// Container behavior for a [`UiNode`] (Godot `Container` subclasses). `None` means
/// a plain control positioned by anchors/offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum UiContainerKind {
    #[default]
    None,
    VBox,
    HBox,
    Margin,
    Panel,
}

/// Which anchor group a preset's per-side offset belongs to (control.cpp:1434-1543).
/// `Begin`/`Center`/`End` correspond to anchor ratios 0.0, 0.5, and 1.0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OffsetGroup {
    Begin,
    Center,
    End,
}

/// Static per-preset data: anchor values, grow directions, and the offset group for
/// each side (data table replacing Godot's parallel `switch` statements).
#[derive(Debug, Clone, Copy)]
struct AnchorPresetData {
    preset: UiAnchorPreset,
    anchors: [f32; 4],
    h_grow: UiGrowDirection,
    v_grow: UiGrowDirection,
    offset_groups: [OffsetGroup; 4],
}

/// Preset table in Godot's `LayoutPreset` enum order (control.h:124-141; anchors from
/// control.cpp:1295-1410, offset groups from control.cpp:1434-1543, grow directions
/// from control.cpp:1554-1609).
const ANCHOR_PRESETS: [AnchorPresetData; 16] = [
    // TOP_LEFT
    AnchorPresetData {
        preset: UiAnchorPreset::TopLeft,
        anchors: [0.0, 0.0, 0.0, 0.0],
        h_grow: UiGrowDirection::End,
        v_grow: UiGrowDirection::End,
        offset_groups: [
            OffsetGroup::Begin,
            OffsetGroup::Begin,
            OffsetGroup::Begin,
            OffsetGroup::Begin,
        ],
    },
    // TOP_RIGHT
    AnchorPresetData {
        preset: UiAnchorPreset::TopRight,
        anchors: [1.0, 0.0, 1.0, 0.0],
        h_grow: UiGrowDirection::Begin,
        v_grow: UiGrowDirection::End,
        offset_groups: [
            OffsetGroup::End,
            OffsetGroup::Begin,
            OffsetGroup::End,
            OffsetGroup::Begin,
        ],
    },
    // BOTTOM_LEFT
    AnchorPresetData {
        preset: UiAnchorPreset::BottomLeft,
        anchors: [0.0, 1.0, 0.0, 1.0],
        h_grow: UiGrowDirection::End,
        v_grow: UiGrowDirection::Begin,
        offset_groups: [
            OffsetGroup::Begin,
            OffsetGroup::End,
            OffsetGroup::Begin,
            OffsetGroup::End,
        ],
    },
    // BOTTOM_RIGHT
    AnchorPresetData {
        preset: UiAnchorPreset::BottomRight,
        anchors: [1.0, 1.0, 1.0, 1.0],
        h_grow: UiGrowDirection::Begin,
        v_grow: UiGrowDirection::Begin,
        offset_groups: [
            OffsetGroup::End,
            OffsetGroup::End,
            OffsetGroup::End,
            OffsetGroup::End,
        ],
    },
    // CENTER_LEFT
    AnchorPresetData {
        preset: UiAnchorPreset::CenterLeft,
        anchors: [0.0, 0.5, 0.0, 0.5],
        h_grow: UiGrowDirection::End,
        v_grow: UiGrowDirection::Both,
        offset_groups: [
            OffsetGroup::Begin,
            OffsetGroup::Center,
            OffsetGroup::Begin,
            OffsetGroup::Center,
        ],
    },
    // CENTER_TOP
    AnchorPresetData {
        preset: UiAnchorPreset::CenterTop,
        anchors: [0.5, 0.0, 0.5, 0.0],
        h_grow: UiGrowDirection::Both,
        v_grow: UiGrowDirection::End,
        offset_groups: [
            OffsetGroup::Center,
            OffsetGroup::Begin,
            OffsetGroup::Center,
            OffsetGroup::Begin,
        ],
    },
    // CENTER_RIGHT
    AnchorPresetData {
        preset: UiAnchorPreset::CenterRight,
        anchors: [1.0, 0.5, 1.0, 0.5],
        h_grow: UiGrowDirection::Begin,
        v_grow: UiGrowDirection::Both,
        offset_groups: [
            OffsetGroup::End,
            OffsetGroup::Center,
            OffsetGroup::End,
            OffsetGroup::Center,
        ],
    },
    // CENTER_BOTTOM
    AnchorPresetData {
        preset: UiAnchorPreset::CenterBottom,
        anchors: [0.5, 1.0, 0.5, 1.0],
        h_grow: UiGrowDirection::Both,
        v_grow: UiGrowDirection::Begin,
        offset_groups: [
            OffsetGroup::Center,
            OffsetGroup::End,
            OffsetGroup::Center,
            OffsetGroup::End,
        ],
    },
    // CENTER
    AnchorPresetData {
        preset: UiAnchorPreset::Center,
        anchors: [0.5, 0.5, 0.5, 0.5],
        h_grow: UiGrowDirection::Both,
        v_grow: UiGrowDirection::Both,
        offset_groups: [
            OffsetGroup::Center,
            OffsetGroup::Center,
            OffsetGroup::Center,
            OffsetGroup::Center,
        ],
    },
    // LEFT_WIDE
    AnchorPresetData {
        preset: UiAnchorPreset::LeftWide,
        anchors: [0.0, 0.0, 0.0, 1.0],
        h_grow: UiGrowDirection::End,
        v_grow: UiGrowDirection::Both,
        offset_groups: [
            OffsetGroup::Begin,
            OffsetGroup::Begin,
            OffsetGroup::Begin,
            OffsetGroup::End,
        ],
    },
    // TOP_WIDE
    AnchorPresetData {
        preset: UiAnchorPreset::TopWide,
        anchors: [0.0, 0.0, 1.0, 0.0],
        h_grow: UiGrowDirection::Both,
        v_grow: UiGrowDirection::End,
        offset_groups: [
            OffsetGroup::Begin,
            OffsetGroup::Begin,
            OffsetGroup::End,
            OffsetGroup::Begin,
        ],
    },
    // RIGHT_WIDE
    AnchorPresetData {
        preset: UiAnchorPreset::RightWide,
        anchors: [1.0, 0.0, 1.0, 1.0],
        h_grow: UiGrowDirection::Begin,
        v_grow: UiGrowDirection::Both,
        offset_groups: [
            OffsetGroup::End,
            OffsetGroup::Begin,
            OffsetGroup::End,
            OffsetGroup::End,
        ],
    },
    // BOTTOM_WIDE
    AnchorPresetData {
        preset: UiAnchorPreset::BottomWide,
        anchors: [0.0, 1.0, 1.0, 1.0],
        h_grow: UiGrowDirection::Both,
        v_grow: UiGrowDirection::Begin,
        offset_groups: [
            OffsetGroup::Begin,
            OffsetGroup::End,
            OffsetGroup::End,
            OffsetGroup::End,
        ],
    },
    // VCENTER_WIDE
    AnchorPresetData {
        preset: UiAnchorPreset::VCenterWide,
        anchors: [0.5, 0.0, 0.5, 1.0],
        h_grow: UiGrowDirection::Both,
        v_grow: UiGrowDirection::Both,
        offset_groups: [
            OffsetGroup::Center,
            OffsetGroup::Begin,
            OffsetGroup::Center,
            OffsetGroup::End,
        ],
    },
    // HCENTER_WIDE
    AnchorPresetData {
        preset: UiAnchorPreset::HCenterWide,
        anchors: [0.0, 0.5, 1.0, 0.5],
        h_grow: UiGrowDirection::Both,
        v_grow: UiGrowDirection::Both,
        offset_groups: [
            OffsetGroup::Begin,
            OffsetGroup::Center,
            OffsetGroup::End,
            OffsetGroup::Center,
        ],
    },
    // FULL_RECT
    AnchorPresetData {
        preset: UiAnchorPreset::FullRect,
        anchors: [0.0, 0.0, 1.0, 1.0],
        h_grow: UiGrowDirection::Both,
        v_grow: UiGrowDirection::Both,
        offset_groups: [
            OffsetGroup::Begin,
            OffsetGroup::Begin,
            OffsetGroup::End,
            OffsetGroup::End,
        ],
    },
];

/// Per-node layout state: Godot's `Control` anchors/offsets/grow/size-flags plus the
/// plain-field container settings this slice uses in place of the theme system.
///
/// `anchor` and `offset` are RAW ARRAYS indexed by [`UiSide`] (control.h:231-232);
/// the `(side + 2) % 4` pairing and `size[i & 1]` axis indexing are load-bearing, so
/// they are deliberately not modeled as `Rect` + `Vec4`. Anchors are ratios
/// (0.0 = BEGIN, 1.0 = END, 0.5 = centred); offsets are signed pixel distances from
/// the anchor edge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiControlLayout {
    /// Anchor ratios per [`UiSide`]: `[left, top, right, bottom]`.
    pub anchor: [f32; 4],
    /// Signed pixel offsets per [`UiSide`]: `[left, top, right, bottom]`.
    pub offset: [f32; 4],
    pub h_grow: UiGrowDirection,
    pub v_grow: UiGrowDirection,
    pub h_size_flags: UiSizeFlags,
    pub v_size_flags: UiSizeFlags,
    /// Relative share of stretch space for EXPAND children (Godot `stretch_ratio`).
    pub stretch_ratio: f32,
    /// Virtual minimum size; in this slice the only minimum contribution
    /// (text measurement arrives in a later slice).
    pub custom_minimum_size: UiSize,
    /// `-1` per axis means unlimited.
    pub custom_maximum_size: UiSize,
    pub container: UiContainerKind,
    pub alignment: UiAlignment,
    /// BoxContainer separation in pixels (Godot default theme value: 4).
    pub separation: i32,
    /// MarginContainer margins `[left, top, right, bottom]` (Godot default theme: 0).
    pub margins: [i32; 4],
    /// PanelContainer stylebox minimum size (insets the content rect).
    pub panel_content_margin: UiSize,
    /// PanelContainer stylebox offset (shifts the content rect).
    pub panel_content_offset: UiSize,
}

impl Default for UiControlLayout {
    /// Godot effective defaults (control.h:231-237): anchors/offsets 0, grow End,
    /// size flags FILL, stretch ratio 1.0, min (0,0), max (-1,-1) = unlimited.
    fn default() -> Self {
        Self {
            anchor: [0.0; 4],
            offset: [0.0; 4],
            h_grow: UiGrowDirection::End,
            v_grow: UiGrowDirection::End,
            h_size_flags: UiSizeFlags::SIZE_FILL,
            v_size_flags: UiSizeFlags::SIZE_FILL,
            stretch_ratio: 1.0,
            custom_minimum_size: UiSize::zero(),
            custom_maximum_size: UiSize::new(-1.0, -1.0),
            container: UiContainerKind::None,
            alignment: UiAlignment::Begin,
            separation: 4,
            margins: [0; 4],
            panel_content_margin: UiSize::zero(),
            panel_content_offset: UiSize::zero(),
        }
    }
}

impl UiControlLayout {
    /// Left-aligned fill for an anchored HUD meter. Apply to a child of a plain
    /// track panel. Reassign the layout when the value changes. An empty meter
    /// still has a bottom anchor, so it never falls back to an absolute rect.
    pub fn horizontal_fill(fraction: f32) -> Self {
        let fraction = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            anchor: [0.0, 0.0, fraction, 1.0],
            ..Default::default()
        }
    }

    /// `true` for Godot's position-mode semantics (anchors and offsets all zero);
    /// such nodes keep [`UiNode::rect`] as their authoritative absolute rect
    /// (see [`resolve_ui_tree`]).
    pub fn is_position_mode(&self) -> bool {
        self.anchor == [0.0; 4] && self.offset == [0.0; 4]
    }

    /// Applies an anchor preset, mirroring `set_anchors_and_offsets_preset`
    /// (control.cpp:1548-1552). `size`/`min_size` are supplied by the caller because
    /// Godot reads them from `get_size()` / `get_bound_minimum_size()`, which this
    /// pure-data port does not own.
    pub fn apply_anchor_preset(
        &mut self,
        preset: UiAnchorPreset,
        mode: UiPresetMode,
        margin: i32,
        size: UiSize,
        min_size: UiSize,
    ) {
        let data = ANCHOR_PRESETS[preset as usize];

        // Godot quirk (control.cpp:1418-1424): KeepHeight rewrites the WIDTH from
        // the minimum size, and KeepWidth rewrites the HEIGHT from the minimum size.
        let (w, h) = match mode {
            UiPresetMode::MinSize => (min_size.width, min_size.height),
            UiPresetMode::KeepWidth => (size.width, min_size.height),
            UiPresetMode::KeepHeight => (min_size.width, size.height),
            UiPresetMode::KeepSize => (size.width, size.height),
        };

        self.anchor = data.anchors;
        self.h_grow = data.h_grow;
        self.v_grow = data.v_grow;

        let m = margin as f32;
        for (i, group) in data.offset_groups.iter().enumerate() {
            // Sides 0/2 are horizontal extents, sides 1/3 vertical.
            let extent = if i & 1 == 0 { w } else { h };
            // Sides 0 (Left) and 1 (Top) are the "leading" edges; sides 2 (Right)
            // and 3 (Bottom) are the "trailing" edges. Per set_offsets_preset
            // (control.cpp): leading Begin offset is the margin itself, trailing
            // Begin offset is extent + margin; leading Center offset is -extent / 2,
            // trailing Center offset is +extent / 2; leading End offset is
            // -extent - margin, trailing End offset is -margin.
            self.offset[i] = match group {
                OffsetGroup::Begin => {
                    if i < 2 {
                        m
                    } else {
                        extent + m
                    }
                }
                OffsetGroup::Center => {
                    if i < 2 {
                        -extent / 2.0
                    } else {
                        extent / 2.0
                    }
                }
                OffsetGroup::End => {
                    if i < 2 {
                        -extent - m
                    } else {
                        -m
                    }
                }
            };
        }
    }

    /// Inverse of the preset table: exact anchor match returns the preset,
    /// otherwise `None` ("custom"), mirroring `_get_anchors_layout_preset`
    /// (control.cpp:1000-1073). Godot compares with exact float equality; the
    /// slice spec suggested a 1e-4 epsilon, but the C++ source wins (see report).
    pub fn detect_preset(&self) -> Option<UiAnchorPreset> {
        for data in ANCHOR_PRESETS.iter() {
            if (0..4).all(|s| self.anchor[s] == data.anchors[s]) {
                return Some(data.preset);
            }
        }
        None
    }
}

/// Computes the four edge positions from anchor/offset arrays against a parent
/// size (control.cpp:1042-1047): `edge[i] = offset[i] + anchor[i] * parent.size[i & 1]`.
pub fn compute_edge_positions(
    offset: &[f32; 4],
    anchor: &[f32; 4],
    parent_size: UiSize,
) -> [f32; 4] {
    let mut edges = [0.0f32; 4];
    for i in 0..4 {
        edges[i] = offset[i] + anchor[i] * parent_size.extent(i);
    }
    edges
}

/// Applies grow-direction and min/max clamping to an (possibly negative) anchor
/// resolved rect (control.cpp:1049-1096, LTR only). Minimum is applied first, then
/// maximum, with the maximum shifting from the already-min-clamped size.
pub fn apply_grow_clamp(
    pos: (f32, f32),
    size: UiSize,
    h_grow: UiGrowDirection,
    v_grow: UiGrowDirection,
    min: UiSize,
    max: UiSize,
) -> ((f32, f32), UiSize) {
    let (mut x, mut y) = pos;
    let mut size = size;

    if min.width > size.width {
        match h_grow {
            UiGrowDirection::Begin => x += size.width - min.width,
            UiGrowDirection::Both => x += 0.5 * (size.width - min.width),
            UiGrowDirection::End => {}
        }
        size.width = min.width;
    }
    if max.width >= 0.0 && max.width < size.width {
        match h_grow {
            UiGrowDirection::Begin => x += size.width - max.width,
            UiGrowDirection::Both => x += 0.5 * (size.width - max.width),
            UiGrowDirection::End => {}
        }
        size.width = max.width;
    }

    if min.height > size.height {
        match v_grow {
            UiGrowDirection::Begin => y += size.height - min.height,
            UiGrowDirection::Both => y += 0.5 * (size.height - min.height),
            UiGrowDirection::End => {}
        }
        size.height = min.height;
    }
    if max.height >= 0.0 && max.height < size.height {
        match v_grow {
            UiGrowDirection::Begin => y += size.height - max.height,
            UiGrowDirection::Both => y += 0.5 * (size.height - max.height),
            UiGrowDirection::End => {}
        }
        size.height = max.height;
    }

    ((x, y), size)
}

/// Resolves a node's own rect from its anchors/offsets against `parent_rect`,
/// applying grow + min/max clamping with the node's combined min/max
/// (control.cpp:2343-2349). The returned rect is local to `parent_rect`.
pub fn resolve_anchor_rect(
    layout: &UiControlLayout,
    parent_rect: UiRect,
    min: UiSize,
    max: UiSize,
) -> UiRect {
    let parent_size = UiSize::new(parent_rect.width, parent_rect.height);
    let edges = compute_edge_positions(&layout.offset, &layout.anchor, parent_size);
    let pos = (edges[0], edges[1]);
    let size = UiSize::new(edges[2] - edges[0], edges[3] - edges[1]);
    let ((x, y), size) = apply_grow_clamp(pos, size, layout.h_grow, layout.v_grow, min, max);
    UiRect::new(x, y, size.width, size.height)
}

/// Metrics of a child control as seen by its parent container.
///
/// `min` is the child's bound minimum size (combined minimum clamped by its
/// maximum), `desired` its bound desired size, and `max` its combined maximum
/// (equal to `custom_maximum_size` in this slice — parent max propagation is
/// deferred).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiChildMetrics {
    pub visible: bool,
    pub min: UiSize,
    pub desired: UiSize,
    pub max: UiSize,
    pub h_flags: UiSizeFlags,
    pub v_flags: UiSizeFlags,
    pub stretch_ratio: f32,
}

/// Fits a child into `candidate` per container.cpp:133-178 (LTR only): FILL axes
/// take the full available extent; other axes clamp `desired` between `min` and the
/// available extent, then apply `max`, then shrink alignment. Note SHRINK_CENTER
/// floors the leftover split while SHRINK_END does not (container.cpp:152-172).
pub fn fit_child_in_rect(candidate: UiRect, metrics: &UiChildMetrics) -> UiRect {
    let mut r = candidate;

    if !metrics.h_flags.contains(UiSizeFlags::SIZE_FILL) {
        let mut final_width = metrics.min.width;
        final_width = metrics.desired.width.min(candidate.width).max(final_width);
        if metrics.max.width >= 0.0 {
            final_width = final_width.min(metrics.max.width);
        }
        r.width = final_width;
        if metrics.h_flags.contains(UiSizeFlags::SIZE_SHRINK_END) {
            r.x += candidate.width - final_width;
        } else if metrics.h_flags.contains(UiSizeFlags::SIZE_SHRINK_CENTER) {
            r.x += ((candidate.width - final_width) / 2.0).floor();
        }
    }

    if !metrics.v_flags.contains(UiSizeFlags::SIZE_FILL) {
        let mut final_height = metrics.min.height;
        final_height = metrics
            .desired
            .height
            .min(candidate.height)
            .max(final_height);
        if metrics.max.height >= 0.0 {
            final_height = final_height.min(metrics.max.height);
        }
        r.height = final_height;
        if metrics.v_flags.contains(UiSizeFlags::SIZE_SHRINK_END) {
            r.y += candidate.height - final_height;
        } else if metrics.v_flags.contains(UiSizeFlags::SIZE_SHRINK_CENTER) {
            r.y += ((candidate.height - final_height) / 2.0).floor();
        }
    }

    r
}

/// `combined_minimum` per control.cpp:2309-2314: `max(virtual_min, custom_min)`.
/// In this slice the virtual minimum is always zero, so this equals `custom_min`.
pub fn combined_minimum_size(virtual_min: UiSize, custom_min: UiSize) -> UiSize {
    UiSize::new(
        virtual_min.width.max(custom_min.width),
        virtual_min.height.max(custom_min.height),
    )
}

/// `bound_minimum` per control.cpp:2328-2341: the combined minimum clamped down
/// by the combined maximum per axis (only where max >= 0).
pub fn bound_minimum_size(combined_min: UiSize, combined_max: UiSize) -> UiSize {
    let width = if combined_max.width >= 0.0 && combined_min.width > combined_max.width {
        combined_max.width
    } else {
        combined_min.width
    };
    let height = if combined_max.height >= 0.0 && combined_min.height > combined_max.height {
        combined_max.height
    } else {
        combined_min.height
    };
    UiSize::new(width, height)
}

/// `bound_desired` per control.cpp:2179-2194: `max(desired, combined_min)` clamped
/// by the combined maximum per axis.
pub fn bound_desired_size(desired: UiSize, combined_min: UiSize, combined_max: UiSize) -> UiSize {
    let mut out = combined_minimum_size(desired, combined_min);
    if combined_max.width >= 0.0 {
        out.width = out.width.min(combined_max.width);
    }
    if combined_max.height >= 0.0 {
        out.height = out.height.min(combined_max.height);
    }
    out
}

/// Virtual minimum size of a container from its children's metrics.
///
/// [`UiContainerKind::None`] yields the base `Container::_get_minimum_size` formula
/// (container.cpp:94-114): per-axis maximum of visible children's bound minimums,
/// with the MAXIMIZE/custom-max substitution. VBox/HBox use the box sum formula
/// (box_container.cpp:319-353); Margin adds margins (margin_container.cpp:35-42);
/// Panel adds `panel_content_margin` (panel_container.cpp:35-42).
///
/// Invisible children contribute zero. A child with SIZE_MAXIMIZE on an axis and a
/// finite `max[axis]` contributes `max[axis]` instead of its bound minimum on that
/// axis. `separation`, `margins`, and `panel_content_margin` only apply to the
/// respective container kinds.
///
/// Note: [`resolve_ui_tree`] treats `None` nodes as plain controls whose virtual
/// minimum is (0, 0) — a Godot plain `Control` does not aggregate children
/// minimums; only real `Container` subclasses do.
pub fn container_minimum_size(
    kind: UiContainerKind,
    children: &[UiChildMetrics],
    separation: i32,
    margins: [i32; 4],
    panel_content_margin: UiSize,
) -> UiSize {
    match kind {
        UiContainerKind::None => base_container_minimum(children),
        UiContainerKind::VBox => box_minimum(children, separation, false, true),
        UiContainerKind::HBox => box_minimum(children, separation, false, false),
        UiContainerKind::Margin => {
            let base = base_container_minimum(children);
            UiSize::new(
                base.width + (margins[0] + margins[2]) as f32,
                base.height + (margins[1] + margins[3]) as f32,
            )
        }
        UiContainerKind::Panel => UiSize::new(
            base_container_minimum(children).width + panel_content_margin.width,
            base_container_minimum(children).height + panel_content_margin.height,
        ),
    }
}

/// Virtual desired size of a container from its children's metrics
/// (box_container.cpp:359-361 via `_get_minimum_size(true)`,
/// margin_container.cpp:44-61, panel_container.cpp:44-60). Plain containers have no
/// desired hook, so `None` yields (0, 0).
pub fn container_desired_size(
    kind: UiContainerKind,
    children: &[UiChildMetrics],
    separation: i32,
    margins: [i32; 4],
    panel_content_margin: UiSize,
) -> UiSize {
    match kind {
        UiContainerKind::None => UiSize::zero(),
        UiContainerKind::VBox => box_minimum(children, separation, true, true),
        UiContainerKind::HBox => box_minimum(children, separation, true, false),
        UiContainerKind::Margin => {
            let base = max_children_desired(children);
            UiSize::new(
                base.width + (margins[0] + margins[2]) as f32,
                base.height + (margins[1] + margins[3]) as f32,
            )
        }
        UiContainerKind::Panel => {
            let base = max_children_desired(children);
            UiSize::new(
                base.width + panel_content_margin.width,
                base.height + panel_content_margin.height,
            )
        }
    }
}

/// Base `Container::_get_minimum_size` (container.cpp:94-114): per-axis maximum of
/// visible children's bound minimums, with the MAXIMIZE/custom-max substitution.
fn base_container_minimum(children: &[UiChildMetrics]) -> UiSize {
    let mut min = UiSize::zero();
    for c in children.iter().filter(|c| c.visible) {
        let width = if c.h_flags.contains(UiSizeFlags::SIZE_MAXIMIZE) && c.max.width >= 0.0 {
            c.max.width
        } else {
            c.min.width
        };
        let height = if c.v_flags.contains(UiSizeFlags::SIZE_MAXIMIZE) && c.max.height >= 0.0 {
            c.max.height
        } else {
            c.min.height
        };
        min.width = min.width.max(width);
        min.height = min.height.max(height);
    }
    min
}

/// Max of visible children's bound desired sizes (Margin/Panel desired hooks).
fn max_children_desired(children: &[UiChildMetrics]) -> UiSize {
    let mut max = UiSize::zero();
    for c in children.iter().filter(|c| c.visible) {
        max.width = max.width.max(c.desired.width);
        max.height = max.height.max(c.desired.height);
    }
    max
}

/// `BoxContainer::_get_minimum_size` (box_container.cpp:319-353): the main axis sums
/// ceil'd per-child minimums (or desireds when `use_desired`) plus separation once;
/// the other axis is the max of ceil'd per-child minimums. `.ceil()` is applied
/// BEFORE summing, and the MAXIMIZE substitution uses the raw custom max.
fn box_minimum(
    children: &[UiChildMetrics],
    separation: i32,
    use_desired: bool,
    vertical: bool,
) -> UiSize {
    let axis = if vertical { 1 } else { 0 };
    let other = 1 - axis;
    let mut minimum = UiSize::zero();
    let mut count = 0usize;

    for c in children.iter().filter(|c| c.visible) {
        let source = if use_desired { c.desired } else { c.min };
        let ceiled = UiSize::new(source.extent(0).ceil(), source.extent(1).ceil());
        let axis_flags = if vertical { c.v_flags } else { c.h_flags };
        let other_flags = if vertical { c.h_flags } else { c.v_flags };

        let axis_size =
            if axis_flags.contains(UiSizeFlags::SIZE_MAXIMIZE) && c.max.extent(axis) >= 0.0 {
                c.max.extent(axis)
            } else {
                ceiled.extent(axis)
            };
        let other_size =
            if other_flags.contains(UiSizeFlags::SIZE_MAXIMIZE) && c.max.extent(other) >= 0.0 {
                c.max.extent(other)
            } else {
                ceiled.extent(other)
            };

        if axis == 0 {
            minimum.width += axis_size;
            minimum.height = minimum.height.max(other_size);
        } else {
            minimum.height += axis_size;
            minimum.width = minimum.width.max(other_size);
        }
        count += 1;
    }

    if count > 0 {
        let separation_total = (separation * (count as i32 - 1)) as f32;
        if axis == 0 {
            minimum.width += separation_total;
        } else {
            minimum.height += separation_total;
        }
    }

    minimum
}

/// Per-child integer state for [`box_container_resort`] (box_container.cpp:38-45).
#[derive(Debug, Clone, Copy)]
struct MinSizeCache {
    min_size: i32,
    desired_size: i32,
    max_size: i32,
    stretch_ratio: f32,
    will_stretch: bool,
    final_size: i32,
}

/// Godot `MAXIMIZE_STRETCH_FACTOR` (container.h:73).
const MAXIMIZE_STRETCH_FACTOR: f32 = 1e10;

/// Port of `BoxContainer::_resort` (box_container.cpp:47-317), LTR only, operating
/// purely on data: `container_rect` contributes its extents, `children` carries
/// per-child metrics, and the result is one resolved (container-local) rect per
/// VISIBLE child, in child order.
///
/// Godot's Pass 0 (pre-clamping a child's stale cross-axis size) is omitted: this
/// pure function has no child current-rect input, and the emit pass overwrites every
/// child's rect via [`fit_child_in_rect`], so Pass 0 cannot affect the output.
///
/// Integer arithmetic mirrors the C++ `Size2i`/`int` math exactly, including the
/// fractional-pixel error accumulator and the last-stretching-child snap.
pub fn box_container_resort(
    container_rect: UiRect,
    children: &[UiChildMetrics],
    vertical: bool,
    separation: i32,
    alignment: UiAlignment,
) -> Vec<UiRect> {
    let axis = if vertical { 1 } else { 0 };
    // Godot reads `Size2i new_size = get_size()` (box_container.cpp:48), which
    // truncates BOTH axes to integers before any sort math.
    let container_main = (if vertical {
        container_rect.height
    } else {
        container_rect.width
    }) as i32;
    let container_cross = if vertical {
        container_rect.width as i32 as f32
    } else {
        container_rect.height as i32 as f32
    };

    let mut caches: Vec<MinSizeCache> = Vec::new();
    let mut visible: Vec<&UiChildMetrics> = Vec::new();
    let mut combined_min: i32 = 0;
    let mut stretch_space: i32 = 0;
    let mut stretch_ratio_total: f32 = 0.0;
    let mut desired_extra_space: i32 = 0;

    // Pass 1: collect per-child state (invisible children are skipped, matching
    // as_sortable_control's default VISIBLE_IN_TREE mode).
    for c in children.iter().filter(|c| c.visible) {
        let main_flags = if vertical { c.v_flags } else { c.h_flags };
        let mut msc = MinSizeCache {
            min_size: c.min.extent(axis).ceil() as i32,
            desired_size: c.desired.extent(axis).ceil() as i32,
            max_size: c.max.extent(axis).floor() as i32,
            stretch_ratio: 0.0,
            will_stretch: main_flags.contains(UiSizeFlags::SIZE_EXPAND),
            final_size: 0,
        };
        if msc.will_stretch {
            stretch_space += msc.min_size;
            msc.stretch_ratio = c.stretch_ratio;
            if main_flags.contains(UiSizeFlags::SIZE_MAXIMIZE) {
                msc.stretch_ratio *= MAXIMIZE_STRETCH_FACTOR;
            }
            stretch_ratio_total += msc.stretch_ratio;
        }
        combined_min += msc.min_size;
        desired_extra_space += msc.desired_size - msc.min_size;
        msc.final_size = msc.min_size;
        caches.push(msc);
        visible.push(c);
    }

    let count = caches.len();
    if count == 0 {
        return Vec::new();
    }

    // Pass 2: available space on the main axis.
    let mut max_space = container_main;
    max_space -= separation * (count as i32 - 1);
    let mut stretch_diff = max_space - combined_min;
    if stretch_diff < 0 {
        stretch_diff = 0;
    }
    stretch_space += stretch_diff;

    // Pass 3: pre-allocate extra space to children whose desired size exceeds
    // their minimum, in proportion to how much extra space they want.
    if stretch_diff > 0 && desired_extra_space > 0 {
        let space_available_ratio = (stretch_diff as f32 / desired_extra_space as f32).min(1.0);
        for msc in caches.iter_mut() {
            if msc.desired_size > msc.min_size {
                let increase = ((msc.desired_size - msc.min_size) as f32 * space_available_ratio)
                    .floor() as i32;
                if msc.will_stretch {
                    // Raise the minimum so the EXPAND allocation cannot shrink it back.
                    msc.min_size += increase;
                    combined_min += increase;
                } else {
                    stretch_space -= increase;
                }
                msc.final_size += increase;
            }
        }
    }

    // Pass 4: allocate stretch space to EXPAND children by stretch ratio, with a
    // restart loop whenever a child freezes at its min/max.
    while stretch_ratio_total > 0.0 {
        let mut error: f32 = 0.0;
        let mut refit_successful = true;
        for msc in caches.iter_mut() {
            if !msc.will_stretch {
                continue;
            }
            let mut final_pixel_size =
                stretch_space as f32 * msc.stretch_ratio / stretch_ratio_total;
            // Fractional-pixel error accumulator (box_container.cpp:179-184).
            error += final_pixel_size - final_pixel_size as i32 as f32;
            if error >= 1.0 {
                final_pixel_size += 1.0;
                error -= 1.0;
            }
            if final_pixel_size < msc.min_size as f32 {
                msc.will_stretch = false;
                stretch_ratio_total -= msc.stretch_ratio;
                refit_successful = false;
                stretch_space -= msc.min_size;
                msc.final_size = msc.min_size;
                break;
            } else if msc.max_size >= 0 && final_pixel_size > msc.max_size as f32 {
                msc.will_stretch = false;
                stretch_ratio_total -= msc.stretch_ratio;
                refit_successful = false;
                stretch_space -= msc.max_size;
                msc.final_size = msc.max_size;
                break;
            } else {
                msc.final_size = final_pixel_size as i32;
            }
        }
        if refit_successful {
            break;
        }
    }

    // Pass 5: leftover space and alignment offset.
    let mut final_stretch_diff = max_space - combined_min;
    for msc in caches.iter() {
        final_stretch_diff -= msc.final_size - msc.min_size;
    }
    if final_stretch_diff < 0 {
        final_stretch_diff = 0;
    }
    let mut ofs: i32 = match alignment {
        UiAlignment::Begin => 0,
        UiAlignment::Center => final_stretch_diff / 2,
        UiAlignment::End => final_stretch_diff,
    };

    // Pass 6: emit rects (the last stretching child snaps to the container extent).
    let mut first = true;
    let mut rects = Vec::with_capacity(count);
    for (idx, (msc, c)) in caches.iter().zip(visible.iter()).enumerate() {
        if first {
            first = false;
        } else {
            ofs += separation;
        }
        let from = ofs;
        let mut to = ofs + msc.final_size;
        if msc.will_stretch && idx as i32 == count as i32 - 1 {
            to = container_main;
        }
        let size = to - from;
        let candidate = if vertical {
            UiRect::new(0.0, from as f32, container_cross, size as f32)
        } else {
            UiRect::new(from as f32, 0.0, size as f32, container_cross)
        };
        rects.push(fit_child_in_rect(candidate, c));
        ofs = to;
    }
    rects
}

/// Port of `MarginContainer`'s sort (margin_container.cpp:109-124): every visible
/// child gets the same inner rect, computed with int truncation and NOT clamped to
/// >= 0 (negative extents flow into [`fit_child_in_rect`], which clamps via minsize).
pub fn margin_container_sort(
    container_rect: UiRect,
    margins: [i32; 4],
    children: &[UiChildMetrics],
) -> Vec<UiRect> {
    let w = container_rect.width as i32
        - margins[UiSide::Left.index()]
        - margins[UiSide::Right.index()];
    let h = container_rect.height as i32
        - margins[UiSide::Top.index()]
        - margins[UiSide::Bottom.index()];
    let inner = UiRect::new(
        margins[UiSide::Left.index()] as f32,
        margins[UiSide::Top.index()] as f32,
        w as f32,
        h as f32,
    );
    children
        .iter()
        .filter(|c| c.visible)
        .map(|c| fit_child_in_rect(inner, c))
        .collect()
}

/// Port of `PanelContainer`'s sort (panel_container.cpp:99-115): content size is
/// the container size minus `panel_content_margin`, shifted by
/// `panel_content_offset`; every visible child gets that rect.
pub fn panel_container_sort(
    container_rect: UiRect,
    panel_content_margin: UiSize,
    panel_content_offset: UiSize,
    children: &[UiChildMetrics],
) -> Vec<UiRect> {
    let size = UiSize::new(
        container_rect.width - panel_content_margin.width,
        container_rect.height - panel_content_margin.height,
    );
    let content = UiRect::new(
        panel_content_offset.width,
        panel_content_offset.height,
        size.width,
        size.height,
    );
    children
        .iter()
        .filter(|c| c.visible)
        .map(|c| fit_child_in_rect(content, c))
        .collect()
}

/// Resolved rects of a UI tree, keyed by node id. Rects are in viewport-absolute
/// coordinates (Godot `get_global_rect` semantics): a child's resolved rect already
/// includes its parent chain's offsets, so a renderer can draw them directly.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResolvedUi {
    rects: BTreeMap<String, UiRect>,
}

impl ResolvedUi {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, id: &str) -> Option<&UiRect> {
        self.rects.get(id)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.rects.contains_key(id)
    }

    pub fn len(&self) -> usize {
        self.rects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    pub fn iter(&self) -> std::collections::btree_map::Iter<'_, String, UiRect> {
        self.rects.iter()
    }
}

/// Internal per-node size metrics computed by the post-order pass of
/// [`resolve_ui_tree`].
#[derive(Debug, Clone, Copy)]
struct NodeMetrics {
    combined_min: UiSize,
    bound_min: UiSize,
    bound_desired: UiSize,
    combined_max: UiSize,
}

/// Internal metrics tree mirroring the node tree.
struct MetricsNode {
    metrics: NodeMetrics,
    children: Vec<MetricsNode>,
}

/// Builds the [`UiChildMetrics`] view of a child for its parent's container pass.
fn child_metrics(child: &UiNode, m: &NodeMetrics) -> UiChildMetrics {
    UiChildMetrics {
        visible: child.visible,
        min: m.bound_min,
        desired: m.bound_desired,
        max: m.combined_max,
        h_flags: child.layout.h_size_flags,
        v_flags: child.layout.v_size_flags,
        stretch_ratio: child.layout.stretch_ratio,
    }
}

/// Post-order pass: computes combined/bound min and desired sizes for `node`
/// (control.cpp:2309-2341, 2179-2194 plus the container formulas).
fn compute_metrics(node: &UiNode) -> MetricsNode {
    let children: Vec<MetricsNode> = node.children.iter().map(compute_metrics).collect();
    let inputs: Vec<UiChildMetrics> = node
        .children
        .iter()
        .zip(&children)
        .map(|(c, m)| child_metrics(c, &m.metrics))
        .collect();

    let layout = &node.layout;
    // A plain control has no virtual minimum; only container kinds aggregate.
    let virtual_min = if layout.container == UiContainerKind::None {
        UiSize::zero()
    } else {
        container_minimum_size(
            layout.container,
            &inputs,
            layout.separation,
            layout.margins,
            layout.panel_content_margin,
        )
    };
    let virtual_desired = container_desired_size(
        layout.container,
        &inputs,
        layout.separation,
        layout.margins,
        layout.panel_content_margin,
    );

    let combined_max = layout.custom_maximum_size;
    let combined_min = combined_minimum_size(virtual_min, layout.custom_minimum_size);
    let bound_min = bound_minimum_size(combined_min, combined_max);
    let bound_desired = bound_desired_size(virtual_desired, combined_min, combined_max);

    MetricsNode {
        metrics: NodeMetrics {
            combined_min,
            bound_min,
            bound_desired,
            combined_max,
        },
        children,
    }
}

/// Pre-order pass: places `node` (already resolved to `abs_rect`) and recurses into
/// visible children. Container children are placed by the container's sort pass;
/// other children resolve from anchors/offsets against the parent's rect, except
/// position-mode (legacy) children, which keep their absolute `rect`.
fn place_node<'a>(
    node: &'a UiNode,
    metrics: &MetricsNode,
    abs_rect: UiRect,
    emit: &mut impl FnMut(&'a UiNode, UiRect),
) {
    emit(node, abs_rect);

    let origin = (abs_rect.x, abs_rect.y);
    let layout = &node.layout;

    if layout.container != UiContainerKind::None {
        let inputs: Vec<UiChildMetrics> = node
            .children
            .iter()
            .zip(&metrics.children)
            .map(|(c, m)| child_metrics(c, &m.metrics))
            .collect();
        let rects = match layout.container {
            UiContainerKind::VBox => {
                box_container_resort(abs_rect, &inputs, true, layout.separation, layout.alignment)
            }
            UiContainerKind::HBox => box_container_resort(
                abs_rect,
                &inputs,
                false,
                layout.separation,
                layout.alignment,
            ),
            UiContainerKind::Margin => margin_container_sort(abs_rect, layout.margins, &inputs),
            UiContainerKind::Panel => panel_container_sort(
                abs_rect,
                layout.panel_content_margin,
                layout.panel_content_offset,
                &inputs,
            ),
            UiContainerKind::None => Vec::new(),
        };
        let visible = node
            .children
            .iter()
            .zip(&metrics.children)
            .filter(|(c, _)| c.visible);
        for ((child, child_metrics_node), rect) in visible.zip(rects) {
            let child_abs = UiRect::new(
                origin.0 + rect.x,
                origin.1 + rect.y,
                rect.width,
                rect.height,
            );
            place_node(child, child_metrics_node, child_abs, emit);
        }
    } else {
        for (child, child_node) in node.children.iter().zip(&metrics.children) {
            if !child.visible {
                continue;
            }
            let child_abs = if child.layout.is_position_mode() {
                // Legacy absolute rect: authoritative position and size.
                child.rect
            } else {
                let local = resolve_anchor_rect(
                    &child.layout,
                    abs_rect,
                    child_node.metrics.combined_min,
                    child_node.metrics.combined_max,
                );
                UiRect::new(
                    origin.0 + local.x,
                    origin.1 + local.y,
                    local.width,
                    local.height,
                )
            };
            place_node(child, child_node, child_abs, emit);
        }
    }
}

/// Resolves the full UI tree against `viewport` (the root's parent rect).
///
/// Layout rules (Godot semantics):
/// - The root resolves against `viewport`: position-mode roots keep their `rect`;
///   anchored roots resolve their anchors/offsets against the viewport.
/// - A node whose parent is a container is placed by that container's sort pass
///   ([`fit_child_in_rect`]); its own anchors/offsets are ignored.
/// - Otherwise a node resolves from anchors/offsets against its parent's resolved
///   rect. Nodes in position mode (`anchor == [0; 4] && offset == [0; 4]`) keep
///   their legacy absolute `rect` as authoritative — this is what lets existing
///   absolute-rect documents keep working unchanged.
/// - Invisible nodes and their subtrees are skipped (containers already skip
///   invisible children, and this pure pass keeps no stale-rect state).
///
/// Returned rects are viewport-absolute (parent offsets accumulated).
pub fn resolve_ui_tree(root: &UiNode, viewport: UiSize) -> ResolvedUi {
    let mut out = ResolvedUi::new();
    visit_ui_tree(root, viewport, |node, rect| {
        out.rects.insert(node.id.clone(), rect);
    });
    out
}

/// Emit in paint order so runtime frames can keep node references and avoid
/// cloning IDs or losing overlapping siblings in a sorted ID map.
pub(crate) fn visit_ui_tree<'a>(
    root: &'a UiNode,
    viewport: UiSize,
    mut emit: impl FnMut(&'a UiNode, UiRect),
) {
    if !root.visible {
        return;
    }
    let metrics = compute_metrics(root);
    let root_abs = if root.layout.is_position_mode() {
        root.rect
    } else {
        resolve_anchor_rect(
            &root.layout,
            UiRect::new(0.0, 0.0, viewport.width, viewport.height),
            metrics.metrics.combined_min,
            metrics.metrics.combined_max,
        )
    };
    place_node(root, &metrics, root_abs, &mut emit);
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARENT: UiSize = UiSize::new(800.0, 600.0);

    fn forward_resolve(
        layout: &UiControlLayout,
        parent: UiSize,
        min: UiSize,
        max: UiSize,
    ) -> UiRect {
        let edges = compute_edge_positions(&layout.offset, &layout.anchor, parent);
        let pos = (edges[0], edges[1]);
        let size = UiSize::new(edges[2] - edges[0], edges[3] - edges[1]);
        let ((x, y), size) = apply_grow_clamp(pos, size, layout.h_grow, layout.v_grow, min, max);
        UiRect::new(x, y, size.width, size.height)
    }

    fn fill() -> UiSizeFlags {
        UiSizeFlags::SIZE_FILL
    }

    fn expand_fill() -> UiSizeFlags {
        UiSizeFlags::SIZE_EXPAND_FILL
    }

    #[allow(clippy::too_many_arguments)]
    fn child(
        visible: bool,
        min: UiSize,
        desired: UiSize,
        max: UiSize,
        h: UiSizeFlags,
        v: UiSizeFlags,
        ratio: f32,
    ) -> UiChildMetrics {
        UiChildMetrics {
            visible,
            min,
            desired,
            max,
            h_flags: h,
            v_flags: v,
            stretch_ratio: ratio,
        }
    }

    fn zero_rect() -> UiRect {
        UiRect::new(0.0, 0.0, 0.0, 0.0)
    }

    fn panel_node(id: &str, rect: UiRect) -> UiNode {
        UiNode::panel(id, rect, crate::game_ui::UiColor::BLACK)
    }

    /// One row of the preset table test: (preset, anchors, offsets, h_grow,
    /// v_grow, resolved rect).
    type PresetCase = (
        UiAnchorPreset,
        [f32; 4],
        [f32; 4],
        UiGrowDirection,
        UiGrowDirection,
        UiRect,
    );

    #[test]
    fn preset_table_forward_resolution() {
        // P = (800, 600), (w, h) = (100, 50), margin = 0.
        let cases: [PresetCase; 16] = [
            (
                UiAnchorPreset::TopLeft,
                [0.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, 100.0, 50.0],
                UiGrowDirection::End,
                UiGrowDirection::End,
                UiRect::new(0.0, 0.0, 100.0, 50.0),
            ),
            (
                UiAnchorPreset::TopRight,
                [1.0, 0.0, 1.0, 0.0],
                [-100.0, 0.0, 0.0, 50.0],
                UiGrowDirection::Begin,
                UiGrowDirection::End,
                UiRect::new(700.0, 0.0, 100.0, 50.0),
            ),
            (
                UiAnchorPreset::BottomLeft,
                [0.0, 1.0, 0.0, 1.0],
                [0.0, -50.0, 100.0, 0.0],
                UiGrowDirection::End,
                UiGrowDirection::Begin,
                UiRect::new(0.0, 550.0, 100.0, 50.0),
            ),
            (
                UiAnchorPreset::BottomRight,
                [1.0, 1.0, 1.0, 1.0],
                [-100.0, -50.0, 0.0, 0.0],
                UiGrowDirection::Begin,
                UiGrowDirection::Begin,
                UiRect::new(700.0, 550.0, 100.0, 50.0),
            ),
            (
                UiAnchorPreset::CenterLeft,
                [0.0, 0.5, 0.0, 0.5],
                [0.0, -25.0, 100.0, 25.0],
                UiGrowDirection::End,
                UiGrowDirection::Both,
                UiRect::new(0.0, 275.0, 100.0, 50.0),
            ),
            (
                UiAnchorPreset::CenterTop,
                [0.5, 0.0, 0.5, 0.0],
                [-50.0, 0.0, 50.0, 50.0],
                UiGrowDirection::Both,
                UiGrowDirection::End,
                UiRect::new(350.0, 0.0, 100.0, 50.0),
            ),
            (
                UiAnchorPreset::CenterRight,
                [1.0, 0.5, 1.0, 0.5],
                [-100.0, -25.0, 0.0, 25.0],
                UiGrowDirection::Begin,
                UiGrowDirection::Both,
                UiRect::new(700.0, 275.0, 100.0, 50.0),
            ),
            (
                UiAnchorPreset::CenterBottom,
                [0.5, 1.0, 0.5, 1.0],
                [-50.0, -50.0, 50.0, 0.0],
                UiGrowDirection::Both,
                UiGrowDirection::Begin,
                UiRect::new(350.0, 550.0, 100.0, 50.0),
            ),
            (
                UiAnchorPreset::Center,
                [0.5, 0.5, 0.5, 0.5],
                [-50.0, -25.0, 50.0, 25.0],
                UiGrowDirection::Both,
                UiGrowDirection::Both,
                UiRect::new(350.0, 275.0, 100.0, 50.0),
            ),
            (
                UiAnchorPreset::LeftWide,
                [0.0, 0.0, 0.0, 1.0],
                [0.0, 0.0, 100.0, 0.0],
                UiGrowDirection::End,
                UiGrowDirection::Both,
                UiRect::new(0.0, 0.0, 100.0, 600.0),
            ),
            (
                UiAnchorPreset::TopWide,
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 50.0],
                UiGrowDirection::Both,
                UiGrowDirection::End,
                UiRect::new(0.0, 0.0, 800.0, 50.0),
            ),
            (
                UiAnchorPreset::RightWide,
                [1.0, 0.0, 1.0, 1.0],
                [-100.0, 0.0, 0.0, 0.0],
                UiGrowDirection::Begin,
                UiGrowDirection::Both,
                UiRect::new(700.0, 0.0, 100.0, 600.0),
            ),
            (
                UiAnchorPreset::BottomWide,
                [0.0, 1.0, 1.0, 1.0],
                [0.0, -50.0, 0.0, 0.0],
                UiGrowDirection::Both,
                UiGrowDirection::Begin,
                UiRect::new(0.0, 550.0, 800.0, 50.0),
            ),
            (
                UiAnchorPreset::VCenterWide,
                [0.5, 0.0, 0.5, 1.0],
                [-50.0, 0.0, 50.0, 0.0],
                UiGrowDirection::Both,
                UiGrowDirection::Both,
                UiRect::new(350.0, 0.0, 100.0, 600.0),
            ),
            (
                UiAnchorPreset::HCenterWide,
                [0.0, 0.5, 1.0, 0.5],
                [0.0, -25.0, 0.0, 25.0],
                UiGrowDirection::Both,
                UiGrowDirection::Both,
                UiRect::new(0.0, 275.0, 800.0, 50.0),
            ),
            (
                UiAnchorPreset::FullRect,
                [0.0, 0.0, 1.0, 1.0],
                [0.0, 0.0, 0.0, 0.0],
                UiGrowDirection::Both,
                UiGrowDirection::Both,
                UiRect::new(0.0, 0.0, 800.0, 600.0),
            ),
        ];

        for (preset, anchors, offsets, h_grow, v_grow, expected) in cases {
            let mut layout = UiControlLayout::default();
            layout.apply_anchor_preset(
                preset,
                UiPresetMode::KeepSize,
                0,
                UiSize::new(100.0, 50.0),
                UiSize::zero(),
            );
            assert_eq!(layout.anchor, anchors, "anchors for {preset:?}");
            assert_eq!(layout.offset, offsets, "offsets for {preset:?}");
            assert_eq!(layout.h_grow, h_grow, "h_grow for {preset:?}");
            assert_eq!(layout.v_grow, v_grow, "v_grow for {preset:?}");

            let rect = forward_resolve(&layout, PARENT, UiSize::zero(), UiSize::new(-1.0, -1.0));
            assert_eq!(rect, expected, "resolved rect for {preset:?}");
            assert_eq!(layout.detect_preset(), Some(preset));
        }
    }

    #[test]
    fn preset_with_margin() {
        let mut layout = UiControlLayout::default();
        layout.apply_anchor_preset(
            UiAnchorPreset::FullRect,
            UiPresetMode::KeepSize,
            10,
            UiSize::new(100.0, 50.0),
            UiSize::zero(),
        );
        assert_eq!(layout.offset, [10.0, 10.0, -10.0, -10.0]);
        let rect = forward_resolve(&layout, PARENT, UiSize::zero(), UiSize::new(-1.0, -1.0));
        assert_eq!(rect, UiRect::new(10.0, 10.0, 780.0, 580.0));
    }

    #[test]
    fn preset_mode_size_selection() {
        // Godot quirk: KeepHeight rewrites WIDTH from min; KeepWidth rewrites HEIGHT.
        let min = UiSize::new(30.0, 20.0);
        let size = UiSize::new(100.0, 50.0);

        let mut min_size = UiControlLayout::default();
        min_size.apply_anchor_preset(UiAnchorPreset::TopLeft, UiPresetMode::MinSize, 0, size, min);
        assert_eq!(min_size.offset, [0.0, 0.0, 30.0, 20.0]);

        let mut keep_width = UiControlLayout::default();
        keep_width.apply_anchor_preset(
            UiAnchorPreset::TopLeft,
            UiPresetMode::KeepWidth,
            0,
            size,
            min,
        );
        assert_eq!(keep_width.offset, [0.0, 0.0, 100.0, 20.0]);

        let mut keep_height = UiControlLayout::default();
        keep_height.apply_anchor_preset(
            UiAnchorPreset::TopLeft,
            UiPresetMode::KeepHeight,
            0,
            size,
            min,
        );
        assert_eq!(keep_height.offset, [0.0, 0.0, 30.0, 50.0]);

        let mut keep_size = UiControlLayout::default();
        keep_size.apply_anchor_preset(
            UiAnchorPreset::TopLeft,
            UiPresetMode::KeepSize,
            0,
            size,
            min,
        );
        assert_eq!(keep_size.offset, [0.0, 0.0, 100.0, 50.0]);
    }

    #[test]
    fn detect_preset_round_trip_and_custom() {
        let presets = [
            UiAnchorPreset::TopLeft,
            UiAnchorPreset::TopRight,
            UiAnchorPreset::BottomLeft,
            UiAnchorPreset::BottomRight,
            UiAnchorPreset::CenterLeft,
            UiAnchorPreset::CenterTop,
            UiAnchorPreset::CenterRight,
            UiAnchorPreset::CenterBottom,
            UiAnchorPreset::Center,
            UiAnchorPreset::LeftWide,
            UiAnchorPreset::TopWide,
            UiAnchorPreset::RightWide,
            UiAnchorPreset::BottomWide,
            UiAnchorPreset::VCenterWide,
            UiAnchorPreset::HCenterWide,
            UiAnchorPreset::FullRect,
        ];
        for preset in presets {
            let mut layout = UiControlLayout::default();
            layout.apply_anchor_preset(
                preset,
                UiPresetMode::KeepSize,
                0,
                UiSize::zero(),
                UiSize::zero(),
            );
            assert_eq!(layout.detect_preset(), Some(preset));
        }

        let custom = UiControlLayout {
            anchor: [0.2, 0.3, 0.6, 0.8],
            ..Default::default()
        };
        assert_eq!(custom.detect_preset(), None);

        // Godot matches anchors with exact equality: a near-miss is "custom".
        let near = UiControlLayout {
            anchor: [0.0, 0.0, 1.0, 1.0 + 1e-5],
            ..Default::default()
        };
        assert_eq!(near.detect_preset(), None);
    }

    #[test]
    fn grow_clamp_min_per_direction() {
        let min = UiSize::new(120.0, 0.0);
        let max = UiSize::new(-1.0, -1.0);
        let size = UiSize::new(100.0, 50.0);

        let ((x, _), s) = apply_grow_clamp(
            (10.0, 0.0),
            size,
            UiGrowDirection::Begin,
            UiGrowDirection::End,
            min,
            max,
        );
        assert_eq!((x, s.width), (-10.0, 120.0)); // 10 + (100 - 120)

        let ((x, _), s) = apply_grow_clamp(
            (10.0, 0.0),
            size,
            UiGrowDirection::End,
            UiGrowDirection::End,
            min,
            max,
        );
        assert_eq!((x, s.width), (10.0, 120.0)); // top-left pinned

        let ((x, _), s) = apply_grow_clamp(
            (10.0, 0.0),
            size,
            UiGrowDirection::Both,
            UiGrowDirection::End,
            min,
            max,
        );
        assert_eq!((x, s.width), (0.0, 120.0)); // 10 + 0.5 * (100 - 120)
    }

    #[test]
    fn grow_clamp_min_vertical() {
        let min = UiSize::new(0.0, 80.0);
        let max = UiSize::new(-1.0, -1.0);
        let size = UiSize::new(100.0, 50.0);

        let ((_, y), s) = apply_grow_clamp(
            (0.0, 10.0),
            size,
            UiGrowDirection::End,
            UiGrowDirection::Begin,
            min,
            max,
        );
        assert_eq!((y, s.height), (-20.0, 80.0));

        let ((_, y), s) = apply_grow_clamp(
            (0.0, 10.0),
            size,
            UiGrowDirection::End,
            UiGrowDirection::Both,
            min,
            max,
        );
        assert_eq!((y, s.height), (-5.0, 80.0));
    }

    #[test]
    fn grow_clamp_max() {
        // Max clamps from the min-clamped size; -1 means unlimited.
        let min = UiSize::zero();
        let max = UiSize::new(80.0, -1.0);
        let size = UiSize::new(100.0, 50.0);

        let ((x, _), s) = apply_grow_clamp(
            (10.0, 0.0),
            size,
            UiGrowDirection::Begin,
            UiGrowDirection::End,
            min,
            max,
        );
        assert_eq!((x, s.width), (30.0, 80.0)); // 10 + (100 - 80)

        let ((x, _), s) = apply_grow_clamp(
            (10.0, 0.0),
            size,
            UiGrowDirection::End,
            UiGrowDirection::End,
            min,
            max,
        );
        assert_eq!((x, s.width), (10.0, 80.0));

        // Unlimited max on height leaves it untouched.
        let ((_, _), s) = apply_grow_clamp(
            (0.0, 0.0),
            size,
            UiGrowDirection::End,
            UiGrowDirection::End,
            min,
            max,
        );
        assert_eq!(s.height, 50.0);
    }

    #[test]
    fn grow_clamp_max_after_min() {
        // Min clamps up to 120 first; max (80) then clamps from 120, not 100.
        let min = UiSize::new(120.0, 0.0);
        let max = UiSize::new(80.0, -1.0);
        let size = UiSize::new(100.0, 50.0);
        let ((x, _), s) = apply_grow_clamp(
            (10.0, 0.0),
            size,
            UiGrowDirection::Begin,
            UiGrowDirection::End,
            min,
            max,
        );
        // min: x += 100 - 120 -> -10, width 120; max: x += 120 - 80 -> 30, width 80.
        assert_eq!((x, s.width), (30.0, 80.0));
    }

    #[test]
    fn negative_size_forward_resolution_allowed() {
        // anchor[2] < anchor[0] yields a negative width in the raw edge
        // computation (documented Godot behavior); the grow clamp then raises it
        // to the combined minimum (0), with End grow keeping the left edge pinned.
        let layout = UiControlLayout {
            anchor: [0.8, 0.0, 0.2, 1.0],
            ..Default::default()
        };
        let edges = compute_edge_positions(&layout.offset, &layout.anchor, PARENT);
        assert_eq!(edges, [640.0, 0.0, 160.0, 600.0]);

        let rect = forward_resolve(&layout, PARENT, UiSize::zero(), UiSize::new(-1.0, -1.0));
        assert_eq!(rect, UiRect::new(640.0, 0.0, 0.0, 600.0));
    }

    #[test]
    fn fit_child_fill_ignores_metrics() {
        let metrics = child(
            true,
            UiSize::new(200.0, 200.0),
            UiSize::new(50.0, 50.0),
            UiSize::new(30.0, 30.0),
            fill(),
            fill(),
            1.0,
        );
        let rect = fit_child_in_rect(UiRect::new(5.0, 5.0, 100.0, 80.0), &metrics);
        assert_eq!(rect, UiRect::new(5.0, 5.0, 100.0, 80.0));
    }

    #[test]
    fn fit_child_clamps_desired_between_min_and_avail() {
        // desired < min -> min.
        let m = child(
            true,
            UiSize::new(60.0, 0.0),
            UiSize::new(10.0, 0.0),
            UiSize::new(-1.0, -1.0),
            UiSizeFlags::empty(),
            fill(),
            1.0,
        );
        let r = fit_child_in_rect(UiRect::new(0.0, 0.0, 100.0, 50.0), &m);
        assert_eq!((r.width, r.height), (60.0, 50.0));

        // desired > avail -> avail.
        let m = child(
            true,
            UiSize::zero(),
            UiSize::new(500.0, 0.0),
            UiSize::new(-1.0, -1.0),
            UiSizeFlags::empty(),
            fill(),
            1.0,
        );
        let r = fit_child_in_rect(UiRect::new(0.0, 0.0, 100.0, 50.0), &m);
        assert_eq!((r.width, r.height), (100.0, 50.0));

        // max clamps the result.
        let m = child(
            true,
            UiSize::zero(),
            UiSize::new(90.0, 0.0),
            UiSize::new(70.0, -1.0),
            UiSizeFlags::empty(),
            fill(),
            1.0,
        );
        let r = fit_child_in_rect(UiRect::new(0.0, 0.0, 100.0, 50.0), &m);
        assert_eq!(r.width, 70.0);
    }

    #[test]
    fn fit_child_shrink_alignment() {
        // SHRINK_END shifts by the full leftover (no floor).
        let m = child(
            true,
            UiSize::zero(),
            UiSize::new(30.0, 0.0),
            UiSize::new(-1.0, -1.0),
            UiSizeFlags::SIZE_SHRINK_END,
            fill(),
            1.0,
        );
        let r = fit_child_in_rect(UiRect::new(0.0, 0.0, 100.0, 50.0), &m);
        assert_eq!((r.x, r.width), (70.0, 30.0));

        // SHRINK_CENTER floors the leftover split (odd leftover -> floor).
        let m = child(
            true,
            UiSize::zero(),
            UiSize::new(31.0, 0.0),
            UiSize::new(-1.0, -1.0),
            UiSizeFlags::SIZE_SHRINK_CENTER,
            fill(),
            1.0,
        );
        let r = fit_child_in_rect(UiRect::new(0.0, 0.0, 100.0, 50.0), &m);
        assert_eq!((r.x, r.width), (34.0, 31.0)); // floor((100 - 31) / 2) = 34

        // SHRINK_BEGIN keeps position.
        let m = child(
            true,
            UiSize::zero(),
            UiSize::new(30.0, 0.0),
            UiSize::new(-1.0, -1.0),
            UiSizeFlags::empty(),
            fill(),
            1.0,
        );
        let r = fit_child_in_rect(UiRect::new(10.0, 0.0, 100.0, 50.0), &m);
        assert_eq!((r.x, r.width), (10.0, 30.0));
    }

    #[test]
    fn container_minimum_base_and_maximize() {
        let children = [
            child(
                true,
                UiSize::new(10.0, 20.0),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                fill(),
                fill(),
                1.0,
            ),
            child(
                true,
                UiSize::new(30.0, 5.0),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                fill(),
                fill(),
                1.0,
            ),
        ];
        let min =
            container_minimum_size(UiContainerKind::None, &children, 4, [0; 4], UiSize::zero());
        assert_eq!(min, UiSize::new(30.0, 20.0));

        // MAXIMIZE with finite custom max contributes the max instead of the min.
        let children = [child(
            true,
            UiSize::new(10.0, 5.0),
            UiSize::zero(),
            UiSize::new(50.0, 40.0),
            UiSizeFlags::SIZE_FILL | UiSizeFlags::SIZE_MAXIMIZE,
            UiSizeFlags::SIZE_FILL | UiSizeFlags::SIZE_MAXIMIZE,
            1.0,
        )];
        let min =
            container_minimum_size(UiContainerKind::None, &children, 4, [0; 4], UiSize::zero());
        assert_eq!(min, UiSize::new(50.0, 40.0));

        // MAXIMIZE without finite max falls back to the bound min.
        let children = [child(
            true,
            UiSize::new(10.0, 5.0),
            UiSize::zero(),
            UiSize::new(-1.0, -1.0),
            UiSizeFlags::SIZE_FILL | UiSizeFlags::SIZE_MAXIMIZE,
            fill(),
            1.0,
        )];
        let min =
            container_minimum_size(UiContainerKind::None, &children, 4, [0; 4], UiSize::zero());
        assert_eq!(min, UiSize::new(10.0, 5.0));
    }

    #[test]
    fn container_minimum_vbox_sum_ceil_separation() {
        // ceil applied BEFORE summing; separation added once.
        let children = [
            child(
                true,
                UiSize::new(50.0, 10.2),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                fill(),
                fill(),
                1.0,
            ),
            child(
                true,
                UiSize::new(40.0, 10.2),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                fill(),
                fill(),
                1.0,
            ),
            child(
                true,
                UiSize::new(30.0, 0.5),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                fill(),
                fill(),
                1.0,
            ),
        ];
        let min =
            container_minimum_size(UiContainerKind::VBox, &children, 4, [0; 4], UiSize::zero());
        // heights: ceil(10.2) + ceil(10.2) + ceil(0.5) + 4 * 2 = 11 + 11 + 1 + 8 = 31
        assert_eq!(min.height, 31.0);
        // widths: max(50, 40, 30) = 50
        assert_eq!(min.width, 50.0);

        // Invisible child contributes zero.
        let children = [
            child(
                true,
                UiSize::new(50.0, 10.0),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                fill(),
                fill(),
                1.0,
            ),
            child(
                false,
                UiSize::new(500.0, 500.0),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                fill(),
                fill(),
                1.0,
            ),
        ];
        let min =
            container_minimum_size(UiContainerKind::VBox, &children, 4, [0; 4], UiSize::zero());
        assert_eq!(min, UiSize::new(50.0, 10.0));

        // No visible children -> zero.
        let min = container_minimum_size(UiContainerKind::VBox, &[], 4, [0; 4], UiSize::zero());
        assert_eq!(min, UiSize::zero());
    }

    #[test]
    fn container_minimum_margin_and_panel() {
        let children = [child(
            true,
            UiSize::new(20.0, 30.0),
            UiSize::zero(),
            UiSize::new(-1.0, -1.0),
            fill(),
            fill(),
            1.0,
        )];

        let min = container_minimum_size(
            UiContainerKind::Margin,
            &children,
            4,
            [5, 10, 15, 20],
            UiSize::zero(),
        );
        assert_eq!(min, UiSize::new(40.0, 60.0));

        let min = container_minimum_size(
            UiContainerKind::Panel,
            &children,
            4,
            [0; 4],
            UiSize::new(8.0, 12.0),
        );
        assert_eq!(min, UiSize::new(28.0, 42.0));
    }

    #[test]
    fn box_resort_equal_expand_split() {
        // Two EXPAND children split the available space after min + separation.
        let rect = UiRect::new(0.0, 0.0, 200.0, 100.0);
        let children = [
            child(
                true,
                UiSize::new(50.0, 10.0),
                UiSize::new(50.0, 10.0),
                UiSize::new(-1.0, -1.0),
                expand_fill(),
                fill(),
                1.0,
            ),
            child(
                true,
                UiSize::new(50.0, 10.0),
                UiSize::new(50.0, 10.0),
                UiSize::new(-1.0, -1.0),
                expand_fill(),
                fill(),
                1.0,
            ),
        ];
        let rects = box_container_resort(rect, &children, false, 4, UiAlignment::Begin);
        // max_space = 200 - 4 = 196; each share 98; last snaps to 200.
        assert_eq!(rects[0], UiRect::new(0.0, 0.0, 98.0, 100.0));
        assert_eq!(rects[1], UiRect::new(102.0, 0.0, 98.0, 100.0));
    }

    #[test]
    fn box_resort_restart_freeze_below_min() {
        // Child A's stretch share (50) is below its min (80): freeze A, B takes rest.
        let rect = UiRect::new(0.0, 0.0, 100.0, 10.0);
        let children = [
            child(
                true,
                UiSize::new(80.0, 0.0),
                UiSize::new(80.0, 0.0),
                UiSize::new(-1.0, -1.0),
                expand_fill(),
                fill(),
                1.0,
            ),
            child(
                true,
                UiSize::new(10.0, 0.0),
                UiSize::new(10.0, 0.0),
                UiSize::new(-1.0, -1.0),
                expand_fill(),
                fill(),
                1.0,
            ),
        ];
        let rects = box_container_resort(rect, &children, false, 0, UiAlignment::Begin);
        assert_eq!(rects[0], UiRect::new(0.0, 0.0, 80.0, 10.0));
        assert_eq!(rects[1], UiRect::new(80.0, 0.0, 20.0, 10.0));
    }

    #[test]
    fn box_resort_error_accumulator_and_snap() {
        // 3 equal EXPAND children into 10px: shares 3.33 each; the last child snaps
        // to the container extent so sizes sum exactly to 10.
        let rect = UiRect::new(0.0, 0.0, 10.0, 10.0);
        let children = [
            child(
                true,
                UiSize::zero(),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                expand_fill(),
                fill(),
                1.0,
            ),
            child(
                true,
                UiSize::zero(),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                expand_fill(),
                fill(),
                1.0,
            ),
            child(
                true,
                UiSize::zero(),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                expand_fill(),
                fill(),
                1.0,
            ),
        ];
        let rects = box_container_resort(rect, &children, false, 0, UiAlignment::Begin);
        assert_eq!(rects[0].width, 3.0);
        assert_eq!(rects[1].width, 3.0);
        assert_eq!(rects[2].width, 4.0);
        assert_eq!(rects[2].x + rects[2].width, 10.0);

        // 11px into 3 children: the error accumulator bumps the middle child (+1),
        // giving 3 + 4 + 4 = 11 exactly.
        let rect = UiRect::new(0.0, 0.0, 11.0, 10.0);
        let rects = box_container_resort(rect, &children, false, 0, UiAlignment::Begin);
        assert_eq!(rects[0].width, 3.0);
        assert_eq!(rects[1].width, 4.0);
        assert_eq!(rects[2].width, 4.0);
    }

    #[test]
    fn box_resort_maximize_ratio() {
        // MAXIMIZE multiplies the stretch ratio by 1e10, dominating a normal child.
        let rect = UiRect::new(0.0, 0.0, 100.0, 10.0);
        let children = [
            child(
                true,
                UiSize::zero(),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                UiSizeFlags::SIZE_EXPAND_FILL | UiSizeFlags::SIZE_MAXIMIZE,
                fill(),
                1.0,
            ),
            child(
                true,
                UiSize::zero(),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                expand_fill(),
                fill(),
                1.0,
            ),
        ];
        let rects = box_container_resort(rect, &children, false, 0, UiAlignment::Begin);
        assert_eq!(rects[0].width, 100.0);
        assert_eq!(rects[1].width, 0.0);
    }

    #[test]
    fn box_resort_alignment_offsets() {
        // No stretching children -> leftover space is placed per alignment.
        let rect = UiRect::new(0.0, 0.0, 100.0, 10.0);
        let children = [
            child(
                true,
                UiSize::new(10.0, 0.0),
                UiSize::new(10.0, 0.0),
                UiSize::new(-1.0, -1.0),
                fill(),
                fill(),
                1.0,
            ),
            child(
                true,
                UiSize::new(10.0, 0.0),
                UiSize::new(10.0, 0.0),
                UiSize::new(-1.0, -1.0),
                fill(),
                fill(),
                1.0,
            ),
        ];
        // leftover = 100 - 20 = 80.
        let begin = box_container_resort(rect, &children, false, 0, UiAlignment::Begin);
        assert_eq!(begin[0].x, 0.0);
        assert_eq!(begin[1].x, 10.0);

        let center = box_container_resort(rect, &children, false, 0, UiAlignment::Center);
        assert_eq!(center[0].x, 40.0);
        assert_eq!(center[1].x, 50.0);

        let end = box_container_resort(rect, &children, false, 0, UiAlignment::End);
        assert_eq!(end[0].x, 80.0);
        assert_eq!(end[1].x, 90.0);
    }

    #[test]
    fn box_resort_integer_truncation() {
        // Fractional container width truncates (get_size() -> Size2i).
        let rect = UiRect::new(0.0, 0.0, 100.9, 10.0);
        let children = [
            child(
                true,
                UiSize::zero(),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                expand_fill(),
                fill(),
                1.0,
            ),
            child(
                true,
                UiSize::zero(),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                expand_fill(),
                fill(),
                1.0,
            ),
            child(
                true,
                UiSize::zero(),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                expand_fill(),
                fill(),
                1.0,
            ),
        ];
        // max_space = 100; shares 33.33 -> 33, 33, and the last snaps to 100.
        let rects = box_container_resort(rect, &children, false, 0, UiAlignment::Begin);
        assert_eq!(rects[0].width, 33.0);
        assert_eq!(rects[1].width, 33.0);
        assert_eq!(rects[2].width, 34.0);
    }

    #[test]
    fn box_resort_vertical_and_invisible_skip() {
        let rect = UiRect::new(0.0, 0.0, 200.0, 100.0);
        let children = [
            child(
                true,
                UiSize::new(0.0, 30.0),
                UiSize::new(0.0, 30.0),
                UiSize::new(-1.0, -1.0),
                fill(),
                fill(),
                1.0,
            ),
            child(
                false,
                UiSize::new(0.0, 999.0),
                UiSize::new(0.0, 999.0),
                UiSize::new(-1.0, -1.0),
                fill(),
                fill(),
                1.0,
            ),
            child(
                true,
                UiSize::new(0.0, 20.0),
                UiSize::new(0.0, 20.0),
                UiSize::new(-1.0, -1.0),
                fill(),
                expand_fill(),
                1.0,
            ),
        ];
        let rects = box_container_resort(rect, &children, true, 4, UiAlignment::Begin);
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0], UiRect::new(0.0, 0.0, 200.0, 30.0));
        // Visible stretch child snaps: 100 - 30 - 4 = 66.
        assert_eq!(rects[1], UiRect::new(0.0, 34.0, 200.0, 66.0));
    }

    #[test]
    fn box_resort_no_visible_children() {
        let rect = UiRect::new(0.0, 0.0, 100.0, 100.0);
        let children = [child(
            false,
            UiSize::new(10.0, 10.0),
            UiSize::zero(),
            UiSize::new(-1.0, -1.0),
            fill(),
            fill(),
            1.0,
        )];
        assert!(box_container_resort(rect, &children, false, 4, UiAlignment::Begin).is_empty());
    }

    #[test]
    fn margin_container_sort_identical_inner_rect() {
        let rect = UiRect::new(0.0, 0.0, 200.0, 100.0);
        let children = [
            child(
                true,
                UiSize::zero(),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                fill(),
                fill(),
                1.0,
            ),
            child(
                true,
                UiSize::zero(),
                UiSize::zero(),
                UiSize::new(-1.0, -1.0),
                fill(),
                fill(),
                1.0,
            ),
        ];
        let rects = margin_container_sort(rect, [10, 20, 30, 40], &children);
        let expected = UiRect::new(10.0, 20.0, 160.0, 40.0);
        assert_eq!(rects, vec![expected, expected]);
    }

    #[test]
    fn margin_container_sort_negative_inner_extent() {
        // Container smaller than margins: inner extent goes negative; fit clamps
        // via minsize on non-FILL axes.
        let rect = UiRect::new(0.0, 0.0, 20.0, 10.0);
        let children = [child(
            true,
            UiSize::new(5.0, 5.0),
            UiSize::new(5.0, 5.0),
            UiSize::new(-1.0, -1.0),
            UiSizeFlags::empty(),
            UiSizeFlags::empty(),
            1.0,
        )];
        let rects = margin_container_sort(rect, [10, 10, 10, 10], &children);
        // Inner rect (10, 10, 0, -10); desired/min clamp both axes to 5.
        assert_eq!(rects[0], UiRect::new(10.0, 10.0, 5.0, 5.0));
    }

    #[test]
    fn panel_container_sort_inset() {
        let rect = UiRect::new(0.0, 0.0, 200.0, 100.0);
        let children = [child(
            true,
            UiSize::zero(),
            UiSize::zero(),
            UiSize::new(-1.0, -1.0),
            fill(),
            fill(),
            1.0,
        )];
        let rects = panel_container_sort(
            rect,
            UiSize::new(10.0, 20.0),
            UiSize::new(5.0, 7.0),
            &children,
        );
        assert_eq!(rects[0], UiRect::new(5.0, 7.0, 190.0, 80.0));
    }

    #[test]
    fn serde_legacy_node_deserializes_with_default_layout() {
        let json = r#"{
            "id": "legacy",
            "rect": { "x": 10.0, "y": 20.0, "width": 100.0, "height": 50.0 },
            "visible": true,
            "kind": { "Label": { "text": "hi", "color": { "r": 1.0, "g": 1.0, "b": 1.0, "a": 1.0 }, "font_size": 14.0 } },
            "children": []
        }"#;
        let node: UiNode = serde_json::from_str(json).unwrap();
        assert_eq!(node.layout, UiControlLayout::default());
        assert!(node.layout.is_position_mode());

        // Round-trip with an explicit layout.
        let mut layout = UiControlLayout::default();
        layout.apply_anchor_preset(
            UiAnchorPreset::FullRect,
            UiPresetMode::KeepSize,
            0,
            UiSize::new(10.0, 10.0),
            UiSize::zero(),
        );
        layout.container = UiContainerKind::VBox;
        layout.separation = 8;
        let mut anchored = UiNode::panel("anchored", zero_rect(), crate::game_ui::UiColor::BLACK);
        anchored.layout = layout.clone();
        let json = serde_json::to_string(&anchored).unwrap();
        let restored: UiNode = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.layout, layout);
        assert_eq!(
            restored.layout.detect_preset(),
            Some(UiAnchorPreset::FullRect)
        );
    }

    #[test]
    fn resolve_ui_tree_end_to_end() {
        let viewport = UiSize::new(800.0, 600.0);

        // Root: legacy viewport-sized panel.
        let mut root = panel_node("root", UiRect::new(0.0, 0.0, 800.0, 600.0));

        // (a) FULL_RECT anchored background panel.
        let mut bg = panel_node("bg", zero_rect());
        bg.layout.apply_anchor_preset(
            UiAnchorPreset::FullRect,
            UiPresetMode::KeepSize,
            0,
            UiSize::new(100.0, 50.0),
            UiSize::zero(),
        );
        root.add_child(bg);

        // (b) CENTER preset button with a custom minimum size.
        let mut btn = UiNode::button("btn", zero_rect(), "OK");
        btn.layout.custom_minimum_size = UiSize::new(100.0, 40.0);
        btn.layout.apply_anchor_preset(
            UiAnchorPreset::Center,
            UiPresetMode::KeepSize,
            0,
            UiSize::new(100.0, 40.0),
            UiSize::new(100.0, 40.0),
        );
        root.add_child(btn);

        // (c) VBox container anchored left-wide with three children.
        let mut list = panel_node("list", zero_rect());
        list.layout.container = UiContainerKind::VBox;
        list.layout.apply_anchor_preset(
            UiAnchorPreset::LeftWide,
            UiPresetMode::KeepSize,
            0,
            UiSize::new(200.0, 300.0),
            UiSize::zero(),
        );
        let mut c1 = UiNode::label("c1", zero_rect(), "one");
        c1.layout.custom_minimum_size = UiSize::new(180.0, 30.0);
        let mut c2 = UiNode::label("c2", zero_rect(), "two");
        c2.layout.custom_minimum_size = UiSize::new(180.0, 30.0);
        let mut c3 = UiNode::label("c3", zero_rect(), "three");
        c3.layout.v_size_flags = UiSizeFlags::SIZE_EXPAND_FILL;
        list.add_child(c1);
        list.add_child(c2);
        list.add_child(c3);
        root.add_child(list);

        let resolved = resolve_ui_tree(&root, viewport);

        assert_eq!(
            resolved.get("root"),
            Some(&UiRect::new(0.0, 0.0, 800.0, 600.0))
        );
        assert_eq!(
            resolved.get("bg"),
            Some(&UiRect::new(0.0, 0.0, 800.0, 600.0))
        );
        assert_eq!(
            resolved.get("btn"),
            Some(&UiRect::new(350.0, 280.0, 100.0, 40.0))
        );
        assert_eq!(
            resolved.get("list"),
            Some(&UiRect::new(0.0, 0.0, 200.0, 600.0))
        );
        // VBox: max_space = 600 - 4 * 2 = 592; stretch child takes the rest.
        assert_eq!(
            resolved.get("c1"),
            Some(&UiRect::new(0.0, 0.0, 200.0, 30.0))
        );
        assert_eq!(
            resolved.get("c2"),
            Some(&UiRect::new(0.0, 34.0, 200.0, 30.0))
        );
        assert_eq!(
            resolved.get("c3"),
            Some(&UiRect::new(0.0, 68.0, 200.0, 532.0))
        );
        // root + bg + btn + list + 3 VBox children.
        assert_eq!(resolved.len(), 7);
    }

    #[test]
    fn resolve_ui_tree_skips_invisible_subtrees() {
        let mut root = panel_node("root", UiRect::new(0.0, 0.0, 100.0, 100.0));
        let mut hidden = panel_node("hidden", UiRect::new(0.0, 0.0, 50.0, 50.0));
        hidden.visible = false;
        hidden.add_child(panel_node("deep", UiRect::new(0.0, 0.0, 10.0, 10.0)));
        root.add_child(hidden);
        root.add_child(panel_node("shown", UiRect::new(10.0, 10.0, 20.0, 20.0)));

        let resolved = resolve_ui_tree(&root, UiSize::new(800.0, 600.0));
        assert!(!resolved.contains("hidden"));
        assert!(!resolved.contains("deep"));
        assert_eq!(resolved.len(), 2);

        root.visible = false;
        assert!(resolve_ui_tree(&root, UiSize::new(800.0, 600.0)).is_empty());
    }

    #[test]
    fn resolve_ui_tree_anchored_root_and_margin_container() {
        // Anchored root fills the viewport; a Margin container inside it insets children.
        let mut root = panel_node("root", zero_rect());
        root.layout.apply_anchor_preset(
            UiAnchorPreset::FullRect,
            UiPresetMode::KeepSize,
            0,
            UiSize::new(10.0, 10.0),
            UiSize::zero(),
        );

        let mut margin = panel_node("margin", zero_rect());
        margin.layout.container = UiContainerKind::Margin;
        margin.layout.margins = [8, 8, 8, 8];
        margin.layout.apply_anchor_preset(
            UiAnchorPreset::FullRect,
            UiPresetMode::KeepSize,
            0,
            UiSize::new(10.0, 10.0),
            UiSize::zero(),
        );
        let mut inner = UiNode::button("inner", zero_rect(), "Go");
        inner.layout.custom_minimum_size = UiSize::new(40.0, 20.0);
        // Non-FILL flags so the button keeps its minimum size inside the inner rect.
        inner.layout.h_size_flags = UiSizeFlags::empty();
        inner.layout.v_size_flags = UiSizeFlags::empty();
        margin.add_child(inner);
        root.add_child(margin);

        let resolved = resolve_ui_tree(&root, UiSize::new(640.0, 480.0));
        assert_eq!(
            resolved.get("root"),
            Some(&UiRect::new(0.0, 0.0, 640.0, 480.0))
        );
        assert_eq!(
            resolved.get("margin"),
            Some(&UiRect::new(0.0, 0.0, 640.0, 480.0))
        );
        // Inner rect: (8, 8, 624, 464); non-FILL axes clamp desired (0,0) up to min.
        assert_eq!(
            resolved.get("inner"),
            Some(&UiRect::new(8.0, 8.0, 40.0, 20.0))
        );
    }

    #[test]
    fn resolve_ui_tree_legacy_child_keeps_absolute_rect() {
        let mut root = panel_node("root", UiRect::new(0.0, 0.0, 800.0, 600.0));
        root.add_child(panel_node("legacy", UiRect::new(12.0, 34.0, 56.0, 78.0)));
        let resolved = resolve_ui_tree(&root, UiSize::new(800.0, 600.0));
        assert_eq!(
            resolved.get("legacy"),
            Some(&UiRect::new(12.0, 34.0, 56.0, 78.0))
        );
    }

    #[test]
    fn resolve_ui_tree_panel_container_children_inset() {
        let mut root = panel_node("root", UiRect::new(0.0, 0.0, 300.0, 200.0));
        let mut panel = panel_node("panel", UiRect::new(20.0, 20.0, 200.0, 100.0));
        panel.layout.container = UiContainerKind::Panel;
        panel.layout.panel_content_margin = UiSize::new(10.0, 15.0);
        panel.layout.panel_content_offset = UiSize::new(2.0, 3.0);
        let mut label = UiNode::label("label", zero_rect(), "x");
        label.layout.custom_minimum_size = UiSize::new(50.0, 20.0);
        // Non-FILL flags so the label keeps its minimum size inside the content rect.
        label.layout.h_size_flags = UiSizeFlags::empty();
        label.layout.v_size_flags = UiSizeFlags::empty();
        panel.add_child(label);
        root.add_child(panel);

        let resolved = resolve_ui_tree(&root, UiSize::new(800.0, 600.0));
        // Panel content rect local: (2, 3, 190, 85); absolute origin (20, 20).
        assert_eq!(
            resolved.get("label"),
            Some(&UiRect::new(22.0, 23.0, 50.0, 20.0))
        );
    }
}
