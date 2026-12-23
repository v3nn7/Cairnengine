use super::edit::{Channel, Edit, Lane, Track};
use super::{Action, AnimationEditor, Gesture};
use cairn_scene::Timeline;
use rimgui::{ButtonFlags, Context, Key, MouseButton, Vec2, im_col32, invisible_button};

const ROWS: [(Channel, &str, u32); 3] = [
    (Channel::Position, "Position", im_col32(125, 224, 194, 255)),
    (Channel::Rotation, "Rotation", im_col32(167, 189, 255, 255)),
    (Channel::Scale, "Scale", im_col32(241, 190, 124, 255)),
];
const DIM: u32 = im_col32(155, 174, 189, 255);
const WHITE: u32 = im_col32(234, 239, 244, 255);

#[derive(Clone, Copy)]
struct Sheet {
    pos: Vec2,
    row: f32,
    left: f32,
    span: f32,
    duration: f32,
}

impl Sheet {
    fn x(self, time: f32) -> f32 {
        self.left + (time / self.duration).clamp(0., 1.) * self.span
    }

    fn time(self, x: f32) -> f32 {
        ((x - self.left) / self.span).clamp(0., 1.) * self.duration
    }

    fn channel(self, y: f32) -> Option<Channel> {
        let row = ((y - self.pos.y) / self.row) as usize;
        ROWS.get(row.checked_sub(1)?).map(|r| r.0)
    }

    fn hit(self, track: Track<'_>, x: f32) -> Option<f32> {
        let distance = |t: &f32| (self.x(*t) - x).abs();
        track
            .times()
            .filter(|&t| t <= self.duration)
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .filter(|t| distance(t) <= 6.)
    }
}

impl AnimationEditor {
    fn begin_gesture(&mut self, clip: &Timeline, node: u64, sheet: Sheet, mouse: Vec2) {
        self.cancel_edit();
        if let Some(channel) = sheet.channel(mouse.y) {
            self.channel = channel;
            if mouse.x < sheet.left - 6. {
                return;
            }
            let lane = Lane { node, channel };
            if let Some(time) = lane.track(clip).and_then(|t| sheet.hit(t, mouse.x)) {
                self.seek(time, clip.duration, false);
                self.gesture = Some(Gesture::Move {
                    lane,
                    from: time,
                    anchor: mouse.x,
                });
                return;
            }
        } else if mouse.x < sheet.left - 6. {
            return;
        }
        self.seek(sheet.time(mouse.x), clip.duration, true);
        self.gesture = Some(Gesture::Scrub);
    }

    fn drag(&mut self, clip: &Timeline, sheet: Sheet, x: f32, released: bool) -> Action {
        let Some(gesture) = self.gesture else {
            return Action::None;
        };
        if !x.is_finite() || x <= -f32::MAX / 2. {
            self.cancel_edit();
            return Action::None;
        }
        if released {
            self.gesture = None;
        }
        match gesture {
            Gesture::Scrub => self.seek(sheet.time(x), clip.duration, true),
            Gesture::Move { lane, from, anchor } => {
                let dx = x - anchor;
                if dx.abs() < 2. {
                    self.seek(from, clip.duration, false);
                } else {
                    self.seek(sheet.time(sheet.x(from) + dx), clip.duration, true);
                    if released {
                        return self.prepare(clip, Edit::Move(lane, from, self.time));
                    }
                }
            }
        }
        Action::None
    }

    pub(super) fn sheet(&mut self, ctx: &mut Context, clip: &Timeline, node: u64) -> Action {
        let pos = ctx.get_cursor_screen_pos();
        let row = ctx.fonts.font_size + 8.;
        let size = Vec2::new(ctx.get_content_region_avail().x.max(180.), row * 4.);
        let left = pos.x + ctx.calc_text_size("Rotation  000", false).x + 24.;
        let sheet = Sheet {
            pos,
            row,
            left,
            span: (pos.x + size.x - left - 16.).max(1.),
            duration: clip.duration,
        };
        invisible_button(ctx, "##clip_sheet", size, ButtonFlags::NONE);
        let mouse = ctx.io.mouse_pos;
        let button = MouseButton::Left as usize;
        if ctx.is_item_clicked(MouseButton::Left) {
            self.begin_gesture(clip, node, sheet, mouse);
        }
        let mut action = Action::None;
        if self.gesture.is_some() {
            let released = ctx.io.mouse_released[button];
            if ctx.io.is_key_pressed(Key::Escape, false)
                || (!released && (!ctx.io.mouse_down[button] || !ctx.is_item_active()))
            {
                self.cancel_edit();
            } else {
                action = self.drag(clip, sheet, mouse.x, released);
            }
        }
        let display = match &action {
            Action::Commit(next) => next,
            _ => clip,
        };
        self.paint(ctx, display, node, sheet, size);
        action
    }

