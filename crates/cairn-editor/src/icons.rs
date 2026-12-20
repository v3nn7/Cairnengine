use cairn_scene::FlyCamera;
use egui::{Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

pub fn icon_button(
    ui: &mut Ui,
    size: Vec2,
    active: bool,
    active_bg: Color32,
    idle_bg: Color32,
    tooltip: &str,
    draw: impl FnOnce(&egui::Painter, Rect, Color32),
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let bg = if active {
        active_bg
    } else if resp.hovered() {
        Color32::from_rgb(78, 78, 78)
    } else {
        idle_bg
    };
    let fg = if active {
        Color32::WHITE
    } else if resp.hovered() {
        Color32::from_rgb(240, 240, 240)
    } else {
        Color32::from_rgb(200, 200, 200)
    };

    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, bg);
    painter.rect_stroke(
        rect,
        3.0,
        Stroke::new(
            1.0,
            if active {
                Color32::from_rgb(74, 144, 217)
            } else {
                Color32::from_rgb(32, 32, 32)
            },
        ),
        egui::StrokeKind::Inside,
    );
    draw(painter, rect.shrink(4.0), fg);
    resp.on_hover_text(tooltip)
}

pub fn draw_play(p: &egui::Painter, r: Rect, c: Color32) {
    let pts = vec![
        pos2(r.left() + r.width() * 0.25, r.top() + r.height() * 0.12),
        pos2(r.right() - r.width() * 0.15, r.center().y),
        pos2(r.left() + r.width() * 0.25, r.bottom() - r.height() * 0.12),
    ];
    p.add(Shape::convex_polygon(pts, c, Stroke::NONE));
}

pub fn draw_pause(p: &egui::Painter, r: Rect, c: Color32) {
    let w = (r.width() * 0.24).max(2.0);
    let h = r.height() * 0.72;
    let top = r.center().y - h * 0.5;
    let left_bar = Rect::from_min_size(pos2(r.center().x - w * 1.4, top), vec2(w, h));
    let right_bar = Rect::from_min_size(pos2(r.center().x + w * 0.4, top), vec2(w, h));
    p.rect_filled(left_bar, 1.0, c);
    p.rect_filled(right_bar, 1.0, c);
}

pub fn draw_step(p: &egui::Painter, r: Rect, c: Color32) {
    let pts = vec![
        pos2(r.left() + r.width() * 0.15, r.top() + r.height() * 0.16),
        pos2(r.center().x + r.width() * 0.12, r.center().y),
        pos2(r.left() + r.width() * 0.15, r.bottom() - r.height() * 0.16),
    ];
    p.add(Shape::convex_polygon(pts, c, Stroke::NONE));
    let bar = Rect::from_min_size(
        pos2(r.right() - r.width() * 0.26, r.top() + r.height() * 0.16),
        vec2((r.width() * 0.16).max(2.0), r.height() * 0.68),
    );
    p.rect_filled(bar, 1.0, c);
}

pub fn draw_pan(p: &egui::Painter, r: Rect, c: Color32) {
    let ctr = r.center();
    let rad = r.width().min(r.height()) * 0.36;
    p.circle_stroke(ctr, rad, Stroke::new(1.5, c));
    p.circle_filled(ctr, 1.8, c);
}

pub fn draw_move(p: &egui::Painter, r: Rect, c: Color32) {
    let ctr = r.center();
    let len = r.width().min(r.height()) * 0.44;
    let s = Stroke::new(1.5, c);
    p.line_segment([pos2(ctr.x - len, ctr.y), pos2(ctr.x + len, ctr.y)], s);
    p.line_segment([pos2(ctr.x, ctr.y - len), pos2(ctr.x, ctr.y + len)], s);
    let a = 3.0;
    p.line_segment(
        [pos2(ctr.x + len, ctr.y), pos2(ctr.x + len - a, ctr.y - a)],
        s,
    );
    p.line_segment(
        [pos2(ctr.x + len, ctr.y), pos2(ctr.x + len - a, ctr.y + a)],
        s,
    );
    p.line_segment(
        [pos2(ctr.x - len, ctr.y), pos2(ctr.x - len + a, ctr.y - a)],
        s,
    );
    p.line_segment(
        [pos2(ctr.x - len, ctr.y), pos2(ctr.x - len + a, ctr.y + a)],
        s,
    );
    p.line_segment(
        [pos2(ctr.x, ctr.y - len), pos2(ctr.x - a, ctr.y - len + a)],
        s,
    );
    p.line_segment(
        [pos2(ctr.x, ctr.y - len), pos2(ctr.x + a, ctr.y - len + a)],
        s,
    );
    p.line_segment(
        [pos2(ctr.x, ctr.y + len), pos2(ctr.x - a, ctr.y + len - a)],
        s,
    );
    p.line_segment(
        [pos2(ctr.x, ctr.y + len), pos2(ctr.x + a, ctr.y + len - a)],
        s,
    );
}

