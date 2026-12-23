use super::{Editor, Input, Node, NodeId, PortType, WIDTH, height, inlet, outlet, title};
use rimgui::{Context, DrawFlags, DrawList, FontAtlas, Rect, Vec2, im_col32 as c};

const TEXT: u32 = c(231, 237, 243, 255);
const MUTED: u32 = c(158, 178, 198, 255);
const SCALAR: u32 = c(98, 217, 188, 255);
const RGBA: u32 = c(247, 178, 108, 255);
const SELECTED: u32 = c(114, 181, 255, 255);
const BG: u32 = c(19, 24, 31, 255);

fn tint(kind: Option<PortType>) -> u32 {
    match kind {
        Some(PortType::Scalar) => SCALAR,
        Some(PortType::Rgba) => RGBA,
        None => MUTED,
    }
}

fn swatch(rgba: [f32; 4]) -> u32 {
    let srgb = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        let y = if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (255.0 * y).round() as u8
    };
    c(srgb(rgba[0]), srgb(rgba[1]), srgb(rgba[2]), 255)
}

fn curve(dl: &mut DrawList, start: Vec2, end: Vec2, color: u32) {
    let offset = Vec2::new(((end.x - start.x).abs() * 0.48).clamp(38.0, 180.0), 0.0);
    let points: [Vec2; 25] = std::array::from_fn(|i| {
        let t = i as f32 / 24.0;
        let s = 1.0 - t;
        start * (s * s * s)
            + (start + offset) * (3.0 * s * s * t)
            + (end - offset) * (3.0 * s * t * t)
            + end * (t * t * t)
    });
    dl.add_polyline(&points, color, DrawFlags::NONE, 2.0);
}

fn bar(dl: &mut DrawList, p: Vec2, w: f32, value: f32) {
    dl.add_rect_filled(p, p + Vec2::new(w, 4.0), c(67, 83, 99, 255));
    if value > 0.0 {
        dl.add_rect_filled(p, p + Vec2::new(w * value, 4.0), SCALAR);
    }
}

impl Editor {
    pub(super) fn paint(&self, ctx: &mut Context, bounds: Rect) {
        let mouse = ctx.io.mouse_pos;
        let font = ctx.fonts.clone();
        let dl = ctx.current_draw_list_mut();
        let origin = bounds.min + self.pan;
        dl.push_clip_rect(bounds.min, bounds.max, true);
        dl.add_rect_filled(bounds.min, bounds.max, BG);
        for i in 0..=(bounds.width() / 28.0) as usize {
            let x = bounds.min.x + self.pan.x.rem_euclid(28.0) + i as f32 * 28.0;
            for j in 0..=(bounds.height() / 28.0) as usize {
                let y = bounds.min.y + self.pan.y.rem_euclid(28.0) + j as f32 * 28.0;
                dl.add_rect_filled(
                    Vec2::new(x, y),
                    Vec2::new(x + 2.0, y + 2.0),
                    c(38, 48, 60, 255),
                );
            }
        }
        for (&id, &pos) in &self.positions {
            let node = self.graph.node(id).unwrap();
            for (index, &port) in Input::of(node).iter().enumerate() {
                if let Some(src) = port.source(node) {
                    let start = outlet(origin + self.positions[&src]);
                    let end = inlet(origin + pos, node, index);
                    curve(dl, start, end, tint(self.compiled.output_type(src)));
                }
            }
        }
        for (&id, &pos) in &self.positions {
            if id != self.selected {
                self.card(dl, &font, id, origin + pos);
            }
        }
        self.card(
            dl,
            &font,
            self.selected,
            origin + self.positions[&self.selected],
        );
        if let Some(src) = self.pending_source
            && bounds.contains(mouse)
        {
            curve(
                dl,
                outlet(origin + self.positions[&src]),
                mouse,
                tint(self.compiled.output_type(src)),
            );
        }
        dl.pop_clip_rect();
    }

