//! Headless example. Redirect stdout to `pause.svg` to inspect the frame.
//! Optional arguments are framebuffer width, height, UI zoom and high contrast (0 or 1).
//! `cargo run -p cairn-ui --example pause_menu -- 1920 1080 1.5 > pause.svg`.

use cairn_ui::accessibility::AccessibilitySettings;
use cairn_ui::control_layout::{UiAlignment, UiControlLayout, UiSize};
use cairn_ui::game_ui::{
    GameMenu, GameUi, UiColor, UiDocument, UiNode, UiPrimitive, UiRect, UiViewport,
};

fn main() {
    let mut args = std::env::args().skip(1).map(|s| s.parse::<f32>().unwrap());
    let width = args.next().unwrap_or(1280.0);
    let height = args.next().unwrap_or(720.0);
    let settings = AccessibilitySettings {
        ui_scale: args.next().unwrap_or(1.0),
        high_contrast_ui: args.next() == Some(1.0),
        ..Default::default()
    };
    let area = UiRect::new(0.0, 0.0, width, height);
    let viewport = UiViewport::new(area, UiSize::new(1280.0, 720.0), &settings)
        .expect("expected a valid framebuffer")
        .with_minimum_font_size(13.0);

    let mut menu = GameMenu::new(
        "Paused",
        vec!["Resume".into(), "Settings".into(), "Return to camp".into()],
    );
    let overlay = UiNode::panel("overlay", UiRect::default(), UiColor::TRANSPARENT)
        .with_layout(UiControlLayout {
            anchor: [0.0, 0.0, 1.0, 1.0],
            ..Default::default()
        })
        .with_child(health_hud(73, viewport.logical_size().height < 432.0))
        .with_child(menu.centered_document("pause", 360.0, viewport).root);
    let mut ui = GameUi::new();
    ui.insert_document(UiDocument::new("pause", overlay));
    let frame = ui.frame(viewport).unwrap();

    // A click on the second action goes through the same frame as drawing.
    let action = frame
        .nodes()
        .iter()
        .find(|n| n.node.id == "pause_item_1")
        .unwrap();
    let r = action.rect;
    let hit = frame
        .hit_test(r.x + r.width * 0.5, r.y + r.height * 0.5)
        .unwrap();
    assert_eq!(menu.select_hit("pause", hit), Some(1));

    println!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" font-family="Segoe UI, sans-serif" font-weight="600">
<linearGradient id="sky" x2="0" y2="1"><stop stop-color="rgb(40,67,82)"/><stop offset="1" stop-color="rgb(14,24,36)"/></linearGradient>
<rect width="100%" height="100%" fill="url(#sky)"/>"#
    );
    frame.paint(menu.selected_id("pause").as_deref(), draw_svg);
    println!("</svg>");
}

fn health_hud(health: u8, compact: bool) -> UiNode {
    let health = health.min(100);
    // A 240-unit pause panel leaves less than 96 units below it when
    // the canvas is shorter than 432. Move the meter beside the label.
    let (hud, track, status) = if compact {
        (
            [-264.0, -20.0, -24.0, -4.0],
            [112.0, 5.0, -8.0, -5.0],
            [6.0, 0.0, -130.0, 0.0],
        )
    } else {
        (
            [-264.0, -88.0, -24.0, -24.0],
            [16.0, 44.0, -16.0, -14.0],
            [16.0, 8.0, -16.0, -28.0],
        )
    };
    let fill = UiNode::panel(
        "hp",
        UiRect::default(),
        UiColor::rgba(0.26, 0.88, 0.71, 1.0),
    )
    .with_layout(UiControlLayout::horizontal_fill(f32::from(health) / 100.0));
    let bar = UiNode::panel("track", UiRect::default(), UiColor::BLACK)
        .with_layout(UiControlLayout {
            anchor: [0.0, 0.0, 1.0, 1.0],
            offset: track,
            ..Default::default()
        })
        .with_child(fill);
    let label = UiNode::label("status", UiRect::default(), format!("HP  {health} / 100"))
        .with_layout(UiControlLayout {
            anchor: [0.0, 0.0, 1.0, 1.0],
            offset: status,
            ..Default::default()
        });
    UiNode::panel(
        "hud",
        UiRect::default(),
        UiColor::rgba(0.009, 0.016, 0.026, 0.9),
    )
    .with_layout(UiControlLayout {
        anchor: [1.0, 1.0, 1.0, 1.0],
        offset: hud,
        ..Default::default()
    })
    .with_child(label)
    .with_child(bar)
}

// The browser shapes text. Nested SVG viewports clip each line to its box.
fn draw_svg(command: UiPrimitive<'_>) {
    match command {
        UiPrimitive::Fill {
            rect,
            color,
            radius,
        } => {
            let UiRect {
                x,
                y,
                width,
                height,
            } = rect;
            println!(
                r#"<rect x="{x}" y="{y}" width="{width}" height="{height}" rx="{radius}" fill="{}" opacity="{}"/>"#,
                rgb(color),
                color.a
            );
        }
        UiPrimitive::Text {
            rect,
            text,
            font_size,
            color,
            align,
        } => {
            let UiRect {
                x,
                y,
                width,
                height,
            } = rect;
            let (start, anchor) = match align {
                UiAlignment::Begin => (0.0, "start"),
                UiAlignment::Center => (width * 0.5, "middle"),
                UiAlignment::End => (width, "end"),
            };
            let text = text
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            println!(
                r#"<svg x="{x}" y="{y}" width="{width}" height="{height}" overflow="hidden">
<text x="{start}" y="50%" dominant-baseline="central" text-anchor="{anchor}" font-size="{font_size}" fill="{}" opacity="{}">{text}</text></svg>"#,
                rgb(color),
                color.a
            );
        }
    }
}

fn rgb(color: UiColor) -> String {
    let [r, g, b] = [color.r, color.g, color.b].map(|v| {
        let channel = if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (channel * 255.0).round() as u8
    });
    format!("rgb({r},{g},{b})")
}