pub fn draw_rotate(p: &egui::Painter, r: Rect, c: Color32) {
    let ctr = r.center();
    let rad = r.width().min(r.height()) * 0.38;
    let segs = 16;
    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let t = -0.3 + (i as f32 / segs as f32) * std::f32::consts::TAU * 0.78;
        pts.push(pos2(ctr.x + t.cos() * rad, ctr.y + t.sin() * rad));
    }
    p.add(Shape::line(pts, Stroke::new(1.6, c)));
}

pub fn draw_scale(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.5, c);
    let outer = r.shrink(r.width() * 0.14);
    p.rect_stroke(outer, 1.5, s, egui::StrokeKind::Middle);
    let corner = Rect::from_min_size(outer.right_top() - vec2(4.0, 1.0), vec2(5.0, 5.0));
    p.rect_filled(corner, 1.0, c);
}

pub fn draw_cube_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let cx = r.center().x;
    let cy = r.center().y;
    let rx = r.width() * 0.42;
    let ry = r.height() * 0.24;
    let h = r.height() * 0.42;
    let top = pos2(cx, cy - h * 0.65);
    let mid = pos2(cx, cy - h * 0.1);
    let left = pos2(cx - rx, cy - h * 0.65 + ry);
    let right = pos2(cx + rx, cy - h * 0.65 + ry);
    let b_left = pos2(cx - rx, cy + h * 0.45);
    let b_right = pos2(cx + rx, cy + h * 0.45);
    let bottom = pos2(cx, cy + h * 0.45 + ry);

    let s = Stroke::new(1.2, c);
    p.add(Shape::closed_line(
        vec![top, right, bottom, b_left, left],
        s,
    ));
    p.line_segment([left, mid], s);
    p.line_segment([right, mid], s);
    p.line_segment([mid, bottom], s);
    let _ = b_right;
    p.line_segment([right, b_right], s);
    p.line_segment([b_right, bottom], s);
}

pub fn draw_plane_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let cx = r.center().x;
    let cy = r.center().y;
    let rx = r.width() * 0.46;
    let ry = r.height() * 0.28;
    let pts = vec![
        pos2(cx, cy - ry),
        pos2(cx + rx, cy),
        pos2(cx, cy + ry),
        pos2(cx - rx, cy),
    ];
    p.add(Shape::closed_line(pts, Stroke::new(1.2, c)));
}

pub fn draw_eye_icon(p: &egui::Painter, r: Rect, visible: bool) {
    let c = if visible {
        Color32::from_rgb(175, 185, 198)
    } else {
        Color32::from_rgb(95, 95, 95)
    };
    let ctr = r.center();
    let rx = r.width() * 0.42;
    let ry = r.height() * 0.28;
    p.line_segment(
        [pos2(ctr.x - rx, ctr.y), pos2(ctr.x, ctr.y - ry)],
        Stroke::new(1.2, c),
    );
    p.line_segment(
        [pos2(ctr.x, ctr.y - ry), pos2(ctr.x + rx, ctr.y)],
        Stroke::new(1.2, c),
    );
    p.line_segment(
        [pos2(ctr.x + rx, ctr.y), pos2(ctr.x, ctr.y + ry)],
        Stroke::new(1.2, c),
    );
    p.line_segment(
        [pos2(ctr.x, ctr.y + ry), pos2(ctr.x - rx, ctr.y)],
        Stroke::new(1.2, c),
    );
    if visible {
        p.circle_filled(ctr, 2.2, c);
    } else {
        p.line_segment([r.left_bottom(), r.right_top()], Stroke::new(1.2, c));
    }
}

