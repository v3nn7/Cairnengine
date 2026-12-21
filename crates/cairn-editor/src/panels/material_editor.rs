use cairn_scene::Entity;
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, Margin, Mesh, Pos2, Rect, RichText,
    Sense, Shape, Slider, Stroke, StrokeKind, Ui, Vec2,
    epaint::{Vertex, WHITE_UV},
    vec2,
};

// Cairn Graphite Dark Theme palette (mirrors main.rs)
const U_BG_DEEP: Color32 = Color32::from_rgb(17, 20, 25); // #111419
const U_BG_INPUT: Color32 = Color32::from_rgb(19, 22, 29); // #13161D
const U_BG_WIDGET: Color32 = Color32::from_rgb(39, 45, 57); // #272D39
const U_BG_HOVER: Color32 = Color32::from_rgb(51, 59, 74); // #333B4A
const U_BORDER: Color32 = Color32::from_rgb(41, 47, 59); // #292F3B
const U_SUB_BORDER: Color32 = Color32::from_rgb(56, 64, 80); // #384050
const U_CARD_BG: Color32 = Color32::from_rgb(33, 38, 48); // #212630
const U_BLUE: Color32 = Color32::from_rgb(36, 98, 168); // #2462A8
const U_BLUE_BRIGHT: Color32 = Color32::from_rgb(76, 158, 245); // #4C9EF5
const U_SEL_ROW: Color32 = Color32::from_rgb(36, 59, 86); // #243B56
const U_TEXT: Color32 = Color32::from_rgb(226, 232, 240); // #E2E8F0
const U_MUTED: Color32 = Color32::from_rgb(138, 148, 166); // #8A94A6
const U_GREEN_OK: Color32 = Color32::from_rgb(52, 211, 153); // #34D399

const DEFAULT_COLOR: [f32; 3] = [0.75, 0.75, 0.78];
const DEFAULT_ROUGHNESS: f32 = 0.65;
const DEFAULT_METALLIC: f32 = 0.05;
const DEFAULT_AO: f32 = 1.0;
const DEFAULT_NORMAL_MAP: bool = false;

/// Curated physically-based material presets for quick authoring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaterialPreset {
    WeatheredStone,
    BrushedBrass,
    PolishedChrome,
    MatteClay,
    Obsidian,
}

impl MaterialPreset {
    pub const ALL: &'static [MaterialPreset] = &[
        MaterialPreset::WeatheredStone,
        MaterialPreset::BrushedBrass,
        MaterialPreset::PolishedChrome,
        MaterialPreset::MatteClay,
        MaterialPreset::Obsidian,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MaterialPreset::WeatheredStone => "Weathered Stone",
            MaterialPreset::BrushedBrass => "Brushed Brass",
            MaterialPreset::PolishedChrome => "Polished Chrome",
            MaterialPreset::MatteClay => "Matte Clay",
            MaterialPreset::Obsidian => "Obsidian",
        }
    }

    pub fn color(self) -> [f32; 3] {
        match self {
            MaterialPreset::WeatheredStone => [0.46, 0.45, 0.42],
            MaterialPreset::BrushedBrass => [0.83, 0.64, 0.28],
            MaterialPreset::PolishedChrome => [0.88, 0.90, 0.93],
            MaterialPreset::MatteClay => [0.68, 0.44, 0.34],
            MaterialPreset::Obsidian => [0.09, 0.09, 0.12],
        }
    }

    pub fn roughness(self) -> f32 {
        match self {
            MaterialPreset::WeatheredStone => 0.88,
            MaterialPreset::BrushedBrass => 0.32,
            MaterialPreset::PolishedChrome => 0.06,
            MaterialPreset::MatteClay => 0.94,
            MaterialPreset::Obsidian => 0.12,
        }
    }

    pub fn metallic(self) -> f32 {
        match self {
            MaterialPreset::WeatheredStone => 0.02,
            MaterialPreset::BrushedBrass => 0.96,
            MaterialPreset::PolishedChrome => 1.00,
            MaterialPreset::MatteClay => 0.00,
            MaterialPreset::Obsidian => 0.10,
        }
    }

    pub fn ao(self) -> f32 {
        match self {
            MaterialPreset::WeatheredStone => 0.72,
            MaterialPreset::BrushedBrass => 0.92,
            MaterialPreset::PolishedChrome => 1.00,
            MaterialPreset::MatteClay => 0.86,
            MaterialPreset::Obsidian => 0.95,
        }
    }

    pub fn normal_map(self) -> bool {
        match self {
            MaterialPreset::WeatheredStone => true,
            MaterialPreset::BrushedBrass => true,
            MaterialPreset::PolishedChrome => false,
            MaterialPreset::MatteClay => true,
            MaterialPreset::Obsidian => false,
        }
    }

    /// Applies this preset's PBR parameters to an entity.
    pub fn apply(self, entity: &mut Entity) {
        entity.color = self.color();
        entity.roughness = self.roughness();
        entity.metallic = self.metallic();
        entity.ao = self.ao();
        entity.normal_map = self.normal_map();
    }

    /// Returns true if the entity's material properties match this preset.
    pub fn matches(self, entity: &Entity) -> bool {
        const EPS: f32 = 1e-3;
        let c = self.color();
        (entity.color[0] - c[0]).abs() <= EPS
            && (entity.color[1] - c[1]).abs() <= EPS
            && (entity.color[2] - c[2]).abs() <= EPS
            && (entity.roughness - self.roughness()).abs() <= EPS
            && (entity.metallic - self.metallic()).abs() <= EPS
            && (entity.ao - self.ao()).abs() <= EPS
            && entity.normal_map == self.normal_map()
    }
}

