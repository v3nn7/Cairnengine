use cairn_ui::accessibility::{AccessibilityManager, AccessibilityPreset, AccessibilitySettings};
use cairn_ui::control_layout::{UiControlLayout, UiSize};
use cairn_ui::game_ui::{
    GameMenu, GameUi, UiColor, UiDocument, UiFrame, UiNode, UiNodeKind, UiPrimitive, UiRect,
    UiViewport,
};

const REFERENCE: UiSize = UiSize::new(1280.0, 720.0);

fn viewport(area: UiRect) -> UiViewport {
    UiViewport::new(area, REFERENCE, &AccessibilitySettings::default()).unwrap()
}

fn rect(frame: &UiFrame<'_>, id: &str) -> UiRect {
    frame
        .nodes()
        .iter()
        .find(|item| item.node.id == id)
        .unwrap()
        .rect
}

fn commands<'a>(frame: &UiFrame<'a>, focus: Option<&str>) -> Vec<UiPrimitive<'a>> {
    let mut commands = Vec::new();
    frame.paint(focus, |command| commands.push(command));
    commands
}

#[test]
fn legacy_menu_draw_and_pick_use_the_same_physical_coordinates() {
    let mut menu = GameMenu::new("Pause", vec!["Resume".into(), "Quit".into()]);
    let mut ui = GameUi::new();
    let screen = viewport(UiRect::new(40.0, 24.0, 1920.0, 1080.0));
    assert!(ui.frame(screen).is_none());
    ui.insert_document(menu.to_document("pause", (10.0, 10.0), 220.0));
    let original = ui.to_json().unwrap();
    let frame = ui.frame(screen).unwrap();
    let button = UiRect::new(73.0, 108.0, 294.0, 54.0);
    assert_eq!(rect(&frame, "pause_item_0"), button);
    assert_eq!(ui.hit_test_id(150.0, 115.0), Some("pause_item_1"));
    let hit = frame.hit_test(150.0, 115.0).unwrap();
    assert_eq!(menu.select_hit("other", hit), None);
    assert_eq!(menu.select_hit("pause", hit), Some(0));
    let draw = commands(&frame, menu.selected_id("pause").as_deref());
    assert!(
        draw.iter()
            .any(|p| matches!(p, UiPrimitive::Fill { rect, .. } if *rect == button))
    );
    assert!(draw.iter().any(|p| matches!(
        p,
        UiPrimitive::Text {
            text: "Pause",
            font_size: 21.0,
            ..
        }
    )));
    assert!(draw.iter().any(|p| matches!(
        p,
        UiPrimitive::Text {
            text: "Resume",
            font_size: 24.0,
            ..
        }
    )));
    assert_eq!(ui.to_json().unwrap(), original);
}

#[test]
fn centered_menu_reflows_without_mutating_the_document() {
    let menu = GameMenu::new(
        "Pause",
        vec!["Play".into(), "Options".into(), "Quit".into()],
    );
    let normal = viewport(UiRect::new(0.0, 0.0, 1280.0, 720.0));
    let mut doc = menu.centered_document("p", 360.0, normal);
    doc.find_by_id_mut("p_item_1").unwrap().visible = false;
    let doc = UiDocument::from_json(&doc.to_json().unwrap()).unwrap();
    let first = doc.frame(normal);
    assert_eq!(
        rect(&first, "p_panel"),
        UiRect::new(460.0, 266.0, 360.0, 188.0)
    );
    assert_eq!(
        rect(&first, "p_item_2").y - rect(&first, "p_item_0").y,
        52.0
    );
    assert_eq!(first.hit_test(640.0, 400.0).unwrap().id, "p_item_2");

    let mut settings = AccessibilityManager::default();
    settings.apply_preset(AccessibilityPreset::LowVision);
    let large = UiViewport::new(normal.safe_area(), REFERENCE, settings.settings()).unwrap();
    let zoomed = doc.frame(large);
    assert_eq!(rect(&zoomed, "p_item_2").height, 66.0);
    assert!(commands(&zoomed, Some("p_item_2")).iter().any(|p| matches!(
        p,
        UiPrimitive::Text {
            text: "Quit",
            font_size: 24.0,
            color: UiColor::BLACK,
            ..
        }
    )));
    assert_eq!(commands(&first, None), commands(&doc.frame(normal), None));
}

#[test]
fn menu_paging_keeps_keyboard_selection_visible_and_preserves_action_ids() {
    let settings = AccessibilitySettings {
        ui_scale: 2.5,
        ..Default::default()
    };
    let screen =
        UiViewport::new(UiRect::new(0.0, 0.0, 1280.0, 720.0), REFERENCE, &settings).unwrap();
    let mut menu = GameMenu::new("Map", (0..7).map(|i| format!("Level {i}")).collect());
    menu.select_prev();
    for _ in 0..menu.items.len() {
        let doc = menu.centered_document("map", 520.0, screen);
        let frame = doc.frame(screen);
        let selected = menu.selected_id("map").unwrap();
        let item = rect(&frame, &selected);
        assert!(item.x > 0.0 && item.x + item.width < 1280.0);
        assert!(item.y > 0.0 && item.y + item.height < 720.0);
        let hit = frame.hit_test(640.0, item.y + item.height / 2.0).unwrap();
        let index = menu.selected_index;
        assert_eq!(menu.select_hit("map", hit), Some(index));
        menu.select_next();
    }
}