pub fn draw_folder_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let body = Rect::from_min_max(
        pos2(r.left(), r.top() + r.height() * 0.22),
        pos2(r.right(), r.bottom() - r.height() * 0.08),
    );
    let tab = Rect::from_min_max(
        pos2(r.left(), r.top() + r.height() * 0.10),
        pos2(r.left() + r.width() * 0.44, r.top() + r.height() * 0.28),
    );
    p.rect_filled(tab, 2.0, c.gamma_multiply(0.85));
    p.rect_filled(body, 2.5, c);
}

pub fn draw_material_sphere(p: &egui::Painter, r: Rect, c: Color32) {
    let ctr = r.center();
    let rad = r.width().min(r.height()) * 0.42;
    p.circle_filled(ctr, rad, c.gamma_multiply(0.65));
    p.circle_filled(ctr - vec2(rad * 0.25, rad * 0.25), rad * 0.35, c);
    p.circle_stroke(ctr, rad, Stroke::new(1.0, Color32::from_rgb(20, 20, 20)));
}

pub fn draw_shader_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let ctr = r.center();
    let rad = r.width().min(r.height()) * 0.42;
    let pts = vec![
        pos2(ctr.x, ctr.y - rad),
        pos2(ctr.x + rad, ctr.y),
        pos2(ctr.x, ctr.y + rad),
        pos2(ctr.x - rad, ctr.y),
    ];
    p.add(Shape::convex_polygon(
        pts,
        c.gamma_multiply(0.85),
        Stroke::new(1.2, c),
    ));
}

/// Draws a live Unity-style 3D axis orientation gizmo in the top-right corner of the 3D Viewport.
pub fn draw_orientation_gizmo(p: &egui::Painter, viewport_rect: Rect, camera: &FlyCamera) {
    let center: Pos2 = pos2(viewport_rect.right() - 48.0, viewport_rect.top() + 48.0);
    let radius = 26.0;

    // Subtle translucent dark backing disc
    p.circle_filled(
        center,
        36.0,
        Color32::from_rgba_unmultiplied(24, 26, 30, 175),
    );
    p.circle_stroke(
        center,
        36.0,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(90, 96, 110, 120)),
    );

    let view = camera.view_matrix();
    let mut axes = [
        (glam::Vec3::X, Color32::from_rgb(232, 82, 82), "X"),
        (glam::Vec3::Y, Color32::from_rgb(104, 204, 108), "Y"),
        (glam::Vec3::Z, Color32::from_rgb(76, 152, 238), "Z"),
    ]
    .map(|(dir, color, label)| {
        let v = view.transform_vector3(dir);
        (v, color, label)
    });

    // Painter's algorithm: back-to-front by view-space Z
    axes.sort_by(|a, b| {
        a.0.z
            .partial_cmp(&b.0.z)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    for (v, color, label) in axes {
        let tip = pos2(center.x + v.x * radius, center.y - v.y * radius);
        p.line_segment([center, tip], Stroke::new(2.0, color));
        p.circle_filled(tip, 6.5, color);
        p.text(
            tip,
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(9.5),
            Color32::from_rgb(18, 18, 20),
        );
    }

    // Center pivot cube
    let pivot = Rect::from_center_size(center, vec2(8.0, 8.0));
    p.rect_filled(pivot, 1.5, Color32::from_rgb(195, 200, 210));
}

/// Projects an oriented unit box transformed by `world_matrix` into the 3D Viewport as a wireframe.
pub fn draw_box_wireframe(
    p: &egui::Painter,
    viewport_rect: Rect,
    camera: &FlyCamera,
    world_matrix: glam::Mat4,
    color: Color32,
    width: f32,
) {
    let aspect = (viewport_rect.width() / viewport_rect.height().max(1.0)).max(0.01);
    let mvp = camera.view_projection_matrix(aspect) * world_matrix;

    let local_corners = [
        glam::Vec3::new(-0.5, -0.5, -0.5),
        glam::Vec3::new(0.5, -0.5, -0.5),
        glam::Vec3::new(0.5, 0.5, -0.5),
        glam::Vec3::new(-0.5, 0.5, -0.5),
        glam::Vec3::new(-0.5, -0.5, 0.5),
        glam::Vec3::new(0.5, -0.5, 0.5),
        glam::Vec3::new(0.5, 0.5, 0.5),
        glam::Vec3::new(-0.5, 0.5, 0.5),
    ];

    let mut screen_pts = [None; 8];
    for (i, c) in local_corners.iter().enumerate() {
        let clip = mvp * glam::Vec4::new(c.x, c.y, c.z, 1.0);
        if clip.w > 0.001 {
            let ndc = clip.truncate() / clip.w;
            let u = ndc.x * 0.5 + 0.5;
            let v = 0.5 - ndc.y * 0.5;
            screen_pts[i] = Some(pos2(
                viewport_rect.left() + u * viewport_rect.width(),
                viewport_rect.top() + v * viewport_rect.height(),
            ));
        }
    }

    let edges = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];

    let clipped = p.with_clip_rect(viewport_rect);
    let stroke = Stroke::new(width, color);
    for (a, b) in edges {
        if let (Some(pa), Some(pb)) = (screen_pts[a], screen_pts[b]) {
            clipped.line_segment([pa, pb], stroke);
        }
    }
}