/// Renders an Unreal/Unity-style Material Editor panel for the given entity.
///
/// Returns `true` if any material parameter on `entity` was modified.
pub fn show_material_editor(ui: &mut Ui, entity: &mut Entity) -> bool {
    let mut changed = false;

    egui::Frame::new()
        .fill(U_CARD_BG)
        .stroke(Stroke::new(1.0, U_BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            // Header row
            ui.horizontal(|ui| {
                ui.label(RichText::new("Material").color(U_TEXT).strong().size(12.5));
                ui.label(RichText::new("PBR Standard").color(U_MUTED).size(10.5));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let is_default = (entity.color[0] - DEFAULT_COLOR[0]).abs() <= 1e-3
                        && (entity.color[1] - DEFAULT_COLOR[1]).abs() <= 1e-3
                        && (entity.color[2] - DEFAULT_COLOR[2]).abs() <= 1e-3
                        && (entity.roughness - DEFAULT_ROUGHNESS).abs() <= 1e-3
                        && (entity.metallic - DEFAULT_METALLIC).abs() <= 1e-3
                        && (entity.ao - DEFAULT_AO).abs() <= 1e-3
                        && entity.normal_map == DEFAULT_NORMAL_MAP;

                    let reset_btn = ui.add_enabled(
                        !is_default,
                        egui::Button::new(RichText::new("Reset").size(10.5))
                            .fill(U_BG_WIDGET)
                            .stroke(Stroke::new(1.0, U_BORDER))
                            .corner_radius(CornerRadius::same(3)),
                    );
                    if reset_btn.clicked() {
                        entity.color = DEFAULT_COLOR;
                        entity.roughness = DEFAULT_ROUGHNESS;
                        entity.metallic = DEFAULT_METALLIC;
                        entity.ao = DEFAULT_AO;
                        entity.normal_map = DEFAULT_NORMAL_MAP;
                        changed = true;
                    }
                });
            });

            ui.add_space(6.0);

            // Live PBR sphere swatch preview
            paint_pbr_swatch(ui, entity);

            ui.add_space(8.0);

            // Presets section
            ui.label(RichText::new("Presets").color(U_MUTED).size(11.0));
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for &preset in MaterialPreset::ALL {
                    let active = preset.matches(entity);
                    let resp = preset_button(ui, preset, active);
                    if resp.clicked() {
                        preset.apply(entity);
                        changed = true;
                    }
                }
            });

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);

            // PBR property grid
            egui::Grid::new("material_editor_pbr_grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .min_col_width(86.0)
                .show(ui, |ui| {
                    // Albedo
                    ui.label(RichText::new("Albedo").color(U_MUTED).size(11.5));
                    ui.horizontal(|ui| {
                        if ui.color_edit_button_rgb(&mut entity.color).changed() {
                            changed = true;
                        }
                        let hex = rgb_to_hex(entity.color);
                        ui.label(RichText::new(hex).color(U_MUTED).monospace().size(11.0));
                    });
                    ui.end_row();

                    // Roughness
                    ui.label(RichText::new("Roughness").color(U_MUTED).size(11.5));
                    if ui
                        .add(
                            Slider::new(&mut entity.roughness, 0.0..=1.0)
                                .fixed_decimals(2)
                                .clamping(egui::SliderClamping::Always),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    ui.end_row();

                    // Metallic
                    ui.label(RichText::new("Metallic").color(U_MUTED).size(11.5));
                    if ui
                        .add(
                            Slider::new(&mut entity.metallic, 0.0..=1.0)
                                .fixed_decimals(2)
                                .clamping(egui::SliderClamping::Always),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    ui.end_row();

                    // Ambient Occlusion
                    ui.label(RichText::new("AO").color(U_MUTED).size(11.5));
                    if ui
                        .add(
                            Slider::new(&mut entity.ao, 0.0..=1.0)
                                .fixed_decimals(2)
                                .clamping(egui::SliderClamping::Always),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    ui.end_row();

                    // Normal Map
                    ui.label(RichText::new("Normal Map").color(U_MUTED).size(11.5));
                    if ui
                        .checkbox(
                            &mut entity.normal_map,
                            RichText::new("Tangent-Space").color(U_TEXT).size(11.0),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    ui.end_row();
                });
        });

    changed
}

fn preset_button(ui: &mut Ui, preset: MaterialPreset, active: bool) -> egui::Response {
    let swatch = linear_to_color32(preset.color());
    let label = preset.label();
    let font_id = FontId::proportional(11.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id, U_TEXT);

    let desired_size = vec2(galley.size().x + 26.0, 22.0);
    let (rect, response) = ui.allocate_exact_size(desired_size, Sense::click());

    let fill = if active {
        U_SEL_ROW
    } else if response.hovered() {
        U_BG_HOVER
    } else {
        U_BG_WIDGET
    };
    let border_col = if active {
        U_BLUE_BRIGHT
    } else if response.hovered() {
        U_SUB_BORDER
    } else {
        U_BORDER
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(3), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(1.0, border_col),
        StrokeKind::Inside,
    );

    let dot_center = Pos2::new(rect.left() + 10.0, rect.center().y);
    painter.circle_filled(dot_center, 4.5, swatch);
    painter.circle_stroke(
        dot_center,
        4.5,
        Stroke::new(0.8, Color32::from_black_alpha(120)),
    );

    let text_pos = Pos2::new(rect.left() + 19.0, rect.center().y - galley.size().y * 0.5);
    painter.galley(
        text_pos,
        galley,
        if active { U_BLUE_BRIGHT } else { U_TEXT },
    );

    response.on_hover_text(format!(
        "{} — R:{:.2} M:{:.2} AO:{:.2}{}",
        label,
        preset.roughness(),
        preset.metallic(),
        preset.ao(),
        if preset.normal_map() { " +NRM" } else { "" }
    ))
}

fn paint_pbr_swatch(ui: &mut Ui, entity: &Entity) {
    let available_w = ui.available_width().max(120.0);
    let preview_h = 112.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(available_w, preview_h), Sense::hover());

    let painter = ui.painter();

    // Dark studio backdrop frame
    painter.rect_filled(rect, CornerRadius::same(4), U_BG_DEEP);

    // Subtle studio checkerboard floor hint
    let cell = 10.0;
    let clip = painter.with_clip_rect(rect.shrink(1.0));
    let mut y = rect.top() + 1.0;
    let mut row = 0usize;
    while y < rect.bottom() - 1.0 {
        let mut x = rect.left() + 1.0;
        let mut col = 0usize;
        while x < rect.right() - 1.0 {
            if (row + col).is_multiple_of(2) {
                let c_rect = Rect::from_min_size(Pos2::new(x, y), vec2(cell, cell));
                clip.rect_filled(c_rect, CornerRadius::ZERO, Color32::from_rgb(22, 26, 33));
            }
            x += cell;
            col += 1;
        }
        y += cell;
        row += 1;
    }

    // Center sphere slightly left when wide enough so readout badge sits cleanly
    let radius = (preview_h * 0.39).min(rect.width() * 0.28);
    let center = if rect.width() > 210.0 {
        Pos2::new(rect.left() + radius + 22.0, rect.center().y - 2.0)
    } else {
        Pos2::new(rect.center().x, rect.center().y - 2.0)
    };

    // Soft ground shadow oval
    let shadow_center = Pos2::new(center.x, center.y + radius * 0.92);
    for i in (0..4).rev() {
        let t = i as f32 / 3.0;
        let alpha = ((1.0 - t) * 70.0) as u8;
        let r = radius * (0.45 + 0.35 * t);
        clip.circle_filled(
            Pos2::new(shadow_center.x, shadow_center.y + t * 2.0),
            r * 0.55,
            Color32::from_black_alpha(alpha),
        );
    }

    // Shaded PBR sphere mesh (smooth per-vertex GGX-inspired lighting)
    let mesh = build_pbr_sphere_mesh(
        center,
        radius,
        entity.color,
        entity.roughness.clamp(0.0, 1.0),
        entity.metallic.clamp(0.0, 1.0),
        entity.ao.clamp(0.0, 1.0),
        entity.normal_map,
    );
    clip.add(Shape::mesh(mesh));

    // Subtle crisp rim outline
    clip.circle_stroke(
        center,
        radius,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
    );

    // Studio readout badge on the right when space permits
    if rect.width() > 210.0 {
        let info_x = center.x + radius + 18.0;
        let mut info_y = rect.top() + 20.0;
        clip.text(
            Pos2::new(info_x, info_y),
            Align2::LEFT_TOP,
            &entity.name,
            FontId::proportional(12.0),
            U_TEXT,
        );
        info_y += 18.0;
        clip.text(
            Pos2::new(info_x, info_y),
            Align2::LEFT_TOP,
            format!("Roughness  {:.2}", entity.roughness),
            FontId::monospace(10.5),
            U_MUTED,
        );
        info_y += 15.0;
        clip.text(
            Pos2::new(info_x, info_y),
            Align2::LEFT_TOP,
            format!("Metallic   {:.2}", entity.metallic),
            FontId::monospace(10.5),
            U_MUTED,
        );
        info_y += 15.0;
        clip.text(
            Pos2::new(info_x, info_y),
            Align2::LEFT_TOP,
            format!("Occlusion  {:.2}", entity.ao),
            FontId::monospace(10.5),
            U_MUTED,
        );
        if entity.normal_map {
            info_y += 16.0;
            let badge_rect = Rect::from_min_size(Pos2::new(info_x, info_y), vec2(52.0, 16.0));
            clip.rect_filled(
                badge_rect,
                CornerRadius::same(3),
                Color32::from_rgba_unmultiplied(52, 211, 153, 32),
            );
            clip.rect_stroke(
                badge_rect,
                CornerRadius::same(3),
                Stroke::new(1.0, U_GREEN_OK),
                StrokeKind::Inside,
            );
            clip.text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                "NORMAL",
                FontId::proportional(9.0),
                U_GREEN_OK,
            );
        }
    }

    // Outer border
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, U_BORDER),
        StrokeKind::Inside,
    );
}

