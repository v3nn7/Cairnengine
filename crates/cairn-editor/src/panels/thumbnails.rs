//! Asset thumbnail cache and vector preview renderer for `cairn-editor`.
//!
//! Provides [`ThumbnailKind`], an LRU-capped [`ThumbnailCache`] for placeholder
//! asset thumbnail metadata, and [`draw_asset_thumbnail`] which paints crisp
//! Unreal/Unity-style vector previews using [`egui::Painter`].

use std::collections::HashMap;

use egui::{Color32, CornerRadius, Painter, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

// Cairn Graphite Dark Theme palette (matches cairn-editor/src/main.rs).
const CARD_BG: Color32 = Color32::from_rgb(26, 30, 38);
const CARD_BORDER: Color32 = Color32::from_rgb(41, 47, 59);
const CARD_SHADOW: Color32 = Color32::from_black_alpha(90);

/// Categories of project assets that have vector thumbnail previews.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThumbnailKind {
    Mesh,
    Material,
    Shader,
    Scene,
    Audio,
    Script,
    Folder,
}

impl ThumbnailKind {
    /// All thumbnail variants in display order.
    pub const ALL: [Self; 7] = [
        Self::Mesh,
        Self::Material,
        Self::Shader,
        Self::Scene,
        Self::Audio,
        Self::Script,
        Self::Folder,
    ];

    /// Human-readable asset type label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mesh => "Mesh",
            Self::Material => "Material",
            Self::Shader => "Shader",
            Self::Scene => "Scene",
            Self::Audio => "Audio",
            Self::Script => "Script",
            Self::Folder => "Folder",
        }
    }

    /// Short uppercase badge tag for compact UI overlays.
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Mesh => "MSH",
            Self::Material => "MAT",
            Self::Shader => "SHD",
            Self::Scene => "SCN",
            Self::Audio => "AUD",
            Self::Script => "SCR",
            Self::Folder => "DIR",
        }
    }

    /// Unreal/Unity-style accent color bar tint for this asset type.
    pub const fn accent_color(self) -> Color32 {
        match self {
            Self::Mesh => Color32::from_rgb(76, 158, 245), // Steel blue
            Self::Material => Color32::from_rgb(82, 196, 114), // Emerald green
            Self::Shader => Color32::from_rgb(174, 118, 245), // Violet
            Self::Scene => Color32::from_rgb(245, 166, 66), // Amber
            Self::Audio => Color32::from_rgb(64, 206, 214), // Cyan
            Self::Script => Color32::from_rgb(235, 102, 120), // Coral red
            Self::Folder => Color32::from_rgb(209, 173, 92), // Warm brass
        }
    }

    /// Infer a [`ThumbnailKind`] from a file extension (with or without leading dot).
    pub fn from_extension(ext: &str) -> Option<Self> {
        let normalized = ext.trim_start_matches('.').to_ascii_lowercase();
        match normalized.as_str() {
            "obj" | "fbx" | "gltf" | "glb" | "mesh" | "stl" => Some(Self::Mesh),
            "mat" | "material" | "pbr" => Some(Self::Material),
            "wgsl" | "hlsl" | "glsl" | "shader" | "spv" => Some(Self::Shader),
            "scn" | "scene" | "cairn" | "level" => Some(Self::Scene),
            "wav" | "ogg" | "mp3" | "flac" => Some(Self::Audio),
            "rs" | "lua" | "rhai" | "cs" | "py" | "js" | "ts" => Some(Self::Script),
            _ => None,
        }
    }
}

/// Cached metadata entry for an asset thumbnail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbnailEntry {
    /// Logical asset path or identifier.
    pub path: String,
    /// Asset category used to draw the vector preview.
    pub kind: ThumbnailKind,
    /// Logical thumbnail width in pixels.
    pub width: u32,
    /// Logical thumbnail height in pixels.
    pub height: u32,
    /// Monotonically increasing access counter used for LRU eviction.
    pub last_used: u64,
    /// Whether this entry is a vector placeholder without a GPU texture.
    pub is_placeholder: bool,
}

/// LRU-capped cache of placeholder asset thumbnail metadata.
#[derive(Debug, Clone)]
pub struct ThumbnailCache {
    entries: HashMap<String, ThumbnailEntry>,
    capacity: usize,
    tick: u64,
}

