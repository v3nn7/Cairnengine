//! Unreal-style Lighting & Atmosphere panel with an interactive sun-direction compass,
//! mood presets, exposure/fog controls, and color pickers.

use cairn_core::Scene;
use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Slider, Stroke, StrokeKind,
    Ui, vec2,
};
use glam::Vec3;

// Cairn Graphite Dark Theme palette (mirrors cairn-editor)
const BG_PANEL: Color32 = Color32::from_rgb(28, 32, 41); // #1C2029
const BG_INPUT: Color32 = Color32::from_rgb(19, 22, 29); // #13161D
const BG_WIDGET: Color32 = Color32::from_rgb(39, 45, 57); // #272D39
const BG_CARD: Color32 = Color32::from_rgb(33, 38, 48); // #212630
const BORDER: Color32 = Color32::from_rgb(41, 47, 59); // #292F3B
const SUB_BORDER: Color32 = Color32::from_rgb(56, 64, 80); // #384050
const BLUE: Color32 = Color32::from_rgb(36, 98, 168); // #2462A8
const BLUE_BRIGHT: Color32 = Color32::from_rgb(76, 158, 245); // #4C9EF5
const TEXT: Color32 = Color32::from_rgb(226, 232, 240); // #E2E8F0
const TEXT_MUTED: Color32 = Color32::from_rgb(142, 152, 170);

const MIN_ELEVATION_DEG: f32 = -15.0;
const MAX_ELEVATION_DEG: f32 = 90.0;
const MIN_EXPOSURE: f32 = 0.1;
const MAX_EXPOSURE: f32 = 4.0;
const MAX_FOG_DENSITY: f32 = 0.5;

/// Curated lighting and atmosphere mood presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LightingPreset {
    #[default]
    Noon,
    GoldenHour,
    Twilight,
    Overcast,
}

impl LightingPreset {
    /// All presets in toolbar display order.
    pub const ALL: [LightingPreset; 4] = [
        LightingPreset::Noon,
        LightingPreset::GoldenHour,
        LightingPreset::Twilight,
        LightingPreset::Overcast,
    ];

    /// Display label shown on preset buttons and badges.
    pub fn label(self) -> &'static str {
        match self {
            LightingPreset::Noon => "Noon",
            LightingPreset::GoldenHour => "Golden Hour",
            LightingPreset::Twilight => "Twilight",
            LightingPreset::Overcast => "Overcast",
        }
    }

    /// Concise tooltip describing the mood preset.
    pub fn tooltip(self) -> &'static str {
        match self {
            LightingPreset::Noon => "High overhead sun with crisp daylight sky and minimal haze.",
            LightingPreset::GoldenHour => {
                "Low warm sun angle with rich amber light and soft horizon fog."
            }
            LightingPreset::Twilight => {
                "Deep blue dusk sky with dim moonlight just past the horizon."
            }
            LightingPreset::Overcast => "Diffused cool skylight with dense atmospheric mist.",
        }
    }

    fn swatch_color(self) -> Color32 {
        match self {
            LightingPreset::Noon => Color32::from_rgb(255, 246, 214),
            LightingPreset::GoldenHour => Color32::from_rgb(255, 163, 76),
            LightingPreset::Twilight => Color32::from_rgb(96, 118, 198),
            LightingPreset::Overcast => Color32::from_rgb(148, 158, 174),
        }
    }

    /// Preset azimuth in degrees (0 = North, 90 = East, 180 = South, 270 = West).
    pub fn azimuth(self) -> f32 {
        match self {
            LightingPreset::Noon => 135.0,
            LightingPreset::GoldenHour => 248.0,
            LightingPreset::Twilight => 282.0,
            LightingPreset::Overcast => 160.0,
        }
    }

    /// Preset elevation in degrees above the horizon.
    pub fn elevation(self) -> f32 {
        match self {
            LightingPreset::Noon => 68.0,
            LightingPreset::GoldenHour => 11.5,
            LightingPreset::Twilight => -4.0,
            LightingPreset::Overcast => 42.0,
        }
    }

    /// Preset exposure multiplier.
    pub fn exposure(self) -> f32 {
        match self {
            LightingPreset::Noon => 1.0,
            LightingPreset::GoldenHour => 1.12,
            LightingPreset::Twilight => 0.72,
            LightingPreset::Overcast => 0.88,
        }
    }

    /// Preset exponential fog density.
    pub fn fog_density(self) -> f32 {
        match self {
            LightingPreset::Noon => 0.015,
            LightingPreset::GoldenHour => 0.045,
            LightingPreset::Twilight => 0.065,
            LightingPreset::Overcast => 0.095,
        }
    }

    /// Preset directional sun color in linear/normalized RGB `[0.0, 1.0]`.
    pub fn sun_color(self) -> [f32; 3] {
        match self {
            LightingPreset::Noon => [1.0, 0.98, 0.94],
            LightingPreset::GoldenHour => [1.0, 0.64, 0.30],
            LightingPreset::Twilight => [0.48, 0.56, 0.88],
            LightingPreset::Overcast => [0.72, 0.76, 0.82],
        }
    }

    /// Preset ambient fill color in `[0.0, 1.0]`.
    pub fn ambient_color(self) -> [f32; 3] {
        match self {
            LightingPreset::Noon => [0.20, 0.25, 0.34],
            LightingPreset::GoldenHour => [0.24, 0.16, 0.18],
            LightingPreset::Twilight => [0.07, 0.09, 0.16],
            LightingPreset::Overcast => [0.32, 0.35, 0.40],
        }
    }

    /// Preset sky/horizon color in `[0.0, 1.0]`.
    pub fn sky_color(self) -> [f32; 3] {
        match self {
            LightingPreset::Noon => [0.38, 0.62, 0.92],
            LightingPreset::GoldenHour => [0.76, 0.42, 0.24],
            LightingPreset::Twilight => [0.06, 0.08, 0.18],
            LightingPreset::Overcast => [0.45, 0.49, 0.54],
        }
    }

    /// Preset fog scatter tint in `[0.0, 1.0]`.
    pub fn fog_color(self) -> [f32; 3] {
        match self {
            LightingPreset::Noon => [0.68, 0.78, 0.92],
            LightingPreset::GoldenHour => [0.84, 0.56, 0.38],
            LightingPreset::Twilight => [0.10, 0.13, 0.24],
            LightingPreset::Overcast => [0.55, 0.58, 0.62],
        }
    }
}