/// Projects the selected entity's oriented bounding box into the 3D Viewport as a selection wireframe.
pub fn draw_selection_wireframe(
    p: &egui::Painter,
    viewport_rect: Rect,
    camera: &FlyCamera,
    world_matrix: glam::Mat4,
) {
    draw_box_wireframe(
        p,
        viewport_rect,
        camera,
        world_matrix,
        Color32::from_rgb(240, 158, 66),
        1.5,
    );
}

/// Draws a compact sun/bulb gizmo icon at a Light entity's world position.
pub fn draw_light_gizmo(
    p: &egui::Painter,
    viewport_rect: Rect,
    camera: &FlyCamera,
    world_pos: glam::Vec3,
    light_color: [f32; 3],
    selected: bool,
) {
    let aspect = (viewport_rect.width() / viewport_rect.height().max(1.0)).max(0.01);
    let mvp = camera.view_projection_matrix(aspect);
    let Some(pt) = project_world_point(mvp, world_pos, viewport_rect) else {
        return;
    };
    let clipped = p.with_clip_rect(viewport_rect);
    let c = Color32::from_rgb(
        (light_color[0].clamp(0.0, 1.0) * 255.0) as u8,
        (light_color[1].clamp(0.0, 1.0) * 255.0) as u8,
        (light_color[2].clamp(0.0, 1.0) * 255.0) as u8,
    );
    let r = if selected { 8.0 } else { 6.0 };
    clipped.circle_filled(pt, r * 0.55, c);
    clipped.circle_stroke(pt, r, Stroke::new(1.3, c));
    for i in 0..8 {
        let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
        let d = egui::vec2(ang.cos(), ang.sin());
        clipped.line_segment(
            [pt + d * (r + 2.0), pt + d * (r + 5.0)],
            Stroke::new(1.1, c),
        );
    }
}

/// Draws a compact camera badge icon at a Camera entity's world position.
pub fn draw_camera_gizmo(
    p: &egui::Painter,
    viewport_rect: Rect,
    camera: &FlyCamera,
    world_pos: glam::Vec3,
    selected: bool,
) {
    let aspect = (viewport_rect.width() / viewport_rect.height().max(1.0)).max(0.01);
    let mvp = camera.view_projection_matrix(aspect);
    let Some(pt) = project_world_point(mvp, world_pos, viewport_rect) else {
        return;
    };
    let clipped = p.with_clip_rect(viewport_rect);
    let c = if selected {
        Color32::from_rgb(130, 235, 195)
    } else {
        Color32::from_rgb(120, 200, 175)
    };
    let body = Rect::from_center_size(pt, egui::vec2(14.0, 10.0));
    clipped.rect_stroke(body, 2.0, Stroke::new(1.3, c), egui::StrokeKind::Inside);
    clipped.line_segment(
        [body.right_center(), pt + egui::vec2(12.0, -5.0)],
        Stroke::new(1.2, c),
    );
    clipped.line_segment(
        [body.right_center(), pt + egui::vec2(12.0, 5.0)],
        Stroke::new(1.2, c),
    );
    clipped.line_segment(
        [pt + egui::vec2(12.0, -5.0), pt + egui::vec2(12.0, 5.0)],
        Stroke::new(1.2, c),
    );
}

