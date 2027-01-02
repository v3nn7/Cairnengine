//! Everything the user sees of the assistant: the chat, the card with the steps of a model, the
//! present task in the corner and the glowing frame around the object in the scene.
use super::{Assistant, Mark, Message, Program, Who, Work, frame, meshy, models};
use crate::TEX_ID_VIEWPORT;
use cairn_render::SceneRenderer;
use cairn_rimgui::{dot, palette, round_fill, round_line};
use cairn_scene::{FlyCamera, Scene};
use glam::{Mat4, Vec3};
use rimgui::{
    ButtonFlags, Col, Cond, Context, DrawFlags, DrawList, FontAtlas, InputTextFlags, Rect,
    StyleVar, Vec2, Vec4, WindowFlags, button_ex, im_col32 as rgba, input_text_hint_ex,
    invisible_button,
};
use std::time::Duration;

const WHITE: u32 = palette::BRIGHT;
const QUIET: u32 = rgba(170, 170, 170, 255);
const FAINT: u32 = rgba(122, 122, 122, 255);
const TEAL: u32 = rgba(94, 220, 196, 255);
const RED: u32 = rgba(255, 138, 128, 255);
const CARD: u32 = rgba(56, 56, 56, 246);
const EDGE: u32 = palette::DARK;
const TRACK: u32 = rgba(36, 36, 36, 255);
const ROUND: f32 = 5.0;

const CARD_SIZE: Vec2 = Vec2 { x: 356.0, y: 258.0 };
const TASK_SIZE: Vec2 = Vec2 { x: 306.0, y: 148.0 };
const MARGIN: f32 = 14.0;
/// How long the frame around a finished object takes to fade.
const AFTERGLOW: f32 = 2.5;