/// Builds a smooth shaded disc mesh approximating a PBR-lit sphere.
fn build_pbr_sphere_mesh(
    center: Pos2,
    radius: f32,
    albedo: [f32; 3],
    roughness: f32,
    metallic: f32,
    ao: f32,
    normal_map: bool,
) -> Mesh {
    const RINGS: usize = 14;
    const SECTORS: usize = 36;

    let mut mesh = Mesh::default();
    mesh.vertices.reserve(1 + RINGS * SECTORS);

    // Center vertex (facing directly toward camera)
    let center_col = shade_pbr_point(0.0, 0.0, 1.0, albedo, roughness, metallic, ao, normal_map);
    mesh.vertices.push(Vertex {
        pos: center,
        uv: WHITE_UV,
        color: center_col,
    });

    for ring in 1..=RINGS {
        let r_frac = ring as f32 / RINGS as f32;
        let z = (1.0 - r_frac * r_frac).max(0.0).sqrt();

        for sector in 0..SECTORS {
            let theta = (sector as f32 / SECTORS as f32) * std::f32::consts::TAU;
            let nx = theta.cos() * r_frac;
            let ny = theta.sin() * r_frac;

            let pos = Pos2::new(center.x + nx * radius, center.y + ny * radius);
            let color = shade_pbr_point(nx, ny, z, albedo, roughness, metallic, ao, normal_map);
            mesh.vertices.push(Vertex {
                pos,
                uv: WHITE_UV,
                color,
            });
        }
    }

    // Center fan (ring 1)
    for sector in 0..SECTORS {
        let next = (sector + 1) % SECTORS;
        mesh.add_triangle(0, (1 + sector) as u32, (1 + next) as u32);
    }

    // Outer rings
    for ring in 1..RINGS {
        let base_a = 1 + (ring - 1) * SECTORS;
        let base_b = 1 + ring * SECTORS;
        for sector in 0..SECTORS {
            let next = (sector + 1) % SECTORS;
            let a0 = (base_a + sector) as u32;
            let a1 = (base_a + next) as u32;
            let b0 = (base_b + sector) as u32;
            let b1 = (base_b + next) as u32;
            mesh.add_triangle(a0, b0, b1);
            mesh.add_triangle(a0, b1, a1);
        }
    }

    mesh
}