    fn card(&self, dl: &mut DrawList, font: &FontAtlas, id: NodeId, pos: Vec2) {
        let node = self.graph.node(id).unwrap();
        let end = pos + Vec2::new(WIDTH, height(node));
        let local = |x, y| pos + Vec2::new(x, y);
        let border = if id == self.selected {
            SELECTED
        } else {
            c(68, 85, 102, 255)
        };
        let kind = self.compiled.output_type(id);
        let header = match kind {
            Some(PortType::Scalar) => c(32, 65, 67, 255),
            Some(PortType::Rgba) => c(74, 53, 39, 255),
            None => c(38, 64, 96, 255),
        };
        dl.add_rect_filled_ex(pos, end, c(32, 42, 53, 255), 5.0, DrawFlags::NONE);
        dl.add_rect_filled_ex(pos, local(WIDTH, 26.0), header, 5.0, DrawFlags::NONE);
        dl.add_rect_ex(pos, end, border, 5.0, DrawFlags::NONE, 1.4);
        dl.add_text_with_atlas(
            font,
            local(11.0, 6.0),
            TEXT,
            &format!("{}  #{id}", title(node)),
        );
        if let Some(sample) = self.compiled.samples.get(&id) {
            let (label, color) = match sample.kind {
                PortType::Scalar => ("F32", SCALAR),
                PortType::Rgba => ("RGBA", RGBA),
            };
            dl.add_text_with_atlas(font, local(128.0, 6.0), color, label);
            dl.add_circle_filled(outlet(pos), 6.0, color);
            if sample.kind == PortType::Rgba {
                dl.add_rect_filled_ex(
                    local(90.0, 34.0),
                    local(157.0, 50.0),
                    swatch(sample.value),
                    3.0,
                    DrawFlags::NONE,
                );
                if matches!(node, Node::Color { .. }) {
                    dl.add_text_with_atlas(
                        font,
                        local(11.0, 35.0),
                        MUTED,
                        &format!("A {:.2}", sample.value[3]),
                    );
                }
            } else {
                let x = sample.value[0];
                let value = if x.abs() > 999.0 {
                    format!("{x:.1e}")
                } else {
                    format!("{x:.3}")
                };
                dl.add_text_with_atlas(font, local(89.0, 35.0), TEXT, &value);
            }
        }
        let surface = self.compiled.preview();
        for (index, &port) in Input::of(node).iter().enumerate() {
            let p = inlet(pos, node, index);
            let src = port.source(node);
            let input_type = src
                .and_then(|n| self.compiled.output_type(n))
                .or(port.required_type());
            let color = tint(input_type);
            dl.add_circle_filled(p, 5.5, color);
            if src.is_none() {
                dl.add_circle_filled(p, 3.6, BG);
            }
            let name = match port {
                Input::Ao => "AO".to_owned(),
                _ => format!("{port:?}"),
            };
            dl.add_text_with_atlas(font, p + Vec2::new(13.0, -7.0), TEXT, &name);
            match port {
                Input::Albedo => dl.add_rect_filled_ex(
                    p + Vec2::new(94.0, -8.0),
                    p + Vec2::new(159.0, 8.0),
                    swatch(surface.albedo),
                    3.0,
                    DrawFlags::NONE,
                ),
                Input::Roughness | Input::Metallic | Input::Ao => {
                    let value = match port {
                        Input::Roughness => surface.roughness,
                        Input::Metallic => surface.metallic,
                        _ => surface.ao,
                    };
                    dl.add_text_with_atlas(
                        font,
                        p + Vec2::new(109.0, -7.0),
                        SCALAR,
                        &format!("{value:.3}"),
                    );
                    bar(dl, p + Vec2::new(13.0, 11.0), 146.0, value);
                }
                _ => {}
            }
        }
    }

    pub(super) fn preview_bar(&self, ctx: &mut Context, width: f32) {
        let p = ctx.get_cursor_screen_pos();
        let font = ctx.fonts.clone();
        let dl = ctx.current_draw_list_mut();
        let surface = self.compiled.preview();
        let [r, g, b, a] = surface.albedo;
        let point = |x, y| p + Vec2::new(x, y);
        dl.add_rect_filled_ex(
            p,
            point(width, 70.0),
            c(28, 36, 45, 255),
            4.0,
            DrawFlags::NONE,
        );
        dl.add_rect_filled_ex(
            point(10.0, 9.0),
            point(70.0, 61.0),
            swatch(surface.albedo),
            4.0,
            DrawFlags::NONE,
        );
        dl.add_text_with_atlas(&font, point(83.0, 10.0), MUTED, "LINEAR RGBA");
        dl.add_text_with_atlas(
            &font,
            point(83.0, 33.0),
            TEXT,
            &format!("{r:.2}  {g:.2}  {b:.2}  {a:.2}"),
        );
        if width >= 610.0 {
            let step = (width - 265.0) / 3.0;
            for (i, (name, v)) in [
                ("Roughness", surface.roughness),
                ("Metallic", surface.metallic),
                ("AO", surface.ao),
            ]
            .into_iter()
            .enumerate()
            {
                let x = 265.0 + step * i as f32;
                dl.add_text_with_atlas(&font, point(x, 10.0), MUTED, name);
                dl.add_text_with_atlas(&font, point(x, 29.0), TEXT, &format!("{v:.3}"));
                bar(dl, point(x, 52.0), step - 18.0, v);
            }
        }
        ctx.dummy(Vec2::new(width, 70.0));
    }
}