/// Persistent UI state for the Lighting & Atmosphere panel.
#[derive(Debug, Clone)]
pub struct LightingPanelState {
    /// Horizontal sun bearing in degrees `[0, 360)`. 0 = North (-Z), 90 = East (+X).
    pub azimuth: f32,
    /// Vertical sun angle in degrees `[-15, 90]`. 90 = directly overhead.
    pub elevation: f32,
    /// Camera exposure multiplier `[0.1, 4.0]`.
    pub exposure: f32,
    /// Atmospheric fog density `[0.0, 0.5]`.
    pub fog_density: f32,
    /// Atmospheric fog tint in RGB `[0.0, 1.0]`.
    pub fog_color: [f32; 3],
    /// Currently selected preset, or `None` when parameters were manually tweaked.
    pub active_preset: Option<LightingPreset>,
}

impl Default for LightingPanelState {
    fn default() -> Self {
        let preset = LightingPreset::Noon;
        Self {
            azimuth: preset.azimuth(),
            elevation: preset.elevation(),
            exposure: preset.exposure(),
            fog_density: preset.fog_density(),
            fog_color: preset.fog_color(),
            active_preset: Some(preset),
        }
    }
}

impl LightingPanelState {
    /// Initializes panel angles from an existing scene's `sun_direction`.
    pub fn from_scene(scene: &Scene) -> Self {
        let (azimuth, elevation) = angles_from_sun_direction(scene.sun_direction);
        Self {
            azimuth,
            elevation,
            active_preset: None,
            ..Default::default()
        }
    }

    /// Applies a mood preset to both this panel state and the target `Scene`.
    pub fn apply_preset(&mut self, preset: LightingPreset, scene: &mut Scene) {
        self.azimuth = preset.azimuth();
        self.elevation = preset.elevation();
        self.exposure = preset.exposure();
        self.fog_density = preset.fog_density();
        self.fog_color = preset.fog_color();
        self.active_preset = Some(preset);

        scene.sun_direction = sun_direction_from_angles(self.azimuth, self.elevation);
        scene.sun_color = preset.sun_color();
        scene.ambient_color = preset.ambient_color();
        scene.sky_color = preset.sky_color();
    }

    /// Writes the current sun azimuth/elevation to `scene.sun_direction`.
    pub fn sync_to_scene(&self, scene: &mut Scene) {
        scene.sun_direction = sun_direction_from_angles(self.azimuth, self.elevation);
    }
}

