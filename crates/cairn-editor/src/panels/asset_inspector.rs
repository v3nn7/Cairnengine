//! Asset Inspector panel for `cairn-editor`.
//!
//! Displays crisp dark-card metadata for the currently selected asset in the
//! Content Browser, including its type badge, human-readable file size, full
//! path, and optional summary lines.

use egui::{
    Color32, CornerRadius, Frame, Grid, Margin, RichText, ScrollArea, Stroke, Ui, Vec2, vec2,
};

// Cairn Graphite Dark Theme palette (matches cairn-editor/src/main.rs).
const CARD_BG: Color32 = Color32::from_rgb(28, 32, 41); // #1C2029
const INNER_BG: Color32 = Color32::from_rgb(19, 22, 29); // #13161D
const BADGE_BG: Color32 = Color32::from_rgb(39, 45, 57); // #272D39
const CARD_BORDER: Color32 = Color32::from_rgb(41, 47, 59); // #292F3B
const ACCENT: Color32 = Color32::from_rgb(76, 158, 245); // #4C9EF5
const TEXT: Color32 = Color32::from_rgb(226, 232, 240); // #E2E8F0
const MUTED: Color32 = Color32::from_rgb(138, 148, 166); // #8A94A6
const SUBTLE: Color32 = Color32::from_rgb(98, 108, 126); // #626C7E

/// Metadata snapshot for an asset shown in [`show_asset_inspector`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectedAsset {
    /// Logical or filesystem path to the asset.
    pub path: String,
    /// Human-readable asset kind (e.g. `"Mesh"`, `"Texture"`, `"Shader"`).
    pub kind: String,
    /// File size in bytes.
    pub byte_size: u64,
    /// Additional summary lines (e.g. `"Dimensions: 2048x2048"` or free-form notes).
    pub summary: Vec<String>,
}

impl InspectedAsset {
    /// Create a new [`InspectedAsset`] with an empty summary list.
    pub fn new(path: impl Into<String>, kind: impl Into<String>, byte_size: u64) -> Self {
        Self {
            path: path.into(),
            kind: kind.into(),
            byte_size,
            summary: Vec::new(),
        }
    }

    /// Replace the summary lines with the provided iterator.
    pub fn with_summary(mut self, lines: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.summary = lines.into_iter().map(Into::into).collect();
        self
    }

    /// Append a single summary line.
    pub fn with_line(mut self, line: impl Into<String>) -> Self {
        self.summary.push(line.into());
        self
    }

    /// Extract the file name from [`Self::path`], handling both `/` and `\` separators.
    pub fn file_name(&self) -> &str {
        let trimmed = self.path.trim_end_matches(['/', '\\']);
        match trimmed.rfind(['/', '\\']) {
            Some(idx) => &trimmed[idx + 1..],
            None => trimmed,
        }
    }

    /// Extract the file extension without the leading dot, if any.
    pub fn extension(&self) -> Option<&str> {
        let name = self.file_name();
        let dot = name.rfind('.')?;
        if dot == 0 || dot + 1 >= name.len() {
            return None;
        }
        Some(&name[dot + 1..])
    }

    /// Format [`Self::byte_size`] as a human-readable string.
    pub fn formatted_size(&self) -> String {
        format_byte_size(self.byte_size)
    }
}

/// Format a byte count into a human-readable size string using binary (1024-based) units.
///
/// Examples:
/// - `0` -> `"0 B"`
/// - `512` -> `"512 B"`
/// - `1536` -> `"1.5 KB"`
/// - `2_621_440` -> `"2.5 MB"`
pub fn format_byte_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;

    let value = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if value < MIB {
        format!("{:.1} KB", value / KIB)
    } else if value < GIB {
        format!("{:.1} MB", value / MIB)
    } else if value < TIB {
        format!("{:.1} GB", value / GIB)
    } else {
        format!("{:.1} TB", value / TIB)
    }
}

/// Render the Asset Inspector panel for an optional selected [`InspectedAsset`].
pub fn show_asset_inspector(ui: &mut Ui, asset: Option<&InspectedAsset>) {
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("ASSET INSPECTOR")
                    .size(11.0)
                    .strong()
                    .color(MUTED),
            );
        });
        ui.add_space(6.0);

        match asset {
            None => show_empty_state(ui),
            Some(asset) => {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        show_header_card(ui, asset);
                        ui.add_space(8.0);
                        show_metadata_card(ui, asset);
                        ui.add_space(8.0);
                        show_summary_card(ui, asset);
                    });
            }
        }
    });
}

