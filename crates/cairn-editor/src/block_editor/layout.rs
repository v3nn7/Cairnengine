//! Turns blocks into shapes, texts and hit zones in canvas coordinates.
use super::program::{Path, Step};
use cairn_components::comp_blocks::{Arg, Block, Shape, Slot, label_parts};
use rimgui::{DrawFlags, DrawList, FontAtlas, Rect, Vec2, im_col32};

const PAD: f32 = 10.0;
const GAP: f32 = 6.0;
const INDENT: f32 = 14.0;
const HAT: f32 = 12.0;
const FOOT: f32 = 14.0;
const EMPTY_BODY: f32 = 20.0;
const TAB: [f32; 2] = [16.0, 38.0];
pub const BACKGROUND: u32 = im_col32(21, 24, 31, 255);
const INK: u32 = im_col32(255, 255, 255, 255);
const FIELD_INK: u32 = im_col32(35, 40, 50, 255);
pub const GLOW: u32 = im_col32(255, 255, 255, 235);

#[derive(Clone, Debug)]
pub enum Zone {
    Block(Path),
    /// Slot `usize` of the block at `Path`.
    Slot(Path, usize, Slot),
}
/// Where a command can be inserted: before the block at `path`.
#[derive(Clone, Debug)]
pub struct Gap {
    pub path: Path,
    pub at: Vec2,
}
enum Draw {
    Rect(Rect, u32, f32),
    Poly(Vec<Vec2>, u32),
    Text(Vec2, u32, String),
}
/// One laid out program. Later zones lie on top of earlier ones.
pub struct Scene<'a> {
    fonts: &'a FontAtlas,
    draws: Vec<Draw>,
    pub zones: Vec<(Rect, Zone)>,
    pub gaps: Vec<Gap>,
}

fn color([r, g, b]: [u8; 3], light: f32) -> u32 {
    let c = |v: u8| (f32::from(v) * light).clamp(0.0, 255.0) as u8;
    im_col32(c(r), c(g), c(b), 255)
}

impl<'a> Scene<'a> {
    pub fn new(fonts: &'a FontAtlas) -> Self {
        Self {
            fonts,
            draws: Vec::new(),
            zones: Vec::new(),
            gaps: Vec::new(),
        }
    }
    fn text(&self, text: &str) -> f32 {
        self.fonts.calc_text_size(text).x
    }
    fn line(&self) -> f32 {
        self.fonts.calc_text_size("Ag").y
    }

    fn slot_size(&self, slot: Slot, arg: &Arg) -> Vec2 {
        let h = self.line() + 6.0;
        match arg {
            Arg::Block(b) => self.size(b),
            Arg::Empty => Vec2::new(34.0, h),
            Arg::Num(_) | Arg::Text(_) => {
                let arrow = if dropdown(slot) { 14.0 } else { 0.0 };
                Vec2::new((self.text(&caption(arg)) + 16.0 + arrow).max(30.0), h)
            }
        }
    }
    /// Size of the label row without the padding of the shape around it.
    fn row(&self, b: &Block) -> Vec2 {
        let spec = b.op.spec();
        let mut size = Vec2::new(0.0, self.line());
        for (i, part) in label_parts(spec.label).iter().enumerate() {
            let mut add = |w: f32| {
                if w > 0.0 {
                    size.x += w + if size.x > 0.0 { GAP } else { 0.0 };
                }
            };
            add(self.text(part));
            if let (Some(&slot), Some(arg)) = (spec.slots.get(i), b.args.get(i)) {
                let s = self.slot_size(slot, arg);
                add(s.x);
                size.y = size.y.max(s.y);
            }
        }
        size
    }
    fn head(&self, b: &Block) -> f32 {
        let hat = if b.op.spec().shape == Shape::Hat {
            HAT
        } else {
            0.0
        };
        (self.row(b).y + 12.0).max(32.0) + hat
    }
    fn list_height(&self, list: &[Block]) -> f32 {
        let sum: f32 = list.iter().map(|b| self.size(b).y).sum();
        sum.max(EMPTY_BODY)
    }
    pub fn size(&self, b: &Block) -> Vec2 {
        let row = self.row(b);
        match b.op.spec().shape {
            Shape::Value => Vec2::new(row.x + 2.0 * PAD, row.y + 6.0),
            Shape::Condition => Vec2::new(row.x + 2.0 * PAD + 10.0, row.y + 6.0),
            shape => {
                let mut size = Vec2::new((row.x + 2.0 * PAD).max(96.0), self.head(b));
                if shape.has_body() {
                    size.x = size.x.max(130.0);
                    size.y += self.list_height(&b.body) + FOOT;
                }
                if shape == Shape::WrapElse {
                    size.y += self.list_height(&b.other) + self.line() + 8.0;
                }
                size
            }
        }
    }