/// Converts `(azimuth_deg, elevation_deg)` to a normalized light-travel direction vector.
///
/// The returned vector points from the sun *toward* the scene origin (matching `Scene::sun_direction`).
pub fn sun_direction_from_angles(azimuth_deg: f32, elevation_deg: f32) -> Vec3 {
    let az = azimuth_deg.to_radians();
    let el = elevation_deg
        .clamp(MIN_ELEVATION_DEG, MAX_ELEVATION_DEG)
        .to_radians();
    let cos_el = el.cos();
    let to_sun = Vec3::new(cos_el * az.sin(), el.sin(), -cos_el * az.cos());
    if to_sun.length_squared() < 1e-8 {
        Vec3::NEG_Y
    } else {
        -to_sun.normalize()
    }
}

/// Extracts `(azimuth_deg, elevation_deg)` from a light-travel direction vector.
pub fn angles_from_sun_direction(dir: Vec3) -> (f32, f32) {
    let len = dir.length();
    if len < 1e-6 {
        return (135.0, 60.0);
    }
    let to_sun = -dir / len;
    let elevation = to_sun.y.clamp(-1.0, 1.0).asin().to_degrees();
    let mut azimuth = to_sun.x.atan2(-to_sun.z).to_degrees();
    if azimuth < 0.0 {
        azimuth += 360.0;
    }
    (
        azimuth,
        elevation.clamp(MIN_ELEVATION_DEG, MAX_ELEVATION_DEG),
    )
}

fn rgb_to_color32(rgb: [f32; 3]) -> Color32 {
    Color32::from_rgb(
        (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn section_card(ui: &mut Ui, title: &str, add_contents: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(title).size(10.5).strong().color(TEXT_MUTED));
            ui.add_space(5.0);
            add_contents(ui);
        });
}

fn color_row(ui: &mut Ui, label: &str, rgb: &mut [f32; 3]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(11.5).color(TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.color_edit_button_rgb(rgb).changed() {
                changed = true;
            }
            ui.label(
                RichText::new(format!(
                    "#{:02X}{:02X}{:02X}",
                    (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                ))
                .size(10.0)
                .monospace()
                .color(TEXT_MUTED),
            );
        });
    });
    changed
}