/// Returns `true` if `pointer_pos` lies within a clickable radius of a projected 3D gizmo icon.
pub fn hit_test_gizmo_icon(
    viewport_rect: Rect,
    camera: &FlyCamera,
    world_pos: glam::Vec3,
    pointer_pos: Pos2,
    radius_px: f32,
) -> Option<f32> {
    let aspect = (viewport_rect.width() / viewport_rect.height().max(1.0)).max(0.01);
    let mvp = camera.view_projection_matrix(aspect);
    let pt = project_world_point(mvp, world_pos, viewport_rect)?;
    let dist = pt.distance(pointer_pos);
    (dist <= radius_px).then_some(dist)
}

/// Draws a 3D perspective camera frustum wireframe in Scene View when a Camera entity is selected.
pub fn draw_camera_frustum(
    p: &egui::Painter,
    viewport_rect: Rect,
    camera: &FlyCamera,
    world_pos: glam::Vec3,
    rotation_deg: glam::Vec3,
    fov_deg: f32,
) {
    let aspect = (viewport_rect.width() / viewport_rect.height().max(1.0)).max(0.01);
    let mvp = camera.view_projection_matrix(aspect);
    let clipped = p.with_clip_rect(viewport_rect);

    let yaw = rotation_deg.y.to_radians();
    let pitch = rotation_deg.x.to_radians();
    let fwd = glam::Vec3::new(
        yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    )
    .normalize_or_zero();
    let right = fwd.cross(glam::Vec3::Y).normalize_or_zero();
    let up = right.cross(fwd).normalize_or_zero();

    let depth = 3.2_f32;
    let half_h = (fov_deg.clamp(15.0, 120.0).to_radians() * 0.5).tan() * depth;
    let half_w = half_h * 1.6;
    let far_c = world_pos + fwd * depth;

    let corners = [
        far_c - right * half_w + up * half_h,
        far_c + right * half_w + up * half_h,
        far_c + right * half_w - up * half_h,
        far_c - right * half_w - up * half_h,
    ];
    let stroke = Stroke::new(1.25, Color32::from_rgba_unmultiplied(130, 235, 195, 200));

    if let Some(apex) = project_world_point(mvp, world_pos, viewport_rect) {
        let proj: Vec<Option<Pos2>> = corners
            .iter()
            .map(|c| project_world_point(mvp, *c, viewport_rect))
            .collect();
        for c in proj.iter().flatten() {
            clipped.line_segment([apex, *c], stroke);
        }
        for i in 0..4 {
            if let (Some(a), Some(b)) = (proj[i], proj[(i + 1) % 4]) {
                clipped.line_segment([a, b], stroke);
            }
        }
    }
}

/// Draws 3 orthogonal range circles in Scene View for a selected Point/Spot Light entity.
pub fn draw_light_range_wireframe(
    p: &egui::Painter,
    viewport_rect: Rect,
    camera: &FlyCamera,
    world_pos: glam::Vec3,
    range: f32,
    light_color: [f32; 3],
) {
    let r = range.max(0.1);
    let aspect = (viewport_rect.width() / viewport_rect.height().max(1.0)).max(0.01);
    let mvp = camera.view_projection_matrix(aspect);
    let clipped = p.with_clip_rect(viewport_rect);
    let col = Color32::from_rgba_unmultiplied(
        (light_color[0].clamp(0.0, 1.0) * 255.0) as u8,
        (light_color[1].clamp(0.0, 1.0) * 255.0) as u8,
        (light_color[2].clamp(0.0, 1.0) * 255.0) as u8,
        145,
    );
    let stroke = Stroke::new(1.1, col);
    const SEGMENTS: usize = 32;

    for axis in 0..3 {
        let mut prev: Option<Pos2> = None;
        for i in 0..=SEGMENTS {
            let a = (i as f32 / SEGMENTS as f32) * std::f32::consts::TAU;
            let (ca, sa) = (a.cos() * r, a.sin() * r);
            let pt = match axis {
                0 => world_pos + glam::Vec3::new(0.0, ca, sa),
                1 => world_pos + glam::Vec3::new(ca, 0.0, sa),
                _ => world_pos + glam::Vec3::new(ca, sa, 0.0),
            };
            let proj = project_world_point(mvp, pt, viewport_rect);
            if let (Some(a_pt), Some(b_pt)) = (prev, proj) {
                clipped.line_segment([a_pt, b_pt], stroke);
            }
            prev = proj;
        }
    }
}