impl ThumbnailCache {
    /// Default maximum number of cached thumbnail entries.
    pub const DEFAULT_CAPACITY: usize = 256;
    /// Default logical thumbnail dimension (square).
    pub const DEFAULT_SIZE: u32 = 128;

    /// Create a new cache with the given maximum entry capacity.
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::with_capacity(capacity.min(Self::DEFAULT_CAPACITY)),
            capacity,
            tick: 0,
        }
    }

    /// Maximum number of entries retained before LRU eviction occurs.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Number of entries currently stored in the cache.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the cache contains no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns `true` if an entry for `path` exists without updating recency.
    pub fn contains(&self, path: &str) -> bool {
        self.entries.contains_key(path)
    }

    /// Look up an entry by path without updating its LRU timestamp.
    pub fn peek(&self, path: &str) -> Option<&ThumbnailEntry> {
        self.entries.get(path)
    }

    /// Look up an entry by path and mark it as most recently used.
    pub fn get(&mut self, path: &str) -> Option<&ThumbnailEntry> {
        if !self.entries.contains_key(path) {
            return None;
        }
        let now = self.next_tick();
        if let Some(entry) = self.entries.get_mut(path) {
            entry.last_used = now;
            return Some(entry);
        }
        None
    }

    /// Retrieve an existing entry or insert a default placeholder if absent.
    ///
    /// Returns `None` only when `capacity == 0`.
    pub fn get_or_insert(
        &mut self,
        path: impl Into<String>,
        kind: ThumbnailKind,
    ) -> Option<&ThumbnailEntry> {
        if self.capacity == 0 {
            return None;
        }
        let key = path.into();
        if self.entries.contains_key(&key) {
            let now = self.next_tick();
            let entry = self.entries.get_mut(&key)?;
            entry.last_used = now;
            return Some(entry);
        }
        self.insert_placeholder(key, kind, Self::DEFAULT_SIZE, Self::DEFAULT_SIZE)
    }

    /// Insert or update a placeholder metadata entry, evicting the LRU entry
    /// if the cache exceeds its capacity.
    ///
    /// Returns `None` only when `capacity == 0`.
    pub fn insert_placeholder(
        &mut self,
        path: impl Into<String>,
        kind: ThumbnailKind,
        width: u32,
        height: u32,
    ) -> Option<&ThumbnailEntry> {
        if self.capacity == 0 {
            return None;
        }
        let key = path.into();
        let now = self.next_tick();

        if !self.entries.contains_key(&key) {
            while self.entries.len() >= self.capacity {
                self.evict_lru();
            }
        }

        let entry = ThumbnailEntry {
            path: key.clone(),
            kind,
            width,
            height,
            last_used: now,
            is_placeholder: true,
        };
        self.entries.insert(key.clone(), entry);
        self.entries.get(&key)
    }

    /// Remove and return the cached entry for `path`, if present.
    pub fn remove(&mut self, path: &str) -> Option<ThumbnailEntry> {
        self.entries.remove(path)
    }

    /// Invalidate a cached entry by path, returning `true` if it existed.
    pub fn invalidate(&mut self, path: &str) -> bool {
        self.entries.remove(path).is_some()
    }

    /// Evict and return the least recently used entry, if the cache is non-empty.
    pub fn evict_lru(&mut self) -> Option<ThumbnailEntry> {
        let lru_key = self
            .entries
            .iter()
            .min_by_key(|(_, entry)| entry.last_used)
            .map(|(key, _)| key.clone())?;
        self.entries.remove(&lru_key)
    }

    /// Remove all cached thumbnail entries.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.saturating_add(1);
        self.tick
    }
}

impl Default for ThumbnailCache {
    fn default() -> Self {
        Self::new(Self::DEFAULT_CAPACITY)
    }
}