/// Draws an interactive sun-direction compass using `egui::Painter`.
/// Returns `true` if the user dragged or clicked to change `azimuth` / `elevation`.
fn draw_sun_compass(ui: &mut Ui, state: &mut LightingPanelState, scene: &Scene, size: f32) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click_and_drag());
    let mut changed = false;

    let center = rect.center();
    let radius = size * 0.40;

    if response.dragged() || response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let delta = pos - center;
            let dist = delta.length();
            if dist > 2.0 {
                let mut az = delta.x.atan2(-delta.y).to_degrees();
                if az < 0.0 {
                    az += 360.0;
                }
                state.azimuth = az;
            }
            let norm_r = (dist / radius).clamp(0.0, 1.0);
            state.elevation = ((1.0 - norm_r) * MAX_ELEVATION_DEG).clamp(0.0, MAX_ELEVATION_DEG);
            state.active_preset = None;
            changed = true;
        }
    }

    let painter = ui.painter_at(rect);

    // Subtle dark backing disc
    painter.rect_filled(rect, CornerRadius::same(4), BG_INPUT);
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, BORDER),
        StrokeKind::Inside,
    );

    // Sky-tinted dome disc
    let sky_tint = rgb_to_color32(lerp_rgb([0.08, 0.10, 0.14], scene.sky_color, 0.35));
    painter.circle_filled(center, radius, sky_tint);

    // Concentric elevation rings (30 deg, 60 deg)
    for ring_el in [30.0_f32, 60.0] {
        let r = radius * (1.0 - ring_el / 90.0);
        painter.circle_stroke(
            center,
            r,
            Stroke::new(0.8, Color32::from_rgba_unmultiplied(142, 152, 170, 55)),
        );
    }

    // Horizon ring
    painter.circle_stroke(center, radius, Stroke::new(1.4, SUB_BORDER));

    // Crosshair axes
    let axis_stroke = Stroke::new(0.8, Color32::from_rgba_unmultiplied(142, 152, 170, 75));
    painter.line_segment(
        [
            Pos2::new(center.x - radius, center.y),
            Pos2::new(center.x + radius, center.y),
        ],
        axis_stroke,
    );
    painter.line_segment(
        [
            Pos2::new(center.x, center.y - radius),
            Pos2::new(center.x, center.y + radius),
        ],
        axis_stroke,
    );

    // Degree ticks around horizon
    for step in 0..12 {
        let angle = (step as f32 * 30.0).to_radians();
        let inner = if step % 3 == 0 {
            radius - 5.0
        } else {
            radius - 3.0
        };
        let dir = vec2(angle.sin(), -angle.cos());
        painter.line_segment(
            [center + dir * inner, center + dir * radius],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(180, 190, 208, 95)),
        );
    }

    // Cardinal direction labels
    let label_offset = radius + 9.0;
    let label_font = FontId::proportional(10.0);
    for (text, dir) in [
        ("N", vec2(0.0, -1.0)),
        ("E", vec2(1.0, 0.0)),
        ("S", vec2(0.0, 1.0)),
        ("W", vec2(-1.0, 0.0)),
    ] {
        painter.text(
            center + dir * label_offset,
            Align2::CENTER_CENTER,
            text,
            label_font.clone(),
            if text == "N" { BLUE_BRIGHT } else { TEXT_MUTED },
        );
    }

    // Sun handle position mapped from azimuth/elevation
    let az_rad = state.azimuth.to_radians();
    let norm_r = (1.0 - state.elevation.clamp(0.0, 90.0) / 90.0).clamp(0.0, 1.0);
    let sun_pos = center + vec2(az_rad.sin(), -az_rad.cos()) * (norm_r * radius);
    let sun_col = rgb_to_color32(scene.sun_color);
    let below_horizon = state.elevation < 0.0;

    // Direction ray from zenith center to sun marker
    painter.line_segment(
        [center, sun_pos],
        Stroke::new(
            1.6,
            Color32::from_rgba_unmultiplied(sun_col.r(), sun_col.g(), sun_col.b(), 180),
        ),
    );

    // Zenith pivot dot
    painter.circle_filled(center, 2.5, TEXT_MUTED);

    // Sun marker halo & disc
    let halo_alpha = if below_horizon { 45 } else { 85 };
    painter.circle_filled(
        sun_pos,
        10.0,
        Color32::from_rgba_unmultiplied(sun_col.r(), sun_col.g(), sun_col.b(), halo_alpha),
    );
    if below_horizon {
        painter.circle_stroke(sun_pos, 5.5, Stroke::new(1.8, sun_col));
    } else {
        painter.circle_filled(sun_pos, 5.5, sun_col);
        painter.circle_stroke(sun_pos, 5.5, Stroke::new(1.2, Color32::WHITE));
    }

    // Elevation indicator badge in bottom-left corner of compass frame
    let badge_pos = Pos2::new(rect.left() + 6.0, rect.bottom() - 5.0);
    painter.text(
        badge_pos,
        Align2::LEFT_BOTTOM,
        if below_horizon { "NIGHT" } else { "DAY" },
        FontId::proportional(8.5),
        if below_horizon { BLUE_BRIGHT } else { sun_col },
    );

    response.on_hover_text("Drag to set sun azimuth and elevation.");
    changed
}

/// Draws a compact sky-to-horizon atmosphere preview bar.
fn draw_atmosphere_strip(ui: &mut Ui, state: &LightingPanelState, scene: &Scene) {
    let desired = vec2(ui.available_width().max(120.0), 34.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    let bands = 10usize;
    let band_h = rect.height() / bands as f32;
    let fog_blend = (state.fog_density / MAX_FOG_DENSITY).clamp(0.0, 1.0);
    let exp = state.exposure.clamp(MIN_EXPOSURE, MAX_EXPOSURE);

    for i in 0..bands {
        let t = i as f32 / (bands - 1) as f32;
        let base = lerp_rgb(
            scene.sky_color,
            state.fog_color,
            (t * 0.85 + fog_blend * 0.5).clamp(0.0, 1.0),
        );
        let lit = [
            (base[0] * exp).clamp(0.0, 1.0),
            (base[1] * exp).clamp(0.0, 1.0),
            (base[2] * exp).clamp(0.0, 1.0),
        ];
        let y0 = rect.top() + i as f32 * band_h;
        let band_rect = Rect::from_min_max(
            Pos2::new(rect.left(), y0),
            Pos2::new(rect.right(), y0 + band_h + 0.5),
        );
        painter.rect_filled(band_rect, CornerRadius::ZERO, rgb_to_color32(lit));
    }

    // Subtle sun glow on the horizon aligned with azimuth
    let sun_x = rect.left() + (state.azimuth.rem_euclid(360.0) / 360.0) * rect.width();
    let sun_y = rect.bottom() - (state.elevation.clamp(-5.0, 90.0) + 5.0) / 95.0 * rect.height();
    let sun_col = rgb_to_color32(scene.sun_color);
    painter.circle_filled(
        Pos2::new(sun_x, sun_y),
        12.0,
        Color32::from_rgba_unmultiplied(sun_col.r(), sun_col.g(), sun_col.b(), 110),
    );
    painter.circle_filled(Pos2::new(sun_x, sun_y), 3.0, sun_col);

    painter.rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(1.0, SUB_BORDER),
        StrokeKind::Inside,
    );
}