/// Evaluates a compact GGX-inspired PBR shading model for a sphere normal.
///
/// Screen coordinates have +Y downward, so the key light sits in the upper-left.
#[allow(clippy::too_many_arguments)]
fn shade_pbr_point(
    mut nx: f32,
    mut ny: f32,
    mut nz: f32,
    albedo: [f32; 3],
    roughness: f32,
    metallic: f32,
    ao: f32,
    normal_map: bool,
) -> Color32 {
    if normal_map {
        // Subtle procedural tangent-space micro-bump so toggling Normal Map is immediately visible
        let bump_x = (nx * 18.0).sin() * (ny * 14.0).cos() * 0.14;
        let bump_y = (ny * 18.0).cos() * (nx * 14.0).sin() * 0.14;
        nx += bump_x;
        ny += bump_y;
        let len = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-5);
        nx /= len;
        ny /= len;
        nz /= len;
    }

    // Key light (upper-left-front) and subtle cool fill light (lower-right)
    let (lx, ly, lz) = normalize3(-0.48, -0.55, 0.68);
    let (fx, fy, fz) = normalize3(0.65, 0.45, 0.40);
    // View vector points straight out toward viewer (+Z)
    let (hx, hy, hz) = normalize3(lx, ly, lz + 1.0);

    let ndl = (nx * lx + ny * ly + nz * lz).max(0.0);
    let ndf = (nx * fx + ny * fy + nz * fz).max(0.0);
    let ndh = (nx * hx + ny * hy + nz * hz).max(0.0);
    let ndv = nz.max(0.0);

    // Metallic workflow F0
    let f0 = [
        lerp(0.04, albedo[0], metallic),
        lerp(0.04, albedo[1], metallic),
        lerp(0.04, albedo[2], metallic),
    ];

    // GGX specular approximation
    let alpha = (roughness * roughness).max(0.02);
    let a2 = alpha * alpha;
    let denom = ndh * ndh * (a2 - 1.0) + 1.0;
    let d = a2 / (std::f32::consts::PI * denom * denom).max(1e-5);
    let spec_scale = (d * 0.18).min(3.5) * ndl;

    // Schlick Fresnel
    let fresnel_t = (1.0 - ndv).powi(5);
    let rim = (1.0 - ndv).powf(2.8) * (1.0 - roughness * 0.65) * 0.45;

    // Ambient + environment reflection gradient (sky above, ground below)
    let env_t = (-ny * 0.5 + 0.5).clamp(0.0, 1.0);
    let env_sky = [0.24, 0.30, 0.40];
    let env_ground = [0.06, 0.06, 0.07];
    let env = [
        lerp(env_ground[0], env_sky[0], env_t),
        lerp(env_ground[1], env_sky[1], env_t),
        lerp(env_ground[2], env_sky[2], env_t),
    ];

    let kd = 1.0 - metallic;
    let mut out = [0.0f32; 3];
    for c in 0..3 {
        let fresnel = f0[c] + (1.0 - f0[c]) * fresnel_t;
        let diffuse = albedo[c] * kd * (ndl * 0.92 + ndf * 0.22);
        let ambient = albedo[c] * kd * (0.14 * ao)
            + env[c]
                * (0.28 + 0.55 * metallic)
                * (1.0 - roughness * 0.55)
                * ao
                * lerp(1.0, albedo[c], metallic);
        let specular = fresnel * spec_scale * 2.2;
        let rim_light = env_sky[c] * rim * lerp(0.5, albedo[c], metallic);

        let linear = diffuse + ambient + specular + rim_light;
        // Soft Reinhard tonemap + gamma encode
        let mapped = linear / (1.0 + linear * 0.35);
        out[c] = mapped.clamp(0.0, 1.0).powf(1.0 / 2.2);
    }

    Color32::from_rgb(
        (out[0] * 255.0).round() as u8,
        (out[1] * 255.0).round() as u8,
        (out[2] * 255.0).round() as u8,
    )
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn normalize3(x: f32, y: f32, z: f32) -> (f32, f32, f32) {
    let len = (x * x + y * y + z * z).sqrt().max(1e-6);
    (x / len, y / len, z / len)
}

