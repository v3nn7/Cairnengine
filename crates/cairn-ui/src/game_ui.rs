//! Serializable UI documents, menus and resolution-independent game frames.
//!
//! Use [`GameUi::frame`] for both drawing and input in screen pixels. The
//! original [`GameUi::hit_test`] works directly on authored document rectangles.
//! See `cargo run -p cairn-ui --example pause_menu` for a complete SVG backend.

mod frame;
pub use frame::{UiFrame, UiPlacedNode, UiPrimitive, UiViewport};

use crate::control_layout::{UiContainerKind, UiControlLayout, UiGrowDirection, UiSize};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Axis-aligned rectangle in UI coordinates (top-left origin).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct UiRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl UiRect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns `true` if point `(px, py)` lies within this rectangle (inclusive edges).
    pub fn contains(&self, px: f32, py: f32) -> bool {
        if self.width < 0.0 || self.height < 0.0 {
            return false;
        }
        px >= self.x && px <= self.x + self.width && py >= self.y && py <= self.y + self.height
    }
}

/// Linear RGBA color for UI widgets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UiColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl UiColor {
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const WHITE: Self = Self::rgba(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Self = Self::rgba(0.0, 0.0, 0.0, 1.0);
    pub const TRANSPARENT: Self = Self::rgba(0.0, 0.0, 0.0, 0.0);
}

impl Default for UiColor {
    fn default() -> Self {
        Self::WHITE
    }
}

/// Widget payload for a [`UiNode`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum UiNodeKind {
    Panel {
        background: UiColor,
    },
    Label {
        text: String,
        color: UiColor,
        font_size: f32,
    },
    Button {
        text: String,
        enabled: bool,
    },
    Slider {
        label: String,
        value: f32,
        min: f32,
        max: f32,
    },
    Toggle {
        label: String,
        checked: bool,
    },
}

/// A single node in a serializable UI tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiNode {
    pub id: String,
    pub rect: UiRect,
    pub visible: bool,
    pub kind: UiNodeKind,
    pub children: Vec<UiNode>,
    /// Anchor/offset layout state (Godot `Control` semantics). Deserializes as
    /// [`UiControlLayout::default`] when absent, so legacy documents round-trip.
    #[serde(default)]
    pub layout: UiControlLayout,
}

impl UiNode {
    pub fn new(id: impl Into<String>, rect: UiRect, kind: UiNodeKind) -> Self {
        Self {
            id: id.into(),
            rect,
            visible: true,
            kind,
            children: Vec::new(),
            layout: UiControlLayout::default(),
        }
    }

    pub fn panel(id: impl Into<String>, rect: UiRect, background: UiColor) -> Self {
        Self::new(id, rect, UiNodeKind::Panel { background })
    }

    pub fn label(id: impl Into<String>, rect: UiRect, text: impl Into<String>) -> Self {
        Self::new(
            id,
            rect,
            UiNodeKind::Label {
                text: text.into(),
                color: UiColor::WHITE,
                font_size: 14.0,
            },
        )
    }

    pub fn button(id: impl Into<String>, rect: UiRect, text: impl Into<String>) -> Self {
        Self::new(
            id,
            rect,
            UiNodeKind::Button {
                text: text.into(),
                enabled: true,
            },
        )
    }

    pub fn slider(
        id: impl Into<String>,
        rect: UiRect,
        label: impl Into<String>,
        value: f32,
        min: f32,
        max: f32,
    ) -> Self {
        let clamped = if min <= max {
            value.clamp(min, max)
        } else {
            value
        };
        Self::new(
            id,
            rect,
            UiNodeKind::Slider {
                label: label.into(),
                value: clamped,
                min,
                max,
            },
        )
    }

    pub fn toggle(
        id: impl Into<String>,
        rect: UiRect,
        label: impl Into<String>,
        checked: bool,
    ) -> Self {
        Self::new(
            id,
            rect,
            UiNodeKind::Toggle {
                label: label.into(),
                checked,
            },
        )
    }