/// Paint a crisp Unreal/Unity-style vector asset thumbnail inside `rect`.
///
/// Adapts gracefully to both small list-view icons and larger content-browser
/// cards. Does nothing when `rect` has zero or negative area.
pub fn draw_asset_thumbnail(painter: &Painter, rect: Rect, kind: ThumbnailKind) {
    if !rect.is_positive() {
        return;
    }

    let min_dim = rect.width().min(rect.height());
    let rounding = CornerRadius::same((min_dim * 0.08).clamp(2.0, 8.0) as u8);
    let accent = kind.accent_color();

    // Card background and subtle border.
    painter.rect_filled(rect, rounding, CARD_BG);
    painter.rect_stroke(
        rect,
        rounding,
        Stroke::new(1.0, CARD_BORDER),
        StrokeKind::Inside,
    );

    // Bottom asset-type accent stripe (Unreal Content Browser style).
    let bar_h = (rect.height() * 0.075).clamp(2.0, 5.0);
    let bar_rect = Rect::from_min_max(
        pos2(rect.left() + 1.0, rect.bottom() - bar_h - 1.0),
        pos2(rect.right() - 1.0, rect.bottom() - 1.0),
    );
    if bar_rect.is_positive() {
        painter.rect_filled(
            bar_rect,
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: rounding.sw,
                se: rounding.se,
            },
            accent,
        );
    }

    // Centered square icon region above the bottom accent bar.
    let usable = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - bar_h));
    let pad = (usable.width().min(usable.height()) * 0.14).max(1.0);
    let side = (usable.width().min(usable.height()) - pad * 2.0).max(0.0);
    if side <= 1.0 {
        return;
    }
    let inner = Rect::from_center_size(usable.center(), vec2(side, side));

    match kind {
        ThumbnailKind::Mesh => draw_mesh_preview(painter, inner, accent),
        ThumbnailKind::Material => draw_material_preview(painter, inner, accent),
        ThumbnailKind::Shader => draw_shader_preview(painter, inner, accent),
        ThumbnailKind::Scene => draw_scene_preview(painter, inner, accent),
        ThumbnailKind::Audio => draw_audio_preview(painter, inner, accent),
        ThumbnailKind::Script => draw_script_preview(painter, inner, accent),
        ThumbnailKind::Folder => draw_folder_preview(painter, inner, accent),
    }
}

fn shade(c: Color32, factor: f32) -> Color32 {
    let scale = |v: u8| ((v as f32 * factor).clamp(0.0, 255.0)) as u8;
    Color32::from_rgba_unmultiplied(scale(c.r()), scale(c.g()), scale(c.b()), c.a())
}

fn tint(c: Color32, amount: f32) -> Color32 {
    let blend = |v: u8| ((v as f32 + (255.0 - v as f32) * amount).clamp(0.0, 255.0)) as u8;
    Color32::from_rgba_unmultiplied(blend(c.r()), blend(c.g()), blend(c.b()), c.a())
}

fn draw_mesh_preview(p: &Painter, r: Rect, accent: Color32) {
    let c = r.center();
    let rad = r.width() * 0.44;
    let dx = rad * 0.866;
    let dy = rad * 0.48;

    let top = pos2(c.x, c.y - rad);
    let upper_right = pos2(c.x + dx, c.y - dy);
    let lower_right = pos2(c.x + dx, c.y + dy);
    let bottom = pos2(c.x, c.y + rad);
    let lower_left = pos2(c.x - dx, c.y + dy);
    let upper_left = pos2(c.x - dx, c.y - dy);

    // Subtle ground shadow beneath the cube.
    let shadow_pts = vec![
        pos2(c.x, c.y + rad * 1.12),
        pos2(c.x + dx * 0.82, c.y + dy * 1.18),
        pos2(c.x, c.y + rad * 0.72),
        pos2(c.x - dx * 0.82, c.y + dy * 1.18),
    ];
    p.add(Shape::convex_polygon(shadow_pts, CARD_SHADOW, Stroke::NONE));

    let edge = Stroke::new((r.width() * 0.025).clamp(0.8, 1.8), tint(accent, 0.55));

    // Top face (brightest).
    p.add(Shape::convex_polygon(
        vec![top, upper_right, c, upper_left],
        tint(accent, 0.30),
        edge,
    ));
    // Left face (medium).
    p.add(Shape::convex_polygon(
        vec![upper_left, c, bottom, lower_left],
        shade(accent, 0.68),
        edge,
    ));
    // Right face (darkest).
    p.add(Shape::convex_polygon(
        vec![c, upper_right, lower_right, bottom],
        shade(accent, 0.44),
        edge,
    ));

    // Subtle vertex dots for a crisp CAD/mesh feel.
    let dot_r = (r.width() * 0.032).clamp(1.0, 2.4);
    let dot_color = Color32::from_rgb(232, 242, 255);
    for pt in [
        top,
        upper_right,
        lower_right,
        bottom,
        lower_left,
        upper_left,
        c,
    ] {
        p.circle_filled(pt, dot_r, dot_color);
    }
}