    fn paint(&self, ctx: &mut Context, clip: &Timeline, node: u64, sheet: Sheet, size: Vec2) {
        let Sheet {
            pos,
            row,
            left,
            span,
            duration,
        } = sheet;
        let max = Vec2::new(pos.x + size.x, pos.y + size.y);
        let idx = ctx.current_window().draw_list_idx;
        let dl = &mut ctx.draw_lists[idx];
        let font = &ctx.fonts;
        dl.push_clip_rect(pos, max, true);
        dl.add_rect_filled(pos, max, im_col32(15, 21, 28, 255));
        dl.add_text_with_atlas(font, Vec2::new(pos.x + 9., pos.y + 4.), DIM, "LOCAL TRS");
        for (i, &(channel, name, color)) in ROWS.iter().enumerate() {
            let y = pos.y + (i + 1) as f32 * row;
            let track = Lane { node, channel }.track(clip);
            if self.channel == channel {
                dl.add_rect_filled(
                    Vec2::new(pos.x, y),
                    Vec2::new(max.x, y + row),
                    im_col32(32, 70, 65, 185),
                );
                dl.add_rect_filled(Vec2::new(pos.x, y), Vec2::new(pos.x + 3., y + row), color);
            }
            dl.add_line(
                Vec2::new(pos.x, y),
                Vec2::new(max.x, y),
                im_col32(45, 59, 71, 255),
                1.,
            );
            dl.add_text_with_atlas(font, Vec2::new(pos.x + 9., y + 4.), color, name);
            let count = track.map_or(0, |t| t.times().count());
            let label = count.to_string();
            dl.add_text_with_atlas(
                font,
                Vec2::new(left - 16. - font.calc_text_size(&label).x, y + 4.),
                DIM,
                &label,
            );
        }
        // Choose a readable 1, 2, 5 series in seconds. The clip end is always reachable,
        // including when its last frame is partial. Bound the grid independently of duration.
        let raw = f64::from(duration) / (f64::from(span) / 82.).clamp(1., 32.);
        let decade = 10_f64.powf(raw.log10().floor());
        let step = [1., 2., 5., 10.]
            .into_iter()
            .map(|n| n * decade)
            .find(|n| *n >= raw)
            .unwrap_or(raw);
        let ticks = (f64::from(duration) / step).floor() as usize;
        for t in (0..=ticks)
            .map(|i| (i as f64 * step) as f32)
            .take_while(|&t| t < duration)
            .chain([duration])
        {
            let x = sheet.x(t);
            if t < duration && left + span - x < 55. {
                continue;
            }
            dl.add_line(
                Vec2::new(x, pos.y + row - 3.),
                Vec2::new(x, max.y),
                im_col32(69, 87, 101, 145),
                1.,
            );
            let label = if duration < 0.001 || duration >= 100000. {
                format!("{t:.2e}s")
            } else if step < 0.01 {
                format!("{t:.4}s")
            } else {
                format!("{t:.2}s")
            };
            let w = font.calc_text_size(&label).x;
            let tx = (x - w * 0.5).max(left - 7.).min(max.x - w - 2.);
            dl.add_text_with_atlas(font, Vec2::new(tx, pos.y + 4.), DIM, &label);
        }
        for (i, &(channel, _, color)) in ROWS.iter().enumerate() {
            let lane = Lane { node, channel };
            let Some(track) = lane.track(clip) else {
                continue;
            };
            let cy = pos.y + (i as f32 + 1.5) * row;
            for key in track.times().filter(|&t| t <= duration) {
                let moving = matches!(self.gesture, Some(Gesture::Move { lane: selected, from, .. }) if lane == selected && from == key);
                let t = if moving { self.time } else { key };
                let selected = self.channel == channel && self.time == t;
                let x = sheet.x(t);
                let r = if selected { 6.5 } else { 4.5 };
                dl.add_convex_poly_filled(
                    &[
                        Vec2::new(x, cy - r),
                        Vec2::new(x + r, cy),
                        Vec2::new(x, cy + r),
                        Vec2::new(x - r, cy),
                    ],
                    if selected { WHITE } else { color },
                );
            }
        }
        let x = sheet.x(self.time);
        let head = im_col32(255, 119, 102, 255);
        dl.add_line(Vec2::new(x, pos.y + row), Vec2::new(x, max.y), head, 1.5);
        dl.add_triangle_filled(
            Vec2::new(x - 5., pos.y + row - 3.),
            Vec2::new(x + 5., pos.y + row - 3.),
            Vec2::new(x, pos.y + row + 4.),
            head,
        );
        dl.pop_clip_rect();
    }
}