/// Draws parallel sun-ray direction arrows in Scene View for a selected Directional Light.
pub fn draw_directional_light_rays(
    p: &egui::Painter,
    viewport_rect: Rect,
    camera: &FlyCamera,
    world_pos: glam::Vec3,
    sun_dir: glam::Vec3,
    light_color: [f32; 3],
) {
    let dir = sun_dir.normalize_or_zero();
    if dir.length_squared() < 1e-4 {
        return;
    }
    let up_ref = if dir.y.abs() > 0.9 {
        glam::Vec3::X
    } else {
        glam::Vec3::Y
    };
    let right = dir.cross(up_ref).normalize_or_zero();
    let up = right.cross(dir).normalize_or_zero();

    let aspect = (viewport_rect.width() / viewport_rect.height().max(1.0)).max(0.01);
    let mvp = camera.view_projection_matrix(aspect);
    let clipped = p.with_clip_rect(viewport_rect);
    let col = Color32::from_rgba_unmultiplied(
        (light_color[0].clamp(0.0, 1.0) * 255.0) as u8,
        (light_color[1].clamp(0.0, 1.0) * 255.0) as u8,
        (light_color[2].clamp(0.0, 1.0) * 255.0) as u8,
        215,
    );
    let stroke = Stroke::new(1.3, col);

    for (ox, oy) in [
        (0.0_f32, 0.0_f32),
        (0.35, 0.0),
        (-0.35, 0.0),
        (0.0, 0.35),
        (0.0, -0.35),
    ] {
        let start = world_pos + right * ox + up * oy;
        let end = start + dir * 2.2;
        if let (Some(a), Some(b)) = (
            project_world_point(mvp, start, viewport_rect),
            project_world_point(mvp, end, viewport_rect),
        ) {
            clipped.line_segment([a, b], stroke);
            let seg = b - a;
            let len = seg.length();
            if len > 6.0 {
                let d = seg / len;
                let n = egui::vec2(-d.y, d.x);
                clipped.line_segment([b, b - d * 6.0 + n * 3.0], stroke);
                clipped.line_segment([b, b - d * 6.0 - n * 3.0], stroke);
            }
        }
    }
}

fn project_world_point(mvp: glam::Mat4, world: glam::Vec3, viewport_rect: Rect) -> Option<Pos2> {
    let clip = mvp * glam::Vec4::new(world.x, world.y, world.z, 1.0);
    if clip.w <= 0.001 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    let u = ndc.x * 0.5 + 0.5;
    let v = 0.5 - ndc.y * 0.5;
    Some(pos2(
        viewport_rect.left() + u * viewport_rect.width(),
        viewport_rect.top() + v * viewport_rect.height(),
    ))
}

/// Draws a 3D Move Gizmo (X/Y/Z axis arrows) at `entity_pos` and returns the 3 screen-space segments.
pub fn draw_move_gizmo(
    p: &egui::Painter,
    viewport_rect: Rect,
    camera: &FlyCamera,
    entity_pos: glam::Vec3,
    active_or_hovered: Option<usize>,
) -> Option<[(Pos2, Pos2); 3]> {
    let aspect = (viewport_rect.width() / viewport_rect.height().max(1.0)).max(0.01);
    let vp = camera.view_projection_matrix(aspect);
    let origin_2d = project_world_point(vp, entity_pos, viewport_rect)?;

    let gizmo_len = (camera.position.distance(entity_pos) * 0.17).clamp(0.7, 3.0);
    let axes = [
        (glam::Vec3::X, Color32::from_rgb(232, 82, 82)),
        (glam::Vec3::Y, Color32::from_rgb(104, 204, 108)),
        (glam::Vec3::Z, Color32::from_rgb(76, 152, 238)),
    ];

    let clipped = p.with_clip_rect(viewport_rect);
    let mut segments = [(origin_2d, origin_2d); 3];

    for (i, (dir, base_col)) in axes.iter().enumerate() {
        let Some(tip_2d) = project_world_point(vp, entity_pos + *dir * gizmo_len, viewport_rect)
        else {
            continue;
        };
        segments[i] = (origin_2d, tip_2d);

        let is_hot = active_or_hovered == Some(i);
        let col = if is_hot {
            Color32::from_rgb(255, 224, 102)
        } else {
            *base_col
        };
        let width = if is_hot { 3.5 } else { 2.5 };

        clipped.line_segment(
            [origin_2d, tip_2d],
            Stroke::new(
                width + 2.0,
                Color32::from_rgba_unmultiplied(12, 14, 18, 175),
            ),
        );
        clipped.line_segment([origin_2d, tip_2d], Stroke::new(width, col));

        let delta = tip_2d - origin_2d;
        let len = delta.length();
        if len > 4.0 {
            let fwd = delta / len;
            let perp = vec2(-fwd.y, fwd.x);
            let head = vec![
                tip_2d + fwd * 4.0,
                tip_2d - fwd * 7.0 + perp * 4.5,
                tip_2d - fwd * 7.0 - perp * 4.5,
            ];
            clipped.add(Shape::convex_polygon(head, col, Stroke::NONE));
        }
    }

    clipped.circle_filled(origin_2d, 4.0, Color32::WHITE);
    Some(segments)
}