fn card_frame() -> Frame {
    Frame::new()
        .fill(CARD_BG)
        .stroke(Stroke::new(1.0, CARD_BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(12))
}

fn show_empty_state(ui: &mut Ui) {
    card_frame().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.vertical_centered(|ui| {
            ui.add_space(14.0);
            ui.label(
                RichText::new("No Asset Selected")
                    .size(14.0)
                    .strong()
                    .color(TEXT),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new("Select an asset in the Content Browser to inspect its metadata.")
                    .size(12.0)
                    .color(MUTED),
            );
            ui.add_space(14.0);
        });
    });
}

fn show_header_card(ui: &mut Ui, asset: &InspectedAsset) {
    let accent = kind_accent_color(&asset.kind);
    let badge_label = if asset.kind.trim().is_empty() {
        "ASSET".to_string()
    } else {
        asset.kind.to_ascii_uppercase()
    };

    card_frame().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            // Vertical accent bar matching Content Browser thumbnail cards.
            let (bar_rect, _) = ui.allocate_exact_size(vec2(4.0, 36.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(bar_rect, CornerRadius::same(2), accent);

            ui.add_space(8.0);

            ui.vertical(|ui| {
                ui.horizontal_wrapped(|ui| {
                    let display_name = if asset.file_name().is_empty() {
                        asset.path.as_str()
                    } else {
                        asset.file_name()
                    };
                    ui.label(RichText::new(display_name).size(15.0).strong().color(TEXT));
                    show_kind_badge(ui, &badge_label, accent);
                });

                ui.add_space(2.0);
                ui.label(
                    RichText::new(asset.formatted_size())
                        .size(11.5)
                        .color(MUTED),
                );
            });
        });
    });
}

fn show_kind_badge(ui: &mut Ui, label: &str, accent: Color32) {
    let pill_bg = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 36);
    let pill_stroke = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 120);

    Frame::new()
        .fill(pill_bg)
        .stroke(Stroke::new(1.0, pill_stroke))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(10.0).strong().color(accent));
        });
}

fn show_metadata_card(ui: &mut Ui, asset: &InspectedAsset) {
    card_frame().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new("METADATA").size(10.5).strong().color(MUTED));
        ui.add_space(6.0);

        Frame::new()
            .fill(INNER_BG)
            .stroke(Stroke::new(1.0, CARD_BORDER))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                Grid::new(("asset_inspector_meta", &asset.path))
                    .num_columns(2)
                    .spacing(Vec2::new(12.0, 6.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new("Kind").size(12.0).color(MUTED));
                        ui.label(
                            RichText::new(if asset.kind.is_empty() {
                                "Unknown"
                            } else {
                                asset.kind.as_str()
                            })
                            .size(12.0)
                            .color(TEXT),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Size").size(12.0).color(MUTED));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(asset.formatted_size()).size(12.0).color(TEXT));
                            ui.label(
                                RichText::new(format!("({} B)", asset.byte_size))
                                    .size(11.0)
                                    .color(SUBTLE),
                            );
                        });
                        ui.end_row();

                        if let Some(ext) = asset.extension() {
                            ui.label(RichText::new("Format").size(12.0).color(MUTED));
                            Frame::new()
                                .fill(BADGE_BG)
                                .corner_radius(CornerRadius::same(3))
                                .inner_margin(Margin::symmetric(5, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(format!(".{ext}"))
                                            .size(11.0)
                                            .monospace()
                                            .color(TEXT),
                                    );
                                });
                            ui.end_row();
                        }

                        ui.label(RichText::new("Path").size(12.0).color(MUTED));
                        ui.add(
                            egui::Label::new(
                                RichText::new(&asset.path)
                                    .size(11.5)
                                    .monospace()
                                    .color(TEXT),
                            )
                            .wrap()
                            .selectable(true),
                        );
                        ui.end_row();
                    });
            });
    });
}