fn draw_material_preview(p: &Painter, r: Rect, accent: Color32) {
    let c = r.center();
    let rad = r.width() * 0.42;

    // Ground contact shadow.
    let shadow_rect =
        Rect::from_center_size(pos2(c.x, c.y + rad * 0.94), vec2(rad * 1.35, rad * 0.28));
    p.rect_filled(
        shadow_rect,
        CornerRadius::same((shadow_rect.height() * 0.5) as u8),
        CARD_SHADOW,
    );

    // Base sphere (dark rim).
    p.circle_filled(c, rad, shade(accent, 0.32));

    // Layered offset shading discs simulate PBR diffuse falloff.
    let layers = [
        (0.90, -0.04, -0.04, shade(accent, 0.52)),
        (0.76, -0.10, -0.10, shade(accent, 0.78)),
        (0.58, -0.16, -0.16, accent),
        (0.38, -0.22, -0.22, tint(accent, 0.32)),
    ];
    for (scale, ox, oy, color) in layers {
        p.circle_filled(pos2(c.x + rad * ox, c.y + rad * oy), rad * scale, color);
    }

    // Crisp specular highlight.
    p.circle_filled(
        pos2(c.x - rad * 0.31, c.y - rad * 0.31),
        rad * 0.14,
        Color32::from_rgba_unmultiplied(245, 255, 248, 220),
    );

    // Subtle rim outline.
    p.circle_stroke(
        c,
        rad,
        Stroke::new((r.width() * 0.025).clamp(0.8, 1.6), tint(accent, 0.35)),
    );
}

fn draw_shader_preview(p: &Painter, r: Rect, accent: Color32) {
    let c = r.center();
    let rad = r.width() * 0.42;

    let top = pos2(c.x, c.y - rad);
    let right = pos2(c.x + rad * 0.88, c.y);
    let bottom = pos2(c.x, c.y + rad);
    let left = pos2(c.x - rad * 0.88, c.y);
    let mid_left = pos2(c.x - rad * 0.24, c.y - rad * 0.08);
    let mid_right = pos2(c.x + rad * 0.28, c.y + rad * 0.10);

    let outline = Stroke::new((r.width() * 0.024).clamp(0.8, 1.6), tint(accent, 0.50));

    // Faceted prism diamond.
    p.add(Shape::convex_polygon(
        vec![top, right, mid_right, mid_left],
        tint(accent, 0.35),
        Stroke::NONE,
    ));
    p.add(Shape::convex_polygon(
        vec![top, mid_left, left],
        accent,
        Stroke::NONE,
    ));
    p.add(Shape::convex_polygon(
        vec![left, mid_left, bottom],
        shade(accent, 0.56),
        Stroke::NONE,
    ));
    p.add(Shape::convex_polygon(
        vec![mid_left, mid_right, bottom],
        shade(accent, 0.78),
        Stroke::NONE,
    ));
    p.add(Shape::convex_polygon(
        vec![mid_right, right, bottom],
        shade(accent, 0.40),
        Stroke::NONE,
    ));

    // Prism outer border & inner facet ridge.
    p.add(Shape::convex_polygon(
        vec![top, right, bottom, left],
        Color32::TRANSPARENT,
        outline,
    ));
    let ridge = Stroke::new(
        (r.width() * 0.018).clamp(0.7, 1.3),
        Color32::from_rgba_unmultiplied(245, 236, 255, 190),
    );
    p.line_segment([top, mid_left], ridge);
    p.line_segment([mid_left, mid_right], ridge);
    p.line_segment([mid_right, bottom], ridge);

    // Subtle gleam star near upper apex.
    let gleam = pos2(c.x - rad * 0.24, c.y - rad * 0.28);
    let g = rad * 0.16;
    let gs = Stroke::new((r.width() * 0.022).clamp(0.8, 1.5), Color32::WHITE);
    p.line_segment([pos2(gleam.x - g, gleam.y), pos2(gleam.x + g, gleam.y)], gs);
    p.line_segment([pos2(gleam.x, gleam.y - g), pos2(gleam.x, gleam.y + g)], gs);
}