#[test]
fn ultrawide_hud_tracks_safe_corner_and_live_fraction() {
    let screen = viewport(UiRect::new(20.0, 10.0, 2560.0, 1080.0));
    let track = UiNode::panel("track", UiRect::default(), UiColor::BLACK)
        .with_layout(UiControlLayout {
            anchor: [1.0, 1.0, 1.0, 1.0],
            offset: [-220.0, -32.0, -20.0, -20.0],
            ..Default::default()
        })
        .with_child(
            UiNode::panel("health", UiRect::default(), UiColor::WHITE)
                .with_layout(UiControlLayout::horizontal_fill(0.75)),
        );
    let mut doc = UiDocument::new("hud", track);
    let frame = doc.frame(screen);
    assert_eq!(
        rect(&frame, "track"),
        UiRect::new(2250.0, 1042.0, 300.0, 18.0)
    );
    assert_eq!(rect(&frame, "health").width, 225.0);
    assert_eq!(frame.hit_test(2476.0, 1048.0).unwrap().id, "track");
    for value in [0.0, -1.0, f32::NAN] {
        doc.find_by_id_mut("health").unwrap().layout = UiControlLayout::horizontal_fill(value);
        assert_eq!(doc.frame(screen).nodes().len(), 1);
    }
    doc.find_by_id_mut("health").unwrap().layout = UiControlLayout::horizontal_fill(1.1);
    assert_eq!(rect(&doc.frame(screen), "health").width, 300.0);
}

#[test]
fn picking_respects_safe_area_draw_order_and_disabled_controls() {
    let screen = viewport(UiRect::new(50.0, 30.0, 1280.0, 720.0));
    let panel = UiNode::panel("z", UiRect::new(-20.0, -20.0, 200.0, 200.0), UiColor::BLACK);
    let back = UiNode::button("p_item_0", UiRect::new(0.0, 0.0, 120.0, 50.0), "Back");
    let front = UiNode::new(
        "p_item_0",
        UiRect::new(40.0, 10.0, 100.0, 40.0),
        UiNodeKind::Button {
            text: "Front".into(),
            enabled: false,
        },
    );
    let mut doc = UiDocument::new("overlay", panel.with_child(back).with_child(front));
    let mut menu = GameMenu::new("Pause", vec!["Back".into()]);
    let frame = doc.frame(screen);
    assert!(frame.hit_test(49.0, 40.0).is_none());
    assert_eq!(
        menu.select_hit("p", frame.hit_test(60.0, 50.0).unwrap()),
        Some(0)
    );
    assert_eq!(
        menu.select_hit("p", frame.hit_test(100.0, 50.0).unwrap()),
        None
    );
    doc.root.visible = false;
    assert!(doc.frame(screen).nodes().is_empty());
}

#[test]
fn contrast_keeps_focus_visible_and_slider_range_finite() {
    let settings = AccessibilitySettings {
        high_contrast_ui: true,
        ..Default::default()
    };
    let screen =
        UiViewport::new(UiRect::new(0.0, 0.0, 1280.0, 720.0), REFERENCE, &settings).unwrap();
    let bounds = UiRect::new(0.0, 0.0, 300.0, 44.0);
    let slider = UiNode::slider("gain", bounds, "Gain", 0.0, -f32::MAX, f32::MAX);
    let toggle = UiNode::toggle("sync", bounds, "Sync", false);
    let doc = UiDocument::new("options", slider);
    let frame = doc.frame(screen);
    let draw = commands(&frame, None);
    assert!(
        draw.iter()
            .any(|p| matches!(p, UiPrimitive::Fill { rect, .. } if rect.width == 150.0))
    );
    assert_ne!(draw, commands(&frame, Some("gain")));
    let doc = UiDocument::new("options", toggle);
    let frame = doc.frame(screen);
    assert_ne!(commands(&frame, None), commands(&frame, Some("sync")));
}

#[test]
fn small_screen_font_floor_respects_each_text_box() {
    let screen = viewport(UiRect::new(0.0, 0.0, 640.0, 360.0)).with_minimum_font_size(13.0);
    let label = UiNode::label("hp", UiRect::new(0.0, 0.0, 220.0, 20.0), "HP");
    let action = UiNode::button("go", UiRect::new(0.0, 20.0, 220.0, 44.0), "Go");
    let doc = UiDocument::new("small", label.with_child(action));
    let frame = doc.frame(screen);
    let sizes: Vec<_> = commands(&frame, None)
        .into_iter()
        .filter_map(|p| match p {
            UiPrimitive::Text { font_size, .. } => Some(font_size),
            _ => None,
        })
        .collect();
    assert_eq!(sizes, [8.0, 13.0]);
    assert_eq!(frame.hit_test(100.0, 20.0).unwrap().id, "go");
}

#[test]
fn invalid_viewports_are_rejected_and_zoom_is_sanitized() {
    let area = UiRect::new(0.0, 0.0, 1280.0, 720.0);
    let settings = AccessibilitySettings {
        ui_scale: f32::NAN,
        ..Default::default()
    };
    assert_eq!(
        UiViewport::new(area, REFERENCE, &settings).unwrap().scale(),
        1.0
    );
    assert!(UiViewport::new(area, UiSize::zero(), &settings).is_none());
    for width in [0.0, -1.0, f32::INFINITY, f32::NAN] {
        assert!(UiViewport::new(UiRect { width, ..area }, REFERENCE, &settings).is_none());
    }
}