fn show_summary_card(ui: &mut Ui, asset: &InspectedAsset) {
    card_frame().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new("SUMMARY").size(10.5).strong().color(MUTED));
        ui.add_space(6.0);

        if asset.summary.is_empty() {
            ui.label(
                RichText::new("No summary details available.")
                    .size(12.0)
                    .italics()
                    .color(SUBTLE),
            );
            return;
        }

        Frame::new()
            .fill(INNER_BG)
            .stroke(Stroke::new(1.0, CARD_BORDER))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical(|ui| {
                    for (idx, line) in asset.summary.iter().enumerate() {
                        if idx > 0 {
                            ui.add_space(4.0);
                        }
                        if let Some((key, value)) = line.split_once(": ") {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(format!("{key}:")).size(12.0).color(MUTED));
                                ui.label(RichText::new(value).size(12.0).color(TEXT));
                            });
                        } else {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("•").size(12.0).color(ACCENT));
                                ui.label(RichText::new(line).size(12.0).color(TEXT));
                            });
                        }
                    }
                });
            });
    });
}

fn kind_accent_color(kind: &str) -> Color32 {
    match kind.trim().to_ascii_lowercase().as_str() {
        "mesh" | "model" | "geometry" => Color32::from_rgb(76, 158, 245), // Steel blue
        "material" | "pbr" => Color32::from_rgb(82, 196, 114),            // Emerald green
        "shader" | "wgsl" | "hlsl" | "glsl" => Color32::from_rgb(174, 118, 245), // Violet
        "scene" | "level" => Color32::from_rgb(245, 166, 66),             // Amber
        "audio" | "sound" => Color32::from_rgb(64, 206, 214),             // Cyan
        "script" | "code" => Color32::from_rgb(235, 102, 120),            // Coral red
        "texture" | "image" => Color32::from_rgb(232, 131, 180),          // Rose
        "folder" | "directory" => Color32::from_rgb(209, 173, 92),        // Warm brass
        _ => ACCENT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_byte_size_scales_across_units() {
        assert_eq!(format_byte_size(0), "0 B");
        assert_eq!(format_byte_size(512), "512 B");
        assert_eq!(format_byte_size(1023), "1023 B");
        assert_eq!(format_byte_size(1024), "1.0 KB");
        assert_eq!(format_byte_size(1536), "1.5 KB");
        assert_eq!(format_byte_size(2 * 1024 * 1024 + 512 * 1024), "2.5 MB");
        assert_eq!(format_byte_size(3 * 1024 * 1024 * 1024), "3.0 GB");
        assert_eq!(format_byte_size(4 * 1024_u64.pow(4)), "4.0 TB");
    }

    #[test]
    fn inspected_asset_path_and_summary_helpers() {
        let asset = InspectedAsset::new("assets/meshes/crate_01.glb", "Mesh", 4096)
            .with_summary(["Vertices: 1024", "Triangles: 512"])
            .with_line("Single PBR material");

        assert_eq!(asset.file_name(), "crate_01.glb");
        assert_eq!(asset.extension(), Some("glb"));
        assert_eq!(asset.formatted_size(), "4.0 KB");
        assert_eq!(asset.summary.len(), 3);

        let win_asset = InspectedAsset::new(r"assets\shaders\pbr.wgsl", "Shader", 2048);
        assert_eq!(win_asset.file_name(), "pbr.wgsl");
        assert_eq!(win_asset.extension(), Some("wgsl"));

        let no_ext = InspectedAsset::new("assets/README", "Text", 128);
        assert_eq!(no_ext.file_name(), "README");
        assert_eq!(no_ext.extension(), None);

        let dotfile = InspectedAsset::new("assets/.gitignore", "Text", 64);
        assert_eq!(dotfile.file_name(), ".gitignore");
        assert_eq!(dotfile.extension(), None);
    }

    #[test]
    fn show_asset_inspector_renders_empty_minimal_and_full_cards() {
        let ctx = egui::Context::default();

        // Empty state
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show_asset_inspector(ui, None);
            });
        });
        out.textures_delta.clear();

        // Minimal asset without summary lines
        let minimal = InspectedAsset::new("assets/audio/click.wav", "Audio", 768);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show_asset_inspector(ui, Some(&minimal));
            });
        });
        out.textures_delta.clear();

        // Rich asset with key-value and bullet summary lines
        let full =
            InspectedAsset::new("assets/meshes/hero.gltf", "Mesh", 2_621_440).with_summary([
                "Vertices: 12,480",
                "Triangles: 8,210",
                "Contains tangent space attributes",
            ]);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show_asset_inspector(ui, Some(&full));
            });
        });
        out.textures_delta.clear();
    }
}