fn draw_scene_preview(p: &Painter, r: Rect, accent: Color32) {
    let sky = Rect::from_min_max(
        pos2(r.left() + r.width() * 0.04, r.top() + r.height() * 0.08),
        pos2(r.right() - r.width() * 0.04, r.bottom() - r.height() * 0.08),
    );
    let sky_round = CornerRadius::same((r.width() * 0.08).clamp(2.0, 6.0) as u8);
    p.rect_filled(sky, sky_round, Color32::from_rgb(36, 48, 68));

    // Sun disc.
    let sun_pos = pos2(
        sky.left() + sky.width() * 0.72,
        sky.top() + sky.height() * 0.28,
    );
    let sun_r = sky.width() * 0.14;
    p.circle_filled(
        sun_pos,
        sun_r * 1.45,
        Color32::from_rgba_unmultiplied(245, 166, 66, 55),
    );
    p.circle_filled(sun_pos, sun_r, tint(accent, 0.45));

    // Far mountain ridge (split into two convex triangles for clean triangulation).
    let far_color = Color32::from_rgb(76, 98, 128);
    p.add(Shape::convex_polygon(
        vec![
            pos2(sky.left(), sky.bottom()),
            pos2(
                sky.left() + sky.width() * 0.34,
                sky.top() + sky.height() * 0.42,
            ),
            pos2(sky.left() + sky.width() * 0.68, sky.bottom()),
        ],
        far_color,
        Stroke::NONE,
    ));
    p.add(Shape::convex_polygon(
        vec![
            pos2(sky.left() + sky.width() * 0.46, sky.bottom()),
            pos2(
                sky.left() + sky.width() * 0.80,
                sky.top() + sky.height() * 0.50,
            ),
            pos2(sky.right(), sky.bottom()),
        ],
        far_color,
        Stroke::NONE,
    ));

    // Near mountain peak.
    let near_mtn = vec![
        pos2(sky.left(), sky.bottom()),
        pos2(
            sky.left() + sky.width() * 0.56,
            sky.top() + sky.height() * 0.48,
        ),
        pos2(sky.right(), sky.bottom()),
    ];
    p.add(Shape::convex_polygon(
        near_mtn,
        shade(accent, 0.68),
        Stroke::NONE,
    ));

    // Frame stroke.
    p.rect_stroke(
        sky,
        sky_round,
        Stroke::new((r.width() * 0.025).clamp(0.8, 1.6), shade(accent, 0.85)),
        StrokeKind::Inside,
    );
}

fn draw_audio_preview(p: &Painter, r: Rect, accent: Color32) {
    let heights = [0.22_f32, 0.46, 0.78, 0.94, 0.62, 0.84, 0.44, 0.24];
    let count = heights.len() as f32;
    let total_w = r.width() * 0.88;
    let step = total_w / count;
    let bar_w = (step * 0.62).max(1.5);
    let start_x = r.center().x - total_w * 0.5 + step * 0.5;
    let cy = r.center().y;

    for (i, h_frac) in heights.iter().enumerate() {
        let bar_h = (r.height() * 0.78 * h_frac).max(2.0);
        let x = start_x + i as f32 * step;
        let bar_rect = Rect::from_center_size(pos2(x, cy), vec2(bar_w, bar_h));
        let col = if *h_frac > 0.75 {
            tint(accent, 0.28)
        } else if *h_frac > 0.45 {
            accent
        } else {
            shade(accent, 0.72)
        };
        p.rect_filled(
            bar_rect,
            CornerRadius::same((bar_w * 0.5).clamp(1.0, 4.0) as u8),
            col,
        );
    }
}