    pub fn with_child(mut self, child: UiNode) -> Self {
        self.children.push(child);
        self
    }

    /// Builder: replaces this node's layout state.
    pub fn with_layout(mut self, layout: UiControlLayout) -> Self {
        self.layout = layout;
        self
    }

    pub fn add_child(&mut self, child: UiNode) {
        self.children.push(child);
    }

    /// Depth-first search for a node with matching `id`.
    pub fn find_by_id(&self, id: &str) -> Option<&UiNode> {
        if self.id == id {
            return Some(self);
        }
        for child in &self.children {
            if let Some(found) = child.find_by_id(id) {
                return Some(found);
            }
        }
        None
    }

    /// Mutable depth-first search for a node with matching `id`.
    pub fn find_by_id_mut(&mut self, id: &str) -> Option<&mut UiNode> {
        if self.id == id {
            return Some(self);
        }
        for child in &mut self.children {
            if let Some(found) = child.find_by_id_mut(id) {
                return Some(found);
            }
        }
        None
    }

    /// Hit-tests `(px, py)` returning the topmost deepest visible node containing the point.
    ///
    /// Children are tested in reverse order so later siblings take priority.
    pub fn hit_test(&self, px: f32, py: f32) -> Option<&UiNode> {
        if !self.visible {
            return None;
        }
        for child in self.children.iter().rev() {
            if let Some(hit) = child.hit_test(px, py) {
                return Some(hit);
            }
        }
        if self.rect.contains(px, py) {
            Some(self)
        } else {
            None
        }
    }
}

/// Named UI tree representing a screen, HUD, or overlay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiDocument {
    pub name: String,
    pub root: UiNode,
}

impl UiDocument {
    pub fn new(name: impl Into<String>, root: UiNode) -> Self {
        Self {
            name: name.into(),
            root,
        }
    }

    pub fn find_by_id(&self, id: &str) -> Option<&UiNode> {
        self.root.find_by_id(id)
    }

    pub fn find_by_id_mut(&mut self, id: &str) -> Option<&mut UiNode> {
        self.root.find_by_id_mut(id)
    }

    pub fn hit_test(&self, px: f32, py: f32) -> Option<&UiNode> {
        self.root.hit_test(px, py)
    }

    pub fn hit_test_id(&self, px: f32, py: f32) -> Option<&str> {
        self.hit_test(px, py).map(|n| n.id.as_str())
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }
}

/// High-level menu definition that can be materialized into a [`UiDocument`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameMenu {
    pub title: String,
    pub items: Vec<String>,
    pub selected_index: usize,
}

impl GameMenu {
    pub fn new(title: impl Into<String>, items: Vec<String>) -> Self {
        Self {
            title: title.into(),
            items,
            selected_index: 0,
        }
    }

    pub fn selected(&self) -> Option<&str> {
        self.items.get(self.selected_index).map(String::as_str)
    }

    /// ID to pass to [`UiFrame::paint`] for keyboard or gamepad focus.
    pub fn selected_id(&self, id_prefix: &str) -> Option<String> {
        self.selected()
            .map(|_| format!("{id_prefix}_item_{}", self.selected_index))
    }

    /// Select an enabled menu button returned by [`UiFrame::hit_test`].
    /// Returns the activated index, including when the item was already selected.
    pub fn select_hit(&mut self, id_prefix: &str, hit: &UiNode) -> Option<usize> {
        if !hit.visible || !matches!(hit.kind, UiNodeKind::Button { enabled: true, .. }) {
            return None;
        }
        let index = hit
            .id
            .strip_prefix(id_prefix)?
            .strip_prefix("_item_")?
            .parse::<usize>()
            .ok()?;
        self.items.get(index)?;
        self.selected_index = index;
        Some(index)
    }

    pub fn select_next(&mut self) {
        if !self.items.is_empty() {
            self.selected_index = (self.selected_index + 1) % self.items.len();
        }
    }