#[inline]
fn linear_to_color32(rgb: [f32; 3]) -> Color32 {
    Color32::from_rgb(
        (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

fn rgb_to_hex(rgb: [f32; 3]) -> String {
    let r = (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{r:02X}{g:02X}{b:02X}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_scene::MeshKind;
    use glam::Vec3;
    use std::collections::HashSet;

    fn make_entity() -> Entity {
        Entity::new(1, "TestCube", Vec3::ZERO, MeshKind::Cube)
    }

    #[test]
    fn preset_all_contains_five_unique_presets() {
        assert_eq!(MaterialPreset::ALL.len(), 5);
        let labels: HashSet<&str> = MaterialPreset::ALL.iter().map(|p| p.label()).collect();
        assert_eq!(labels.len(), 5);
        for &label in &labels {
            assert!(!label.is_empty());
        }
    }

    #[test]
    fn preset_values_are_in_unit_range() {
        for &preset in MaterialPreset::ALL {
            for ch in preset.color() {
                assert!((0.0..=1.0).contains(&ch), "{preset:?} color out of range");
            }
            assert!(
                (0.0..=1.0).contains(&preset.roughness()),
                "{preset:?} roughness out of range"
            );
            assert!(
                (0.0..=1.0).contains(&preset.metallic()),
                "{preset:?} metallic out of range"
            );
            assert!(
                (0.0..=1.0).contains(&preset.ao()),
                "{preset:?} ao out of range"
            );
        }
    }

    #[test]
    fn apply_sets_all_entity_material_fields_and_matches() {
        let mut entity = make_entity();
        for &preset in MaterialPreset::ALL {
            preset.apply(&mut entity);
            assert_eq!(entity.color, preset.color());
            assert_eq!(entity.roughness, preset.roughness());
            assert_eq!(entity.metallic, preset.metallic());
            assert_eq!(entity.ao, preset.ao());
            assert_eq!(entity.normal_map, preset.normal_map());
            assert!(preset.matches(&entity));

            for &other in MaterialPreset::ALL {
                if other != preset {
                    assert!(!other.matches(&entity));
                }
            }
        }
    }

    #[test]
    fn matches_detects_single_field_drift() {
        let mut entity = make_entity();
        MaterialPreset::BrushedBrass.apply(&mut entity);
        assert!(MaterialPreset::BrushedBrass.matches(&entity));

        entity.roughness += 0.05;
        assert!(!MaterialPreset::BrushedBrass.matches(&entity));

        MaterialPreset::BrushedBrass.apply(&mut entity);
        entity.normal_map = !entity.normal_map;
        assert!(!MaterialPreset::BrushedBrass.matches(&entity));
    }

    #[test]
    fn pbr_sphere_mesh_builds_valid_geometry() {
        let mesh = build_pbr_sphere_mesh(
            Pos2::new(50.0, 50.0),
            36.0,
            MaterialPreset::PolishedChrome.color(),
            MaterialPreset::PolishedChrome.roughness(),
            MaterialPreset::PolishedChrome.metallic(),
            MaterialPreset::PolishedChrome.ao(),
            false,
        );
        assert!(!mesh.vertices.is_empty());
        assert!(!mesh.indices.is_empty());
        assert_eq!(mesh.indices.len() % 3, 0);
    }

    #[test]
    fn rgb_to_hex_formats_expected_string() {
        assert_eq!(rgb_to_hex([1.0, 0.0, 0.5]), "#FF0080");
        assert_eq!(rgb_to_hex([0.0, 0.0, 0.0]), "#000000");
        assert_eq!(rgb_to_hex([1.0, 1.0, 1.0]), "#FFFFFF");
    }
}