    /// Lays out a stack. `place` is `None` for blocks that are only shown, such as the
    /// palette and the blocks in hand: those get no zones.
    pub fn stack(&mut self, blocks: &[Block], at: Vec2, place: Option<usize>) {
        let first = blocks.first().map(|b| b.op.spec().shape);
        if first.is_some_and(Shape::is_value) {
            self.block(&blocks[0], at, place.map(|s| Path::root(s, 0)).as_ref());
            return;
        }
        self.list(blocks, at, place.map(|s| Path::root(s, 0)).as_ref());
        if first != Some(Shape::Hat) {
            self.tab(at, BACKGROUND);
        }
    }
    /// `first` is the path of element 0.
    fn list(&mut self, blocks: &[Block], at: Vec2, first: Option<&Path>) {
        let nth = |i: usize| {
            let mut path = first?.clone();
            let last = path.steps.last_mut()?;
            *last = match last {
                Step::Other(_) => Step::Other(i),
                _ => Step::Body(i),
            };
            Some(path)
        };
        let mut y = at.y;
        let mut tops = Vec::with_capacity(blocks.len());
        for b in blocks {
            tops.push(y);
            y += self.size(b).y;
        }
        for (i, &y) in tops.iter().chain([&y]).enumerate() {
            if let Some(path) = nth(i) {
                let at = Vec2::new(at.x, y);
                self.gaps.push(Gap { path, at });
            }
        }
        // Bottom first, so the tab of each block covers the one below.
        for (i, b) in blocks.iter().enumerate().rev() {
            self.block(b, Vec2::new(at.x, tops[i]), nth(i).as_ref());
        }
    }
    fn tab(&mut self, at: Vec2, fill: u32) {
        let [a, b] = TAB;
        let points = [(a, 0.0), (b, 0.0), (b - 4.0, 5.0), (a + 4.0, 5.0)];
        let points = points.map(|(x, y)| at + Vec2::new(x, y));
        self.draws.push(Draw::Poly(points.to_vec(), fill));
    }

    fn block(&mut self, b: &Block, at: Vec2, path: Option<&Path>) {
        let spec = b.op.spec();
        let size = self.size(b);
        let rgb = spec.category.rgb();
        let (fill, edge) = (color(rgb, 1.0), color(rgb, 0.68));
        let area = Rect::from_pos_size(at, size);
        let zone = |scene: &mut Self, rect| {
            if let Some(path) = path {
                scene.zones.push((rect, Zone::Block(path.clone())));
            }
        };
        let row_h;
        let mut row_at = at;
        match spec.shape {
            Shape::Value => {
                let r = size.y * 0.5;
                self.draws.push(Draw::Rect(area, edge, r));
                self.draws.push(Draw::Rect(area.expand(-1.0), fill, r));
                zone(self, area);
                row_h = size.y;
                row_at.x += PAD;
            }
            Shape::Condition => {
                self.hexagon(area, edge);
                self.hexagon(area.expand(-1.0), fill);
                zone(self, area);
                row_h = size.y;
                row_at.x += PAD + 5.0;
            }
            shape => {
                let head = self.head(b);
                let bar = |y: f32, h: f32| {
                    Rect::from_pos_size(at + Vec2::new(0.0, y), Vec2::new(size.x, h))
                };
                let mut bars = Vec::new();
                let mut y = 0.0;
                if shape == Shape::Hat {
                    // A shallow dome over a plain block.
                    let dome = (0..=16).map(|i| {
                        let t = i as f32 / 16.0;
                        let bump = (t * std::f32::consts::PI).sin() * HAT;
                        at + Vec2::new(4.0 + t * 84.0, HAT + 2.0 - bump)
                    });
                    self.draws.push(Draw::Poly(dome.collect(), fill));
                    y = HAT;
                    row_at.y += HAT;
                }
                bars.push(bar(y, head - y));
                row_h = head - y;
                y = head;
                if shape.has_body() {
                    let spine = Rect::from_pos_size(at, Vec2::new(INDENT, size.y));
                    self.draws.push(Draw::Rect(spine, edge, 5.0));
                    let inner = Rect::new(spine.min + Vec2::ONE, spine.max - Vec2::ONE);
                    self.draws.push(Draw::Rect(inner, fill, 5.0));
                    zone(self, spine);
                    y += self.list_height(&b.body);
                    if shape == Shape::WrapElse {
                        let h = self.line() + 8.0;
                        bars.push(bar(y, h));
                        y += h + self.list_height(&b.other);
                    }
                    bars.push(bar(y, FOOT));
                }
                for bar in &bars {
                    self.draws.push(Draw::Rect(*bar, edge, 5.0));
                    self.draws.push(Draw::Rect(bar.expand(-1.0), fill, 5.0));
                    zone(self, *bar);
                }
                if shape.has_body() {
                    // Hide the outline between the spine and the bars.
                    let spine = Rect::new(
                        at + Vec2::new(1.0, 6.0),
                        at + Vec2::new(INDENT - 1.0, size.y - 6.0),
                    );
                    self.draws.push(Draw::Rect(spine, fill, 0.0));
                    let inside = at + Vec2::new(INDENT, head);
                    let step = |s| path.map(|p| p.then(s));
                    self.list(&b.body, inside, step(Step::Body(0)).as_ref());
                    self.tab(inside, fill);
                    if shape == Shape::WrapElse {
                        let below = bars[1];
                        let text = below.min + Vec2::new(PAD, 4.0);
                        self.draws.push(Draw::Text(text, INK, "else".into()));
                        let inside = Vec2::new(at.x + INDENT, below.max.y);
                        self.list(&b.other, inside, step(Step::Other(0)).as_ref());
                        self.tab(inside, fill);
                    }
                }
                if !shape.is_end() {
                    self.tab(at + Vec2::new(0.0, size.y - 1.0), fill);
                }
                row_at.x += PAD;
            }
        }
        self.label(b, row_at, row_h, path, edge);
    }