    pub fn select_prev(&mut self) {
        if !self.items.is_empty() {
            self.selected_index = if self.selected_index == 0 {
                self.items.len() - 1
            } else {
                self.selected_index - 1
            };
        }
    }

    /// Converts the menu into a vertical stack of a panel, title label, and item buttons.
    pub fn to_document(&self, id_prefix: &str, origin: (f32, f32), width: f32) -> UiDocument {
        let row_height = 36.0;
        let padding = 12.0;
        let title_height = 28.0;
        let total_height =
            padding * 2.0 + title_height + (self.items.len() as f32) * (row_height + 6.0);

        let mut root = UiNode::panel(
            format!("{id_prefix}_panel"),
            UiRect::new(origin.0, origin.1, width, total_height),
            UiColor::rgba(0.1, 0.1, 0.12, 0.9),
        );
        root.add_child(UiNode::label(
            format!("{id_prefix}_title"),
            UiRect::new(
                origin.0 + padding,
                origin.1 + padding,
                (width - padding * 2.0).max(0.0),
                title_height,
            ),
            self.title.clone(),
        ));

        let mut y = origin.1 + padding + title_height + 6.0;
        for (i, label) in self.items.iter().enumerate() {
            root.add_child(UiNode::button(
                format!("{id_prefix}_item_{i}"),
                UiRect::new(
                    origin.0 + padding,
                    y,
                    (width - padding * 2.0).max(0.0),
                    row_height,
                ),
                label.clone(),
            ));
            y += row_height + 6.0;
        }

        UiDocument::new(self.title.clone(), root)
    }

    /// A responsive menu centered in the parent, up to `max_width` logical units.
    /// The title and visible actions determine its height. Long menus show the
    /// page containing the selection. Rebuild on resize or after navigating
    /// between pages with [`Self::select_next`] or [`Self::select_prev`].
    /// Use the returned root under a full-screen overlay to keep a HUD visible.
    pub fn centered_document(
        &self,
        id_prefix: &str,
        max_width: f32,
        viewport: UiViewport,
    ) -> UiDocument {
        const PADDING: i32 = 20;
        const GAP: i32 = 8;
        const ROW: f32 = 44.0;
        const MARGIN: f32 = 16.0;
        let available = viewport.logical_size().height - 2.0 * (MARGIN + PADDING as f32) - ROW;
        let per_page = (available / (ROW + GAP as f32)).floor().max(1.0) as usize;
        let pages = self.items.len().div_ceil(per_page);
        let page = self.selected_index.min(self.items.len().saturating_sub(1)) / per_page;
        let title = if pages > 1 {
            format!("{}   {}/{}", self.title, page + 1, pages)
        } else {
            self.title.clone()
        };
        let panel = UiNode::panel(
            format!("{id_prefix}_panel"),
            UiRect::default(),
            UiColor::rgba(0.009, 0.016, 0.026, 0.98),
        )
        .with_layout(UiControlLayout {
            anchor: [0.0, 0.5, 1.0, 0.5],
            offset: [MARGIN, 0.0, -MARGIN, 0.0],
            custom_maximum_size: UiSize::new(max_width.max(2.0 * PADDING as f32 + ROW), -1.0),
            h_grow: UiGrowDirection::Both,
            v_grow: UiGrowDirection::Both,
            container: UiContainerKind::Margin,
            margins: [PADDING; 4],
            ..Default::default()
        });
        let mut list = UiNode::panel(
            format!("{id_prefix}_list"),
            UiRect::default(),
            UiColor::TRANSPARENT,
        )
        .with_layout(UiControlLayout {
            container: UiContainerKind::VBox,
            separation: GAP,
            ..Default::default()
        });
        let row = UiControlLayout {
            custom_minimum_size: UiSize::new(0.0, ROW),
            ..Default::default()
        };
        list.add_child(
            UiNode::new(
                format!("{id_prefix}_title"),
                UiRect::default(),
                UiNodeKind::Label {
                    text: title,
                    font_size: 26.0,
                    color: UiColor::WHITE,
                },
            )
            .with_layout(row.clone()),
        );
        for (index, item) in self
            .items
            .iter()
            .enumerate()
            .skip(page * per_page)
            .take(per_page)
        {
            list.add_child(
                UiNode::button(format!("{id_prefix}_item_{index}"), UiRect::default(), item)
                    .with_layout(row.clone()),
            );
        }
        UiDocument::new(&self.title, panel.with_child(list))
    }
}