/// Draws a 3D Scale Gizmo (X/Y/Z axis lines with cube end-caps) at `entity_pos`.
pub fn draw_scale_gizmo(
    p: &egui::Painter,
    viewport_rect: Rect,
    camera: &FlyCamera,
    entity_pos: glam::Vec3,
    active_or_hovered: Option<usize>,
) -> Option<[(Pos2, Pos2); 3]> {
    let aspect = (viewport_rect.width() / viewport_rect.height().max(1.0)).max(0.01);
    let vp = camera.view_projection_matrix(aspect);
    let origin_2d = project_world_point(vp, entity_pos, viewport_rect)?;

    let gizmo_len = (camera.position.distance(entity_pos) * 0.17).clamp(0.7, 3.0);
    let axes = [
        (glam::Vec3::X, Color32::from_rgb(232, 82, 82)),
        (glam::Vec3::Y, Color32::from_rgb(104, 204, 108)),
        (glam::Vec3::Z, Color32::from_rgb(76, 152, 238)),
    ];

    let clipped = p.with_clip_rect(viewport_rect);
    let mut segments = [(origin_2d, origin_2d); 3];

    for (i, (dir, base_col)) in axes.iter().enumerate() {
        let Some(tip_2d) = project_world_point(vp, entity_pos + *dir * gizmo_len, viewport_rect)
        else {
            continue;
        };
        segments[i] = (origin_2d, tip_2d);

        let is_hot = active_or_hovered == Some(i);
        let col = if is_hot {
            Color32::from_rgb(255, 224, 102)
        } else {
            *base_col
        };
        let width = if is_hot { 3.5 } else { 2.5 };

        clipped.line_segment(
            [origin_2d, tip_2d],
            Stroke::new(
                width + 2.0,
                Color32::from_rgba_unmultiplied(12, 14, 18, 175),
            ),
        );
        clipped.line_segment([origin_2d, tip_2d], Stroke::new(width, col));
        let cap = Rect::from_center_size(tip_2d, vec2(9.0, 9.0));
        clipped.rect_filled(cap, 1.0, col);
    }

    let center_cube = Rect::from_center_size(origin_2d, vec2(8.0, 8.0));
    clipped.rect_filled(center_cube, 1.0, Color32::WHITE);
    Some(segments)
}