fn draw_script_preview(p: &Painter, r: Rect, accent: Color32) {
    let page = Rect::from_min_max(
        pos2(r.left() + r.width() * 0.14, r.top() + r.height() * 0.06),
        pos2(r.right() - r.width() * 0.14, r.bottom() - r.height() * 0.06),
    );
    let fold = page.width() * 0.28;
    let page_stroke = Stroke::new((r.width() * 0.024).clamp(0.8, 1.5), tint(accent, 0.35));

    // Document body with folded top-right corner.
    let body_pts = vec![
        page.left_top(),
        pos2(page.right() - fold, page.top()),
        pos2(page.right(), page.top() + fold),
        page.right_bottom(),
        page.left_bottom(),
    ];
    p.add(Shape::convex_polygon(
        body_pts,
        Color32::from_rgb(38, 43, 54),
        page_stroke,
    ));

    // Folded corner flap.
    let flap_pts = vec![
        pos2(page.right() - fold, page.top()),
        pos2(page.right() - fold, page.top() + fold),
        pos2(page.right(), page.top() + fold),
    ];
    p.add(Shape::convex_polygon(flap_pts, accent, Stroke::NONE));

    // `< / >` glyph inside the page.
    let code_stroke = Stroke::new((r.width() * 0.042).clamp(1.1, 2.6), tint(accent, 0.32));
    let cy = page.center().y + page.height() * 0.04;
    let gw = page.width() * 0.17;
    let gh = page.height() * 0.14;
    let cx = page.center().x;

    // `<`
    p.line_segment(
        [pos2(cx - gw * 0.85, cy - gh), pos2(cx - gw * 1.55, cy)],
        code_stroke,
    );
    p.line_segment(
        [pos2(cx - gw * 1.55, cy), pos2(cx - gw * 0.85, cy + gh)],
        code_stroke,
    );
    // `/`
    p.line_segment(
        [
            pos2(cx + gw * 0.25, cy - gh * 1.15),
            pos2(cx - gw * 0.25, cy + gh * 1.15),
        ],
        Stroke::new(
            (r.width() * 0.036).clamp(1.0, 2.2),
            Color32::from_rgb(220, 226, 236),
        ),
    );
    // `>`
    p.line_segment(
        [pos2(cx + gw * 0.85, cy - gh), pos2(cx + gw * 1.55, cy)],
        code_stroke,
    );
    p.line_segment(
        [pos2(cx + gw * 1.55, cy), pos2(cx + gw * 0.85, cy + gh)],
        code_stroke,
    );

    // Subtle footer code lines.
    let line_y1 = page.bottom() - page.height() * 0.20;
    let line_y2 = page.bottom() - page.height() * 0.11;
    let line_s = Stroke::new(
        (r.width() * 0.028).clamp(1.0, 1.8),
        Color32::from_rgb(106, 118, 138),
    );
    p.line_segment(
        [
            pos2(page.left() + page.width() * 0.18, line_y1),
            pos2(page.right() - page.width() * 0.18, line_y1),
        ],
        line_s,
    );
    p.line_segment(
        [
            pos2(page.left() + page.width() * 0.18, line_y2),
            pos2(page.right() - page.width() * 0.36, line_y2),
        ],
        line_s,
    );
}