/// Collection of [`UiDocument`]s with an active screen pointer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameUi {
    documents: BTreeMap<String, UiDocument>,
    active_document: Option<String>,
}

impl GameUi {
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a document. If no document is active yet, makes it active.
    pub fn insert_document(&mut self, doc: UiDocument) {
        let name = doc.name.clone();
        self.documents.insert(name.clone(), doc);
        if self.active_document.is_none() {
            self.active_document = Some(name);
        }
    }

    pub fn remove_document(&mut self, name: &str) -> Option<UiDocument> {
        if self.active_document.as_deref() == Some(name) {
            self.active_document = None;
        }
        self.documents.remove(name)
    }

    pub fn get_document(&self, name: &str) -> Option<&UiDocument> {
        self.documents.get(name)
    }

    pub fn get_document_mut(&mut self, name: &str) -> Option<&mut UiDocument> {
        self.documents.get_mut(name)
    }

    /// Sets the active document by name. Returns `false` if `Some(name)` is not present.
    pub fn set_active(&mut self, name: Option<String>) -> bool {
        match name {
            None => {
                self.active_document = None;
                true
            }
            Some(ref n) if self.documents.contains_key(n) => {
                self.active_document = name;
                true
            }
            Some(_) => false,
        }
    }

    pub fn active_document(&self) -> Option<&UiDocument> {
        let name = self.active_document.as_deref()?;
        self.documents.get(name)
    }

    pub fn active_document_mut(&mut self) -> Option<&mut UiDocument> {
        let name = self.active_document.as_deref()?;
        self.documents.get_mut(name)
    }

    pub fn find_by_id(&self, id: &str) -> Option<&UiNode> {
        self.active_document()?.find_by_id(id)
    }

    pub fn find_by_id_mut(&mut self, id: &str) -> Option<&mut UiNode> {
        self.active_document_mut()?.find_by_id_mut(id)
    }

    pub fn hit_test(&self, px: f32, py: f32) -> Option<&UiNode> {
        self.active_document()?.hit_test(px, py)
    }

    pub fn hit_test_id(&self, px: f32, py: f32) -> Option<&str> {
        self.active_document()?.hit_test_id(px, py)
    }

    pub fn document_names(&self) -> Vec<&str> {
        self.documents.keys().map(String::as_str).collect()
    }