    fn label(&mut self, b: &Block, at: Vec2, height: f32, path: Option<&Path>, dark: u32) {
        let spec = b.op.spec();
        let mut x = at.x;
        for (i, part) in label_parts(spec.label).into_iter().enumerate() {
            if !part.is_empty() {
                let w = self.text(&part);
                let y = at.y + (height - self.line()) * 0.5;
                self.draws.push(Draw::Text(Vec2::new(x, y), INK, part));
                x += w + GAP;
            }
            let (Some(&slot), Some(arg)) = (spec.slots.get(i), b.args.get(i)) else {
                continue;
            };
            let size = self.slot_size(slot, arg);
            let pos = Vec2::new(x, at.y + (height - size.y) * 0.5);
            let rect = Rect::from_pos_size(pos, size);
            if let Some(path) = path {
                self.zones.push((rect, Zone::Slot(path.clone(), i, slot)));
            }
            if let Arg::Block(inner) = arg {
                let path = path.map(|p| p.then(Step::Arg(i)));
                self.block(inner, pos, path.as_ref());
            } else if slot == Slot::Bool {
                self.hexagon(rect, dark);
            } else {
                let menu = dropdown(slot);
                let (back, ink) = if menu { (dark, INK) } else { (INK, FIELD_INK) };
                let round = if menu { 4.0 } else { size.y * 0.5 };
                self.draws.push(Draw::Rect(rect, back, round));
                let text = pos + Vec2::new(8.0, 3.0);
                self.draws.push(Draw::Text(text, ink, caption(arg)));
                if menu {
                    let c = Vec2::new(rect.max.x - 10.0, rect.center().y);
                    let arrow = [(-4.0, -2.0), (4.0, -2.0), (0.0, 3.0)];
                    let arrow = arrow.map(|(x, y)| c + Vec2::new(x, y));
                    self.draws.push(Draw::Poly(arrow.to_vec(), INK));
                }
            }
            x += size.x + GAP;
        }
    }
    fn hexagon(&mut self, r: Rect, fill: u32) {
        let mid = r.center().y;
        let cut = (r.size().y * 0.5).min(r.size().x * 0.4);
        let points = [
            (r.min.x, mid),
            (r.min.x + cut, r.min.y),
            (r.max.x - cut, r.min.y),
            (r.max.x, mid),
            (r.max.x - cut, r.max.y),
            (r.min.x + cut, r.max.y),
        ];
        let points = points.map(|(x, y)| Vec2::new(x, y));
        self.draws.push(Draw::Poly(points.to_vec(), fill));
    }

    pub fn paint(&self, dl: &mut DrawList) {
        for draw in &self.draws {
            match draw {
                Draw::Rect(r, c, round) => {
                    dl.add_rect_filled_ex(r.min, r.max, *c, *round, DrawFlags::NONE);
                }
                Draw::Poly(points, c) => dl.add_convex_poly_filled(points, *c),
                Draw::Text(at, c, text) => dl.add_text_with_atlas(self.fonts, *at, *c, text),
            }
        }
    }
    /// Topmost zone under the pointer.
    pub fn hit(&self, at: Vec2) -> Option<&(Rect, Zone)> {
        self.zones.iter().rev().find(|(r, _)| r.contains(at))
    }
}

pub fn dropdown(slot: Slot) -> bool {
    matches!(
        slot,
        Slot::Choice(_) | Slot::Key(_) | Slot::Target(_) | Slot::Variable
    )
}
pub fn caption(arg: &Arg) -> String {
    match arg {
        Arg::Num(v) => v.to_string(),
        Arg::Text(t) if t.chars().count() > 28 => t.chars().take(27).chain(['.', '.']).collect(),
        Arg::Text(t) => t.clone(),
        Arg::Empty | Arg::Block(_) => String::new(),
    }
}