/// Draws a 3D Rotate Gizmo (3 orthogonal X/Y/Z rings) at `entity_pos` and returns projected ring polylines.
pub fn draw_rotate_gizmo(
    p: &egui::Painter,
    viewport_rect: Rect,
    camera: &FlyCamera,
    entity_pos: glam::Vec3,
    active_or_hovered: Option<usize>,
) -> Option<[Vec<Pos2>; 3]> {
    let aspect = (viewport_rect.width() / viewport_rect.height().max(1.0)).max(0.01);
    let vp = camera.view_projection_matrix(aspect);
    let _origin_2d = project_world_point(vp, entity_pos, viewport_rect)?;

    let radius = (camera.position.distance(entity_pos) * 0.15).clamp(0.6, 2.6);
    let colors = [
        Color32::from_rgb(232, 82, 82),
        Color32::from_rgb(104, 204, 108),
        Color32::from_rgb(76, 152, 238),
    ];

    let clipped = p.with_clip_rect(viewport_rect);
    let mut rings: [Vec<Pos2>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    let segs = 36usize;

    for axis in 0..3 {
        let mut pts = Vec::with_capacity(segs + 1);
        for s in 0..=segs {
            let a = (s as f32 / segs as f32) * std::f32::consts::TAU;
            let (c, sn) = (a.cos() * radius, a.sin() * radius);
            let local = match axis {
                0 => glam::Vec3::new(0.0, c, sn),
                1 => glam::Vec3::new(c, 0.0, sn),
                _ => glam::Vec3::new(c, sn, 0.0),
            };
            if let Some(pt) = project_world_point(vp, entity_pos + local, viewport_rect) {
                pts.push(pt);
            }
        }
        let is_hot = active_or_hovered == Some(axis);
        let col = if is_hot {
            Color32::from_rgb(255, 224, 102)
        } else {
            colors[axis]
        };
        let width = if is_hot { 3.0 } else { 2.0 };
        if pts.len() >= 2 {
            clipped.add(Shape::line(pts.clone(), Stroke::new(width, col)));
        }
        rings[axis] = pts;
    }

    Some(rings)
}

pub fn hit_test_rotate_ring(pointer: Pos2, rings: &[Vec<Pos2>; 3]) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    for (axis, pts) in rings.iter().enumerate() {
        for win in pts.windows(2) {
            let (a, b) = (win[0], win[1]);
            let ab = b - a;
            let len_sq = ab.length_sq();
            if len_sq < 0.5 {
                continue;
            }
            let t = ((pointer - a).dot(ab) / len_sq).clamp(0.0, 1.0);
            let dist = pointer.distance(a + ab * t);
            if dist < 9.0 && best.is_none_or(|(bd, _)| dist < bd) {
                best = Some((dist, axis));
            }
        }
    }
    best.map(|(_, axis)| axis)
}

pub fn hit_test_gizmo_axis(pointer: Pos2, segments: &[(Pos2, Pos2); 3]) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    for (i, &(a, b)) in segments.iter().enumerate() {
        let ab = b - a;
        let len_sq = ab.length_sq();
        if len_sq < 4.0 {
            continue;
        }
        let t = ((pointer - a).dot(ab) / len_sq).clamp(0.15, 1.1);
        let closest = a + ab * t;
        let dist = pointer.distance(closest);
        if dist < 11.0 && best.is_none_or(|(bd, _)| dist < bd) {
            best = Some((dist, i));
        }
    }
    best.map(|(_, i)| i)
}

#[cfg(test)]
mod tests {
    use super::{hit_test_gizmo_axis, hit_test_gizmo_icon, project_world_point};
    use cairn_scene::FlyCamera;
    use egui::{Rect, pos2, vec2};

    #[test]
    fn hit_test_gizmo_icon_handles_hit_miss_and_behind_camera() {
        let vp = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let cam = FlyCamera::default();
        let target = cam.position + cam.forward() * 5.0;
        let aspect = vp.width() / vp.height();
        let projected =
            project_world_point(cam.view_projection_matrix(aspect), target, vp).unwrap();

        let hit = hit_test_gizmo_icon(vp, &cam, target, projected, 18.0);
        assert!(hit.is_some() && hit.unwrap() < 0.01);

        let near_hit = hit_test_gizmo_icon(vp, &cam, target, projected + vec2(10.0, 0.0), 18.0);
        assert!(near_hit.is_some());

        let miss = hit_test_gizmo_icon(vp, &cam, target, projected + vec2(40.0, 0.0), 18.0);
        assert!(miss.is_none());

        let behind = cam.position - cam.forward() * 5.0;
        assert!(hit_test_gizmo_icon(vp, &cam, behind, projected, 100.0).is_none());
    }

    #[test]
    fn hit_test_gizmo_axis_picks_closest_segment() {
        let segs = [
            (pos2(100.0, 100.0), pos2(200.0, 100.0)),
            (pos2(100.0, 100.0), pos2(100.0, 0.0)),
            (pos2(100.0, 100.0), pos2(40.0, 160.0)),
        ];
        assert_eq!(hit_test_gizmo_axis(pos2(150.0, 103.0), &segs), Some(0));
        assert_eq!(hit_test_gizmo_axis(pos2(98.0, 40.0), &segs), Some(1));
        assert_eq!(hit_test_gizmo_axis(pos2(300.0, 300.0), &segs), None);
    }
}