    pub fn len(&self) -> usize {
        self.documents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.documents.is_empty()
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_document() -> UiDocument {
        let root = UiNode::panel("root", UiRect::new(0.0, 0.0, 400.0, 300.0), UiColor::BLACK)
            .with_child(UiNode::label(
                "title",
                UiRect::new(20.0, 20.0, 200.0, 24.0),
                "Settings",
            ))
            .with_child(UiNode::button(
                "apply_btn",
                UiRect::new(20.0, 60.0, 120.0, 32.0),
                "Apply",
            ))
            .with_child(UiNode::slider(
                "volume",
                UiRect::new(20.0, 110.0, 200.0, 24.0),
                "Volume",
                1.5,
                0.0,
                1.0,
            ))
            .with_child(UiNode::toggle(
                "vsync",
                UiRect::new(20.0, 150.0, 120.0, 24.0),
                "VSync",
                true,
            ));
        UiDocument::new("settings", root)
    }

    #[test]
    fn find_by_id_and_mutate() {
        let mut doc = sample_document();
        assert!(doc.find_by_id("apply_btn").is_some());
        assert!(doc.find_by_id("missing").is_none());

        // Slider clamps initial value to [min, max].
        match &doc.find_by_id("volume").unwrap().kind {
            UiNodeKind::Slider { value, .. } => assert_eq!(*value, 1.0),
            other => panic!("expected slider, got {other:?}"),
        }

        let toggle = doc.find_by_id_mut("vsync").unwrap();
        if let UiNodeKind::Toggle { checked, .. } = &mut toggle.kind {
            *checked = false;
        }
        assert_eq!(
            doc.find_by_id("vsync").unwrap().kind,
            UiNodeKind::Toggle {
                label: "VSync".to_string(),
                checked: false,
            }
        );
    }

    #[test]
    fn hit_testing_respects_order_and_visibility() {
        let mut back = UiNode::button("back", UiRect::new(10.0, 10.0, 100.0, 50.0), "Back");
        let mut front = UiNode::button("front", UiRect::new(50.0, 20.0, 100.0, 50.0), "Front");
        back.visible = true;
        front.visible = true;

        let root = UiNode::panel("root", UiRect::new(0.0, 0.0, 200.0, 200.0), UiColor::BLACK)
            .with_child(back)
            .with_child(front);
        let mut doc = UiDocument::new("overlap", root);

        // Overlap point hits later sibling first.
        assert_eq!(doc.hit_test_id(60.0, 30.0), Some("front"));
        // Non-overlapping point hits earlier sibling.
        assert_eq!(doc.hit_test_id(20.0, 30.0), Some("back"));
        // Point inside root only hits root.
        assert_eq!(doc.hit_test_id(190.0, 190.0), Some("root"));
        // Point outside everything hits None.
        assert_eq!(doc.hit_test_id(250.0, 250.0), None);

        // Hiding front reveals back.
        doc.find_by_id_mut("front").unwrap().visible = false;
        assert_eq!(doc.hit_test_id(60.0, 30.0), Some("back"));
    }

    #[test]
    fn negative_rect_never_contains() {
        let rect = UiRect::new(0.0, 0.0, -10.0, 10.0);
        assert!(!rect.contains(0.0, 0.0));
    }

    #[test]
    fn game_menu_navigation_and_to_document() {
        let mut menu = GameMenu::new(
            "Main Menu",
            vec![
                "Play".to_string(),
                "Options".to_string(),
                "Quit".to_string(),
            ],
        );
        assert_eq!(menu.selected(), Some("Play"));
        menu.select_prev();
        assert_eq!(menu.selected(), Some("Quit"));
        menu.select_next();
        assert_eq!(menu.selected(), Some("Play"));
        menu.select_next();
        assert_eq!(menu.selected(), Some("Options"));

        let doc = menu.to_document("main", (10.0, 10.0), 220.0);
        assert!(doc.find_by_id("main_panel").is_some());
        assert!(doc.find_by_id("main_title").is_some());
        assert!(doc.find_by_id("main_item_0").is_some());
        assert!(doc.find_by_id("main_item_2").is_some());
        assert_eq!(doc.hit_test_id(30.0, 60.0), Some("main_item_0"));
    }

    #[test]
    fn game_ui_active_document_and_json_round_trip() {
        let mut ui = GameUi::new();
        assert!(ui.is_empty());
        assert!(ui.active_document().is_none());

        ui.insert_document(sample_document());
        assert_eq!(ui.len(), 1);
        assert_eq!(ui.document_names(), vec!["settings"]);
        assert_eq!(ui.hit_test_id(40.0, 70.0), Some("apply_btn"));
        assert!(!ui.set_active(Some("nonexistent".to_string())));

        let json = ui.to_json().unwrap();
        let restored = GameUi::from_json(&json).unwrap();
        assert_eq!(restored, ui);

        ui.remove_document("settings");
        assert!(ui.is_empty());
        assert!(ui.active_document().is_none());
    }
}