fn draw_folder_preview(p: &Painter, r: Rect, accent: Color32) {
    let left = r.left() + r.width() * 0.06;
    let right = r.right() - r.width() * 0.06;
    let bottom = r.bottom() - r.height() * 0.14;
    let back_top = r.top() + r.height() * 0.16;
    let front_top = r.top() + r.height() * 0.30;
    let tab_right = left + (right - left) * 0.42;
    let tab_slant = (right - left) * 0.08;
    let round = CornerRadius::same((r.width() * 0.06).clamp(1.5, 5.0) as u8);

    // Folder back panel + raised tab (two convex shapes for clean triangulation).
    let back_color = shade(accent, 0.72);
    p.add(Shape::convex_polygon(
        vec![
            pos2(left, back_top),
            pos2(tab_right, back_top),
            pos2(tab_right + tab_slant, front_top),
            pos2(left, front_top),
        ],
        back_color,
        Stroke::NONE,
    ));
    p.rect_filled(
        Rect::from_min_max(pos2(left, front_top), pos2(right, bottom)),
        round,
        back_color,
    );

    // Subtle paper slip peeking out inside the folder.
    let slip = Rect::from_min_max(
        pos2(left + r.width() * 0.08, front_top - r.height() * 0.06),
        pos2(right - r.width() * 0.08, front_top + r.height() * 0.08),
    );
    p.rect_filled(
        slip,
        CornerRadius::same(2),
        Color32::from_rgb(220, 224, 232),
    );

    // Front bevelled folder face.
    let front = Rect::from_min_max(pos2(left, front_top), pos2(right, bottom));
    p.rect_filled(front, round, accent);
    p.line_segment(
        [
            pos2(front.left() + 2.0, front.top() + 1.5),
            pos2(front.right() - 2.0, front.top() + 1.5),
        ],
        Stroke::new((r.width() * 0.025).clamp(0.8, 1.5), tint(accent, 0.38)),
    );
    p.rect_stroke(
        front,
        round,
        Stroke::new((r.width() * 0.02).clamp(0.7, 1.3), shade(accent, 0.56)),
        StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_metadata_and_extensions() {
        for kind in ThumbnailKind::ALL {
            assert!(!kind.label().is_empty());
            assert!(!kind.badge().is_empty());
        }
        assert_eq!(
            ThumbnailKind::from_extension("gltf"),
            Some(ThumbnailKind::Mesh)
        );
        assert_eq!(
            ThumbnailKind::from_extension(".OBJ"),
            Some(ThumbnailKind::Mesh)
        );
        assert_eq!(
            ThumbnailKind::from_extension("mat"),
            Some(ThumbnailKind::Material)
        );
        assert_eq!(
            ThumbnailKind::from_extension("wgsl"),
            Some(ThumbnailKind::Shader)
        );
        assert_eq!(
            ThumbnailKind::from_extension("scene"),
            Some(ThumbnailKind::Scene)
        );
        assert_eq!(
            ThumbnailKind::from_extension("wav"),
            Some(ThumbnailKind::Audio)
        );
        assert_eq!(
            ThumbnailKind::from_extension("rs"),
            Some(ThumbnailKind::Script)
        );
        assert_eq!(ThumbnailKind::from_extension("unknown"), None);
    }

    #[test]
    fn cache_insert_get_and_lru_eviction() {
        let mut cache = ThumbnailCache::new(2);
        assert!(cache.is_empty());
        assert_eq!(cache.capacity(), 2);

        cache.insert_placeholder("a.gltf", ThumbnailKind::Mesh, 128, 128);
        cache.insert_placeholder("b.mat", ThumbnailKind::Material, 64, 64);
        assert_eq!(cache.len(), 2);

        // Touch "a.gltf" so "b.mat" becomes the least recently used entry.
        assert!(cache.get("a.gltf").is_some());
        assert!(cache.peek("a.gltf").unwrap().is_placeholder);

        cache.insert_placeholder("c.wgsl", ThumbnailKind::Shader, 128, 128);
        assert_eq!(cache.len(), 2);
        assert!(cache.contains("a.gltf"));
        assert!(!cache.contains("b.mat"));
        assert!(cache.contains("c.wgsl"));

        // Peeking does not affect LRU order: "a.gltf" is now older than "c.wgsl".
        assert!(cache.peek("a.gltf").is_some());
        let evicted = cache.evict_lru().unwrap();
        assert_eq!(evicted.path, "a.gltf");
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn cache_get_or_insert_remove_and_zero_capacity() {
        let mut cache = ThumbnailCache::new(4);
        let entry = cache
            .get_or_insert("audio/hit.wav", ThumbnailKind::Audio)
            .unwrap();
        assert_eq!(entry.kind, ThumbnailKind::Audio);
        assert_eq!(entry.width, ThumbnailCache::DEFAULT_SIZE);
        let first_tick = entry.last_used;

        let again = cache
            .get_or_insert("audio/hit.wav", ThumbnailKind::Script)
            .unwrap();
        assert_eq!(again.kind, ThumbnailKind::Audio);
        assert!(again.last_used > first_tick);

        assert!(cache.invalidate("audio/hit.wav"));
        assert!(!cache.invalidate("audio/hit.wav"));
        assert!(cache.remove("missing").is_none());

        cache.insert_placeholder("folder", ThumbnailKind::Folder, 32, 32);
        cache.clear();
        assert!(cache.is_empty());

        let mut zero = ThumbnailCache::new(0);
        assert!(zero.get_or_insert("x", ThumbnailKind::Mesh).is_none());
        assert!(zero.is_empty());
    }

    #[test]
    fn draw_asset_thumbnail_emits_shapes_for_all_kinds() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(96.0, 96.0));
        let tiny = Rect::from_min_size(pos2(0.0, 0.0), vec2(4.0, 4.0));
        let empty = Rect::from_min_size(pos2(0.0, 0.0), vec2(0.0, 0.0));

        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.painter();
            for kind in ThumbnailKind::ALL {
                draw_asset_thumbnail(painter, rect, kind);
                draw_asset_thumbnail(painter, tiny, kind);
            }
            draw_asset_thumbnail(painter, empty, ThumbnailKind::Mesh);
        });
        output.textures_delta.clear();

        assert!(!output.shapes.is_empty());
    }
}