fn at(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

fn faded(color: u32, alpha: f32) -> u32 {
    let a = (color >> 24) as f32 * alpha.clamp(0.0, 1.0);
    (color & 0x00ff_ffff) | (a as u32) << 24
}

/// Breaks text at spaces so that each line fits, and long words where they must.
fn wrap(font: &FontAtlas, text: &str, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.trim_end().split('\n') {
        let mut line = String::new();
        for word in paragraph.split_inclusive(' ') {
            let longer = format!("{line}{word}");
            if font.calc_text_size(longer.trim_end()).x <= width {
                line = longer;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            for letter in word.chars() {
                line.push(letter);
                if font.calc_text_size(&line).x > width && line.chars().count() > 1 {
                    line.pop();
                    lines.push(std::mem::replace(&mut line, letter.into()));
                }
            }
        }
        lines.push(line);
    }
    lines
}

/// Text that ends in dots if it does not fit.
fn short(font: &FontAtlas, text: &str, width: f32) -> String {
    if font.calc_text_size(text).x <= width {
        return text.to_owned();
    }
    let mut out = text.to_owned();
    while out.pop().is_some() {
        if font.calc_text_size(&out).x + font.calc_text_size("...").x <= width {
            break;
        }
    }
    out.trim_end().to_owned() + "..."
}

fn clock(time: Duration) -> String {
    let s = time.as_secs();
    if s < 60 {
        format!("{s}s")
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Markdown marks that the font cannot show as such.
fn plain(text: &str) -> String {
    text.replace("**", "").replace('`', "")
}

fn bar(dl: &mut DrawList, from: Vec2, width: f32, height: f32, done: f32, alpha: f32) {
    let to = |w: f32| at(from.x + w, from.y + height);
    let round = height * 0.5;
    round_fill(dl, from, to(width), faded(TRACK, alpha), round);
    let w = (width * done.clamp(0.0, 1.0)).max(height);
    round_fill(dl, from, to(w), faded(TEAL, alpha), round);
}

/// A light that runs along a bar whose end is not known.
fn running(dl: &mut DrawList, from: Vec2, width: f32, height: f32, time: f32) {
    let to = at(from.x + width, from.y + height);
    round_fill(dl, from, to, TRACK, height * 0.5);
    let size = width * 0.28;
    let x = from.x + (width + size) * (time * 0.55).fract() - size;
    let (a, b) = (x.max(from.x), (x + size).min(to.x));
    if b > a + height {
        round_fill(dl, at(a, from.y), at(b, to.y), TEAL, height * 0.5);
    }
}

fn pill(ctx: &mut Context, label: &str, size: Vec2, fill: Vec4, text: Vec4) -> bool {
    ctx.push_style_color(Col::Button, fill);
    ctx.push_style_color(Col::Text, text);
    ctx.push_style_var_float(StyleVar::FrameRounding, 3.0);
    let clicked = button_ex(ctx, label, size);
    ctx.pop_style_var(1);
    ctx.pop_style_color(2);
    clicked
}

const SOLID: Vec4 = Vec4 {
    x: 0.2,
    y: 0.44,
    z: 0.66,
    w: 1.0,
};
const INK: Vec4 = Vec4 {
    x: 1.0,
    y: 1.0,
    z: 1.0,
    w: 1.0,
};
const SOFT: Vec4 = Vec4 {
    x: 0.345,
    y: 0.345,
    z: 0.345,
    w: 1.0,
};
const LIT: Vec4 = Vec4 {
    x: 0.275,
    y: 0.376,
    z: 0.486,
    w: 1.0,
};
const LIGHT: Vec4 = Vec4 {
    x: 0.93,
    y: 0.93,
    z: 0.93,
    w: 1.0,
};
const DIM: Vec4 = Vec4 {
    x: 0.72,
    y: 0.72,
    z: 0.72,
    w: 1.0,
};

/// What the cards and the frame show besides the assistant itself.
pub struct View<'a> {
    pub scene: &'a Scene,
    pub renderer: &'a SceneRenderer,
    pub camera: &'a FlyCamera,
    pub small: &'a FontAtlas,
    pub area: Rect,
}

impl Assistant {
    /// The chat that fills the rest of the present window.
    pub fn chat(&mut self, ctx: &mut Context, small: &FontAtlas) {
        self.programs(ctx, small);
        self.model(ctx, small);
        self.conversation(ctx, small);
        self.composer(ctx, small);
    }

    fn programs(&mut self, ctx: &mut Context, small: &FontAtlas) {
        let found = self.installed.get_or_insert_with(|| {
            Program::ALL
                .into_iter()
                .filter(|p| p.find().is_some())
                .collect()
        });
        if !found.contains(&self.choice.program)
            && let Some(first) = found.first()
        {
            self.choice.program = *first;
        }
        let (found, busy) = (found.clone(), self.busy());
        let width = ctx.get_content_region_avail().x;
        let normal = std::mem::replace(&mut ctx.fonts, small.clone());
        let each = ((width - 2.0 * 4.0) / 3.0).floor();
        for (i, program) in Program::ALL.into_iter().enumerate() {
            if i > 0 {
                ctx.same_line_ex(0.0, 4.0);
            }
            let there = found.contains(&program);
            let on = self.choice.program == program && there;
            ctx.begin_disabled(busy || !there);
            let (fill, text) = if on { (LIT, LIGHT) } else { (SOFT, DIM) };
            if pill(ctx, program.label(), at(each, 26.0), fill, text) {
                self.choice.program = program;
                self.remember();
            }
            ctx.end_disabled();
        }
        ctx.fonts = normal;
        ctx.spacing();
    }

    /// The list of models of the present program.
    fn model(&mut self, ctx: &mut Context, small: &FontAtlas) {
        let program = self.choice.program;
        if self
            .installed
            .as_ref()
            .is_none_or(|i| !i.contains(&program))
        {
            return;
        }
        if let Some((of, answer)) = &self.asking
            && let Ok(list) = answer.try_recv()
        {
            self.models.insert(*of, list);
            self.asking = None;
        }
        if self.asking.is_none() && !self.models.contains_key(&program) {
            self.asking = Some((program, models::list(program)));
        }
        let known = self.models.get(&program).cloned().unwrap_or_default();
        let now = self.choice.model().map(str::to_owned);
        let shown = match &now {
            Some(id) => known
                .iter()
                .find(|m| m.id == *id)
                .map_or(id.clone(), |m| m.name.clone()),
            None => "Default".into(),
        };
        let normal = std::mem::replace(&mut ctx.fonts, small.clone());
        ctx.begin_disabled(self.busy());
        let mut chosen = None;
        if cairn_rimgui::begin_combo(ctx, "Model", &shown) {
            if rimgui::selectable(ctx, "Default", now.is_none()) {
                chosen = Some(None);
            }
            for m in &known {
                let on = now.as_ref() == Some(&m.id);
                if rimgui::selectable(ctx, &format!("{}##{}", m.name, m.id), on) {
                    chosen = Some(Some(m.id.clone()));
                }
            }
            if self.asking.is_some() {
                rimgui::text_disabled(ctx, "Asking for more...");
            }
            rimgui::end_combo(ctx);
        }
        ctx.end_disabled();
        ctx.fonts = normal;
        ctx.spacing();
        if let Some(id) = chosen {
            self.choice.set_model(id);
            self.remember();
        }
    }

    fn remember(&mut self) {
        if let Err(e) = self.choice.save() {
            self.say(
                Who::Problem,
                format!("The choice could not be saved: {e:#}"),
            );
        }
    }

    fn conversation(&mut self, ctx: &mut Context, small: &FontAtlas) {
        let avail = ctx.get_content_region_avail();
        ctx.push_style_color(Col::ChildBg, Vec4::new(0.0, 0.0, 0.0, 0.0));
        ctx.begin_child("##assistant_messages", at(0.0, (avail.y - 82.0).max(60.0)));
        let width = ctx.get_content_region_avail().x - 6.0;
        if self.messages.is_empty() {
            self.welcome(ctx, small, width);
        }
        for message in &self.messages {
            bubble(ctx, small, message, width);
        }
        if self.busy() {
            let p = ctx.get_cursor_screen_pos();
            let time = self.started.map_or(Duration::ZERO, |s| s.elapsed());
            let text = format!("{}  {}", self.title(), clock(time));
            let text = short(small, &text, width - 22.0);
            let beat = (time.as_secs_f32() * 4.0).sin() * 0.35 + 0.65;
            let dl = ctx.current_draw_list_mut();
            dot(dl, at(p.x + 7.0, p.y + 9.0), 3.5, faded(TEAL, beat));
            dl.add_text_with_atlas(small, at(p.x + 18.0, p.y + 2.0), QUIET, &text);
            ctx.dummy(at(width, 22.0));
        }
        if std::mem::take(&mut self.scroll) {
            // The height of the newest line counts from the next frame on.
            self.settle = 2;
        }
        if self.settle > 0 {
            self.settle -= 1;
            rimgui::port::scroll_api::set_scroll_here_y_ex(ctx, 1.0);
        }
        ctx.end_child();
        ctx.pop_style_color(1);
    }

    fn welcome(&mut self, ctx: &mut Context, small: &FontAtlas, width: f32) {
        let p = ctx.get_cursor_screen_pos();
        let font = ctx.fonts.clone();
        let none = self.installed.as_ref().is_some_and(Vec::is_empty);
        let (title, text) = if none {
            (
                "No assistant found",
                "Install Claude Code, Codex or OpenCode and sign in there. The editor runs it in the background.",
            )
        } else {
            (
                "What shall we build?",
                "Describe a model or a change. You see every step in the scene, and one undo takes it back.",
            )
        };
        let lines = wrap(small, text, width - 8.0);
        let dl = ctx.current_draw_list_mut();
        dl.add_text_with_atlas(&font, at(p.x + 2.0, p.y + 10.0), WHITE, title);
        for (i, line) in lines.iter().enumerate() {
            let y = p.y + 36.0 + i as f32 * 18.0;
            dl.add_text_with_atlas(small, at(p.x + 2.0, y), QUIET, line);
        }
        ctx.dummy(at(width, 48.0 + lines.len() as f32 * 18.0));
        if none {
            return;
        }
        let normal = std::mem::replace(&mut ctx.fonts, small.clone());
        for idea in [
            "Build a small post office",
            "Put street lamps along the view",
            "Make it a snowy evening",
        ] {
            let size = at(small.calc_text_size(idea).x + 26.0, 27.0);
            if pill(ctx, idea, size, SOFT, LIGHT) {
                self.ask(idea);
            }
        }
        ctx.fonts = normal;
    }

    fn composer(&mut self, ctx: &mut Context, small: &FontAtlas) {
        let busy = self.busy();
        let none = self.installed.as_ref().is_some_and(Vec::is_empty);
        ctx.begin_disabled(busy || none);
        ctx.push_style_var_float(StyleVar::FrameRounding, 3.0);
        ctx.push_style_var_vec2(StyleVar::FramePadding, at(12.0, 9.0));
        ctx.set_next_item_width(-1.0);
        let hint = if busy {
            "Working..."
        } else {
            "Ask for a model or a change"
        };
        let flags = InputTextFlags::ENTER_RETURNS_TRUE;
        let mut send =
            input_text_hint_ex(ctx, "##assistant_input", hint, &mut self.input, 4000, flags);
        ctx.pop_style_var(2);
        ctx.end_disabled();

        let normal = std::mem::replace(&mut ctx.fonts, small.clone());
        cairn_rimgui::toggle(ctx, "Follow AI", &mut self.follow.0);
        if ctx.is_item_hovered(rimgui::HoveredFlags::NONE) {
            rimgui::set_tooltip(ctx, "Turn the view to what the assistant is making.");
        }
        let width = ctx.get_content_region_avail().x;
        let left = ctx.get_cursor_pos().x;
        if !busy && !self.messages.is_empty() {
            ctx.same_line_ex(0.0, 10.0);
            if pill(ctx, "New chat", at(74.0, 26.0), SOFT, LIGHT) {
                self.messages.clear();
                self.session = None;
            }
        }
        ctx.same_line_ex(0.0, 0.0);
        let y = ctx.get_cursor_pos().y;
        ctx.set_cursor_pos(at(left + width - 74.0, y));
        if busy {
            if pill(ctx, "Stop##assistant", at(74.0, 26.0), SOFT, LIGHT) {
                self.stop = true;
            }
        } else {
            let empty = self.input.trim().is_empty();
            ctx.begin_disabled(empty || none);
            send |= pill(ctx, "Send", at(74.0, 26.0), SOLID, INK);
            ctx.end_disabled();
            if send && !empty && !none {
                let text = std::mem::take(&mut self.input);
                self.ask(text.trim());
            }
        }
        ctx.fonts = normal;
    }
}

fn bubble(ctx: &mut Context, small: &FontAtlas, message: &Message, width: f32) {
    let p = ctx.get_cursor_screen_pos();
    const LINE: f32 = 18.0;
    let own = message.who == Who::User;
    let room = if own {
        width * 0.86 - 24.0
    } else {
        width - 4.0
    };
    let lines = wrap(small, &plain(&message.text), room);
    let high = lines.len() as f32 * LINE;
    let color = match message.who {
        Who::User | Who::Assistant => WHITE,
        Who::Note => FAINT,
        Who::Problem => RED,
    };
    let dl = ctx.current_draw_list_mut();
    let x = if own {
        let wide = lines
            .iter()
            .map(|l| small.calc_text_size(l.trim_end()).x)
            .fold(0.0, f32::max);
        let from = at(p.x + width - wide - 24.0, p.y);
        let to = at(p.x + width, p.y + high + 14.0);
        round_fill(dl, from, to, rgba(70, 96, 124, 255), ROUND);
        from.x + 12.0
    } else {
        p.x + 2.0
    };
    let top = p.y + if own { 7.0 } else { 2.0 };
    for (i, line) in lines.iter().enumerate() {
        dl.add_text_with_atlas(small, at(x, top + i as f32 * LINE), color, line);
    }
    ctx.dummy(at(width, high + if own { 20.0 } else { 10.0 }));
}

/// Opens a borderless card. Close it with `ctx.end()` in any case.
fn floating(ctx: &mut Context, name: &str, area: Rect) -> bool {
    ctx.set_next_window_pos(area.min, Cond::ALWAYS);
    ctx.set_next_window_size(area.max - area.min, Cond::ALWAYS);
    ctx.push_style_color(Col::WindowBg, Vec4::new(0.0, 0.0, 0.0, 0.0));
    ctx.push_style_var_float(StyleVar::WindowBorderSize, 0.0);
    ctx.push_style_var_vec2(StyleVar::WindowPadding, Vec2::ZERO);
    let flags = WindowFlags::NO_TITLE_BAR
        | WindowFlags::NO_RESIZE
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_SCROLLBAR
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_FOCUS_ON_APPEARING;
    let open = ctx.begin_ex(name, None, flags);
    ctx.pop_style_var(2);
    ctx.pop_style_color(1);
    let dl = ctx.current_draw_list_mut();
    round_fill(dl, area.min, area.max, CARD, ROUND);
    round_line(dl, area.min, area.max, EDGE, ROUND, 1.0);
    open
}

fn cross(ctx: &mut Context, id: &str, center: Vec2) -> bool {
    ctx.set_cursor_screen_pos(at(center.x - 11.0, center.y - 11.0));
    let clicked = invisible_button(ctx, id, at(22.0, 22.0), ButtonFlags::NONE);
    let color = if ctx.is_item_hovered(rimgui::HoveredFlags::NONE) {
        WHITE
    } else {
        QUIET
    };
    let dl = ctx.current_draw_list_mut();
    for s in [1.0, -1.0] {
        dl.add_line(
            at(center.x - 4.5, center.y - 4.5 * s),
            at(center.x + 4.5, center.y + 4.5 * s),
            color,
            1.5,
        );
    }
    clicked
}

impl Assistant {
    /// Both cards over the scene.
    pub fn cards(&mut self, ctx: &mut Context, view: &View) {
        self.covers.clear();
        let (from, to) = (view.area.min, view.area.max);
        let size = to - from;
        let high = size.y > CARD_SIZE.y + 110.0;
        if high && size.x > CARD_SIZE.x + 2.0 * MARGIN && self.card.is_some() {
            let low = at(from.x + MARGIN, to.y - 46.0);
            let area = Rect::new(
                at(low.x, low.y - CARD_SIZE.y),
                at(low.x + CARD_SIZE.x, low.y),
            );
            self.steps(ctx, view, area);
            self.covers.push(area);
        }
        let both = size.x > CARD_SIZE.x + TASK_SIZE.x + 3.0 * MARGIN || self.card.is_none();
        if high && both && !self.hidden && (self.busy() || !self.log.is_empty()) {
            let to = at(to.x - MARGIN, to.y - MARGIN);
            let area = Rect::new(to - TASK_SIZE, to);
            self.task(ctx, view.small, area);
            self.covers.push(area);
        }
    }

    fn steps(&mut self, ctx: &mut Context, view: &View, area: Rect) {
        let Some(card) = &self.card else { return };
        let small = view.small;
        let open = floating(ctx, "##assistant_card", area);
        if !open {
            ctx.end();
            return;
        }
        let p = area.min;
        let font = ctx.fonts.clone();
        let verb = if card.finished.is_some() {
            "Made"
        } else {
            "Making"
        };
        let title = short(
            &font,
            &format!("{verb}: {}", card.name.replace('_', " ")),
            CARD_SIZE.x - 62.0,
        );
        let dl = ctx.current_draw_list_mut();
        dl.add_text_with_atlas(&font, at(p.x + 16.0, p.y + 13.0), WHITE, &title);

        // The picture is the object as it stands in the scene.
        let picture = Rect::from_coords(p.x + 16.0, p.y + 44.0, p.x + 126.0, p.y + 154.0);
        round_fill(dl, picture.min, picture.max, rgba(36, 36, 36, 255), 3.0);
        let shown = card.id.and_then(|id| crop(view, id));
        if let Some((uv0, uv1)) = shown {
            ctx.set_cursor_screen_pos(at(picture.min.x + 1.0, picture.min.y + 1.0));
            rimgui::engine::image_widgets::image_ex(
                ctx,
                TEX_ID_VIEWPORT,
                at(108.0, 108.0),
                uv0,
                uv1,
                u32::MAX,
                0,
            );
        }
        let dl = ctx.current_draw_list_mut();
        round_line(dl, picture.min, picture.max, EDGE, 3.0, 1.5);

        let x = p.x + 144.0;
        for (i, (name, mark)) in card.steps.iter().enumerate() {
            let y = p.y + 44.0 + i as f32 * 20.5;
            let middle = at(x + 6.0, y + 8.5);
            let color = match mark {
                Mark::Active => WHITE,
                Mark::Done => rgba(200, 200, 200, 255),
                Mark::Waiting | Mark::Skipped => FAINT,
            };
            match mark {
                Mark::Waiting => dl.add_circle_ex(middle, 4.0, FAINT, 18, 1.4),
                Mark::Skipped => {
                    dl.add_line(at(x + 2.0, middle.y), at(x + 10.0, middle.y), FAINT, 1.5)
                }
                Mark::Done => {
                    let tick = [
                        at(x + 1.5, y + 9.0),
                        at(x + 4.8, y + 12.4),
                        at(x + 11.0, y + 5.0),
                    ];
                    dl.add_polyline(&tick, TEAL, DrawFlags::NONE, 1.8);
                }
                Mark::Active => {
                    dl.add_line(at(x, middle.y), at(x + 10.0, middle.y), TEAL, 1.8);
                    let head = [
                        at(x + 6.5, middle.y - 4.0),
                        at(x + 11.0, middle.y),
                        at(x + 6.5, middle.y + 4.0),
                    ];
                    dl.add_polyline(&head, TEAL, DrawFlags::NONE, 1.8);
                }
            }
            dl.add_text_with_atlas(small, at(x + 20.0, y + 1.0), color, name);
            if *mark == Mark::Active {
                // A second pass a fraction of a pixel aside reads as bold.
                dl.add_text_with_atlas(small, at(x + 20.4, y + 1.0), color, name);
            }
        }
        let low = p.y + CARD_SIZE.y;
        bar(
            dl,
            at(p.x + 16.0, low - 56.0),
            CARD_SIZE.x - 32.0,
            3.0,
            card.done,
            1.0,
        );
        let detail = short(small, &card.detail, CARD_SIZE.x - 130.0);
        dl.add_text_with_atlas(small, at(p.x + 16.0, low - 32.0), QUIET, &detail);

        let (price, over) = (card.price, card.finished.is_some());
        let normal = std::mem::replace(&mut ctx.fonts, small.clone());
        if price.is_some() {
            ctx.set_cursor_screen_pos(at(p.x + CARD_SIZE.x - 176.0, low - 38.0));
            if pill(ctx, "Cancel##meshy", at(70.0, 26.0), SOFT, LIGHT) {
                self.consent = Some(false);
            }
            ctx.same_line_ex(0.0, 6.0);
            if pill(ctx, "Generate##meshy", at(84.0, 26.0), SOLID, INK) {
                self.consent = Some(true);
            }
        } else if !over {
            ctx.set_cursor_screen_pos(at(p.x + CARD_SIZE.x - 90.0, low - 38.0));
            if pill(ctx, "    Stop##card", at(74.0, 26.0), SOFT, LIGHT) {
                self.stop = true;
            }
            let q = at(p.x + CARD_SIZE.x - 73.0, low - 29.0);
            let dl = ctx.current_draw_list_mut();
            round_fill(dl, q, at(q.x + 8.0, q.y + 8.0), WHITE, 1.5);
        }
        ctx.fonts = normal;
        if over && cross(ctx, "##close_card", at(area.max.x - 22.0, p.y + 21.0)) {
            self.card = None;
        }
        ctx.end();
    }

    fn task(&mut self, ctx: &mut Context, small: &FontAtlas, area: Rect) {
        if floating(ctx, "##assistant_task", area) {
            let (p, busy) = (area.min, self.busy());
            let font = ctx.fonts.clone();
            let title = short(&font, &self.title().replace('_', " "), TASK_SIZE.x - 54.0);
            let time = self
                .started
                .filter(|_| busy)
                .map_or(self.took, |s| s.elapsed());
            let word = if busy { "Working..." } else { "Finished" };
            let dl = ctx.current_draw_list_mut();
            dl.add_text_with_atlas(&font, at(p.x + 16.0, p.y + 12.0), WHITE, &title);
            let line = format!("{word} · {}", clock(time));
            dl.add_text_with_atlas(small, at(p.x + 16.0, p.y + 35.0), QUIET, &line);
            let track = at(p.x + 16.0, p.y + 60.0);
            match self.card.as_ref().filter(|_| self.build.is_some()) {
                Some(card) => bar(dl, track, TASK_SIZE.x - 32.0, 4.0, card.done, 1.0),
                None if busy => running(dl, track, TASK_SIZE.x - 32.0, 4.0, time.as_secs_f32()),
                None => bar(dl, track, TASK_SIZE.x - 32.0, 4.0, 1.0, 1.0),
            }
            let last = self.log.len().saturating_sub(3);
            for (i, entry) in self.log[last..].iter().enumerate() {
                let y = p.y + 78.0 + i as f32 * 19.0;
                let (s, color) = (entry.at.as_secs(), if entry.failed { RED } else { QUIET });
                let stamp = format!("{:02}:{:02}", s / 60, s % 60);
                dl.add_text_with_atlas(small, at(p.x + 16.0, y), FAINT, &stamp);
                let text = short(small, &entry.text, TASK_SIZE.x - 78.0);
                dl.add_text_with_atlas(small, at(p.x + 60.0, y), color, &text);
            }
            if cross(ctx, "##close_task", at(area.max.x - 21.0, p.y + 20.0)) {
                self.hidden = true;
            }
        }
        ctx.end();
    }
}

/// Part of the scene picture that shows an object, as texture coordinates.
fn crop(view: &View, id: u64) -> Option<(Vec2, Vec2)> {
    let size = view.area.max - view.area.min;
    let (center, radius) = frame(view.scene, view.renderer, id).ok()?;
    let clip = view.camera.view_projection_matrix(size.x / size.y) * center.extend(1.0);
    if clip.w <= radius * 0.3 {
        return None;
    }
    let middle = at(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
    let high = (radius * 1.02 / clip.w / (view.camera.fov_y_radians * 0.5).tan()).min(1.0) * 0.5;
    let wide = (high * size.y / size.x).min(0.5);
    // The middle moves inward so that the picture never leaves the texture.
    let middle = at(
        middle.x.clamp(wide, 1.0 - wide),
        middle.y.clamp(high, 1.0 - high),
    );
    Some((
        at(middle.x - wide, middle.y - high),
        at(middle.x + wide, middle.y + high),
    ))
}

/// Draws the frame, the glowing walls and the label around the object that is being made.
pub fn outline(
    a: &Assistant,
    ctx: &mut Context,
    view: &View,
    project: &dyn Fn(Vec3) -> Option<Vec2>,
) {
    let Some(card) = &a.card else { return };
    let alpha = card
        .finished
        .map_or(1.0, |t| 1.0 - t.elapsed().as_secs_f32() / AFTERGLOW);
    if alpha <= 0.0 {
        return;
    }
    let (scene, small, area) = (view.scene, view.small, view.area);
    let object = card
        .id
        .and_then(|id| scene.entities.iter().find(|e| e.id == id));
    let bounds = object
        .and_then(|e| e.mesh_path.as_deref())
        .and_then(|p| view.renderer.model_bounds(p));
    let (matrix, lo, hi) = match (object, bounds, &a.build) {
        (Some(e), Some((lo, hi)), _) => (scene.world_matrix(e.id), lo, hi),
        // An ordered piece has its place before it has a shape.
        (_, _, Some(build)) => {
            let Work::Meshy(job) = &build.work else {
                return;
            };
            let half = job.size() * 0.5;
            (
                Mat4::from_translation(build.position),
                Vec3::new(-half.x, 0.0, -half.z),
                Vec3::new(half.x, job.size().y, half.z),
            )
        }
        _ => return,
    };
    let gap = ((hi - lo).max_element() * 0.035).clamp(0.02, 0.6);
    let (lo, hi) = (lo - Vec3::new(gap, 0.0, gap), hi + Vec3::new(gap, gap, gap));
    let corner = |i: usize, up: f32| {
        let (x, z) = [(lo.x, lo.z), (hi.x, lo.z), (hi.x, hi.z), (lo.x, hi.z)][i % 4];
        project(matrix.transform_point3(Vec3::new(x, lo.y + (hi.y - lo.y) * up, z)))
    };
    let seconds = a.started.map_or(0.0, |s| s.elapsed().as_secs_f32());
    let breath = 0.85 + 0.15 * (seconds * 2.6).sin();
    let blue = |k: f32| faded(rgba(74, 132, 255, 255), k * alpha);
    let teal = |k: f32| faded(rgba(70, 225, 205, 255), k * alpha);
    let dl = ctx.current_draw_list_mut();
    let quad = |dl: &mut DrawList, c: [Option<Vec2>; 4], color: u32| {
        if let [Some(a), Some(b), Some(c), Some(d)] = c {
            dl.add_triangle_filled(a, b, c, color);
            dl.add_triangle_filled(a, c, d, color);
        }
    };
    quad(dl, std::array::from_fn(|i| corner(i, 0.0)), teal(0.16));
    const SLICES: usize = 10;
    for side in 0..4 {
        for s in 0..SLICES {
            let (from, to) = (s as f32 / SLICES as f32, (s + 1) as f32 / SLICES as f32);
            let fade = (1.0 - (from + to) * 0.5).powi(2);
            let wall = [
                corner(side, from),
                corner(side + 1, from),
                corner(side + 1, to),
                corner(side, to),
            ];
            quad(dl, wall, blue(0.30 * fade * breath));
        }
        for (from, to, color, thick) in [
            (corner(side, 0.0), corner(side + 1, 0.0), teal(0.95), 2.2),
            (corner(side, 0.0), corner(side, 1.0), blue(0.45), 1.2),
            (corner(side, 1.0), corner(side + 1, 1.0), blue(0.45), 1.2),
        ] {
            if let (Some(from), Some(to)) = (from, to) {
                dl.add_line(from, to, color, thick);
            }
        }
    }
    let top: Vec<Vec2> = (0..4).filter_map(|i| corner(i, 1.0)).collect();
    if top.len() < 4 {
        return;
    }
    let middle = top.iter().map(|p| p.x).sum::<f32>() * 0.25;
    let peak = top.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    let text = format!("{} · {}", card.name.replace('_', " "), card.step());
    let wide = small.calc_text_size(&text).x + 42.0;
    // The toolbar and the corners of the view stay free.
    let x = (middle - wide * 0.5).clamp(
        area.min.x + 8.0,
        (area.max.x - wide - 8.0).max(area.min.x + 8.0),
    );
    let y = (peak - 48.0).clamp(area.min.y + 56.0, area.max.y - 50.0);
    let (from, to) = (at(x, y), at(x + wide, y + 28.0));
    round_fill(dl, from, to, faded(CARD, alpha), ROUND);
    round_line(dl, from, to, faded(EDGE, alpha), ROUND, 1.0);
    dot(dl, at(x + 15.0, y + 14.0), 3.6, teal(breath));
    dl.add_text_with_atlas(small, at(x + 27.0, y + 6.0), faded(WHITE, alpha), &text);
    bar(
        dl,
        at(x + 14.0, y + 33.0),
        wide - 28.0,
        3.0,
        card.done,
        alpha,
    );
}

/// The page of the settings with the key for modular models.
pub fn settings(a: &mut Assistant, ctx: &mut Context) {
    rimgui::text_wrapped(
        ctx,
        "The assistant runs Claude Code, Codex or OpenCode from this computer, with the account you are signed in to there. It can only reach the open scene.",
    );
    rimgui::separator(ctx);
    rimgui::text(ctx, "Meshy: modular models");
    rimgui::text_wrapped(
        ctx,
        "With a key from meshy.ai the assistant can generate kit pieces such as walls, corners, floors and stairs that fit a grid. Each piece uses 30 credits, and you confirm each one.",
    );
    let page = &mut a.settings;
    let saved = *page.saved.get_or_insert_with(|| meshy::key().is_some());
    rimgui::text_disabled(
        ctx,
        if saved {
            "A key is set."
        } else {
            "No key is set."
        },
    );
    if rimgui::button(ctx, "Paste key from clipboard") {
        let pasted = crate::clipboard::read().unwrap_or_default();
        page.note = match meshy::save_key(&pasted) {
            Ok(()) => "Key saved for this user of this computer. Checking it...".into(),
            Err(e) => format!("{e:#} Copy the key at meshy.ai first."),
        };
        page.saved = None;
        if page.note.starts_with("Key saved") {
            page.check = Some(meshy::balance());
        }
    }
    if saved {
        ctx.same_line();
        if rimgui::button(ctx, "Check credits") {
            page.note = "Asking Meshy...".into();
            page.check = Some(meshy::balance());
        }
        ctx.same_line();
        if rimgui::button(ctx, "Remove key") {
            page.note = match meshy::forget_key() {
                Ok(()) => "Key removed.".into(),
                Err(e) => format!("The key could not be removed: {e}"),
            };
            page.saved = None;
        }
    }
    if let Some(answer) = page.check.as_ref().and_then(|c| c.try_recv().ok()) {
        page.check = None;
        page.note = match answer {
            Ok(credits) => format!("The key works. {credits} credits are left."),
            Err(e) => format!("{e:#}"),
        };
    }
    rimgui::text_wrapped(ctx, &page.note);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font() -> FontAtlas {
        let mut atlas = FontAtlas::new();
        let bytes = include_bytes!("../../../../assets/Inter-Medium.ttf");
        rimgui_ttf::rasterize_ttf_bytes(&mut atlas, 1, bytes, 16.0).unwrap();
        atlas
    }

    #[test]
    fn text_keeps_its_words_and_fits() {
        let font = font();
        let text = "Zbuduj małą pocztę z czerwonym dachem\n\nhttps://a-very-long-word-without-any-space-at-all.example";
        let lines = wrap(&font, text, 120.0);
        assert!(
            lines
                .iter()
                .all(|l| font.calc_text_size(l.trim_end()).x <= 120.0)
        );
        assert_eq!(lines.concat(), text.replace('\n', ""));
        assert!(
            lines.iter().any(String::is_empty),
            "an empty line separates paragraphs"
        );
        assert_eq!(short(&font, "House", 200.0), "House");
        let cut = short(&font, "A very long name of a house", 100.0);
        assert!(cut.ends_with("...") && font.calc_text_size(&cut).x <= 100.0);
    }

    #[test]
    fn times_and_marks_are_readable() {
        assert_eq!(clock(Duration::from_secs(7)), "7s");
        assert_eq!(clock(Duration::from_secs(125)), "2:05");
        assert_eq!(plain("A **bold** `name`"), "A bold name");
        assert_eq!(faded(0xff00_0001, 0.5) >> 24, 127);
    }
}