/// Renders the Unreal-style Lighting & Atmosphere editor panel.
pub fn show_lighting_panel(ui: &mut egui::Ui, state: &mut LightingPanelState, scene: &mut Scene) {
    let mut dir_dirty = false;

    egui::Frame::new()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            // Header
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("LIGHTING & ATMOSPHERE")
                        .size(11.5)
                        .strong()
                        .color(TEXT),
                );
                let badge = state.active_preset.map_or("Custom", LightingPreset::label);
                ui.label(
                    RichText::new(badge)
                        .size(10.0)
                        .color(if state.active_preset.is_some() {
                            BLUE_BRIGHT
                        } else {
                            TEXT_MUTED
                        }),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("Sync")
                        .on_hover_text("Read azimuth and elevation from Scene sun_direction.")
                        .clicked()
                    {
                        let (az, el) = angles_from_sun_direction(scene.sun_direction);
                        state.azimuth = az;
                        state.elevation = el;
                        state.active_preset = None;
                    }
                });
            });

            ui.add_space(6.0);

            // Mood Presets
            section_card(ui, "MOOD PRESETS", |ui| {
                ui.horizontal_wrapped(|ui| {
                    for preset in LightingPreset::ALL {
                        let is_active = state.active_preset == Some(preset);
                        let fill = if is_active { BLUE } else { BG_WIDGET };
                        let stroke_color = if is_active { BLUE_BRIGHT } else { SUB_BORDER };
                        let btn = egui::Button::new(
                            RichText::new(format!("● {}", preset.label()))
                                .size(11.0)
                                .color(if is_active {
                                    Color32::WHITE
                                } else {
                                    preset.swatch_color()
                                }),
                        )
                        .fill(fill)
                        .stroke(Stroke::new(1.0, stroke_color))
                        .corner_radius(CornerRadius::same(3));

                        if ui.add(btn).on_hover_text(preset.tooltip()).clicked() {
                            state.apply_preset(preset, scene);
                        }
                    }
                });
            });

            ui.add_space(6.0);

            // Interactive Sun Compass + Readout
            section_card(ui, "SUN DIRECTION COMPASS", |ui| {
                ui.horizontal(|ui| {
                    if draw_sun_compass(ui, state, scene, 148.0) {
                        dir_dirty = true;
                    }
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Azimuth").size(10.0).color(TEXT_MUTED));
                        ui.label(
                            RichText::new(format!("{:05.1}°", state.azimuth.rem_euclid(360.0)))
                                .size(13.0)
                                .monospace()
                                .color(TEXT),
                        );
                        ui.add_space(6.0);
                        ui.label(RichText::new("Elevation").size(10.0).color(TEXT_MUTED));
                        ui.label(
                            RichText::new(format!("{:+.1}°", state.elevation))
                                .size(13.0)
                                .monospace()
                                .color(TEXT),
                        );
                        ui.add_space(6.0);
                        ui.label(RichText::new("Direction").size(10.0).color(TEXT_MUTED));
                        let d = scene.sun_direction;
                        ui.label(
                            RichText::new(format!("{:.2}, {:.2}, {:.2}", d.x, d.y, d.z))
                                .size(10.0)
                                .monospace()
                                .color(TEXT_MUTED),
                        );
                    });
                });
            });

            ui.add_space(6.0);

            // Directional Sun sliders & color
            section_card(ui, "DIRECTIONAL SUN", |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Azimuth").size(11.5).color(TEXT));
                    if ui
                        .add(
                            Slider::new(&mut state.azimuth, 0.0..=360.0)
                                .suffix("°")
                                .fixed_decimals(1),
                        )
                        .changed()
                    {
                        state.active_preset = None;
                        dir_dirty = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Elevation").size(11.5).color(TEXT));
                    if ui
                        .add(
                            Slider::new(
                                &mut state.elevation,
                                MIN_ELEVATION_DEG..=MAX_ELEVATION_DEG,
                            )
                            .suffix("°")
                            .fixed_decimals(1),
                        )
                        .changed()
                    {
                        state.active_preset = None;
                        dir_dirty = true;
                    }
                });
                ui.add_space(2.0);
                if color_row(ui, "Sun Color", &mut scene.sun_color) {
                    state.active_preset = None;
                }
            });

            ui.add_space(6.0);

            // Sky, Ambient & Exposure
            section_card(ui, "SKY & EXPOSURE", |ui| {
                if color_row(ui, "Sky Color", &mut scene.sky_color) {
                    state.active_preset = None;
                }
                if color_row(ui, "Ambient Color", &mut scene.ambient_color) {
                    state.active_preset = None;
                }
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Exposure").size(11.5).color(TEXT));
                    if ui
                        .add(
                            Slider::new(&mut state.exposure, MIN_EXPOSURE..=MAX_EXPOSURE)
                                .prefix("×")
                                .fixed_decimals(2),
                        )
                        .changed()
                    {
                        state.active_preset = None;
                    }
                });
            });

            ui.add_space(6.0);

            // Fog & Atmosphere Preview
            section_card(ui, "ATMOSPHERE & FOG", |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Fog Density").size(11.5).color(TEXT));
                    if ui
                        .add(
                            Slider::new(&mut state.fog_density, 0.0..=MAX_FOG_DENSITY)
                                .fixed_decimals(3),
                        )
                        .changed()
                    {
                        state.active_preset = None;
                    }
                });
                if color_row(ui, "Fog Color", &mut state.fog_color) {
                    state.active_preset = None;
                }
                ui.add_space(4.0);
                draw_atmosphere_strip(ui, state, scene);
            });
        });

    if dir_dirty {
        state.sync_to_scene(scene);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sun_direction_angles_round_trip() {
        for (az, el) in [
            (0.0, 45.0),
            (90.0, 20.0),
            (135.0, 68.0),
            (248.0, 11.5),
            (315.0, -4.0),
        ] {
            let dir = sun_direction_from_angles(az, el);
            assert!(
                (dir.length() - 1.0).abs() < 1e-4,
                "direction should be normalized"
            );
            let (out_az, out_el) = angles_from_sun_direction(dir);
            let az_diff = ((out_az - az + 540.0) % 360.0) - 180.0;
            assert!(az_diff.abs() < 0.1, "azimuth mismatch: {az} vs {out_az}");
            assert!(
                (out_el - el).abs() < 0.1,
                "elevation mismatch: {el} vs {out_el}"
            );
        }
    }

    #[test]
    fn presets_apply_distinct_lighting_and_update_scene() {
        let mut state = LightingPanelState::default();
        let mut scene = Scene::default_demo();

        state.apply_preset(LightingPreset::GoldenHour, &mut scene);
        assert_eq!(state.active_preset, Some(LightingPreset::GoldenHour));
        let golden_dir = scene.sun_direction;
        let golden_sun = scene.sun_color;

        state.apply_preset(LightingPreset::Twilight, &mut scene);
        assert_eq!(state.active_preset, Some(LightingPreset::Twilight));
        assert!(golden_dir.distance(scene.sun_direction) > 0.1);
        assert_ne!(golden_sun, scene.sun_color);
        assert!(state.elevation < 0.0);

        state.apply_preset(LightingPreset::Overcast, &mut scene);
        assert!(state.fog_density > LightingPreset::Noon.fog_density());
    }

    #[test]
    fn sync_to_scene_normalizes_direction() {
        let state = LightingPanelState {
            azimuth: 90.0,
            elevation: 90.0,
            ..Default::default()
        };
        let mut scene = Scene::default_demo();
        state.sync_to_scene(&mut scene);
        assert!((scene.sun_direction.y - (-1.0)).abs() < 1e-4);
    }

    #[test]
    fn show_lighting_panel_runs_in_headless_egui_context() {
        let ctx = egui::Context::default();
        let mut state = LightingPanelState::default();
        let mut scene = Scene::default_demo();

        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            show_lighting_panel(ui, &mut state, &mut scene);
        });
        output.textures_delta.clear();
        assert!(!output.shapes.is_empty());
    }
}
