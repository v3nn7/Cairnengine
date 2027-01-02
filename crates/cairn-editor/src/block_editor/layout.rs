//! Turns blocks into shapes, texts and hit zones in canvas coordinates.
use super::program::{Path, Step};
use super::skin::{self, Command, Draw, FIELD_INK, HAT, INDENT, INK, Paint, SHADOW};
use cairn_components::comp_blocks::{Arg, Block, Category, Shape, Slot, label_parts};
use rimgui::{DrawFlags, DrawList, FontAtlas, Rect, Vec2};

const PAD: f32 = 12.0;
const GAP: f32 = 7.0;
const BAR: f32 = 36.0;
const FOOT: f32 = 16.0;
const EMPTY_BODY: f32 = 24.0;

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
/// What the label of a block begins or ends with.
#[derive(Clone, Copy)]
enum End {
    Text,
    Round,
    Pointed,
}
/// One laid out program. Later zones lie on top of earlier ones.
pub struct Scene<'a> {
    fonts: &'a FontAtlas,
    shadows: Vec<Draw>,
    draws: Vec<Draw>,
    pub zones: Vec<(Rect, Zone)>,
    pub gaps: Vec<Gap>,
    /// The edge of every block that has a path.
    pub outlines: Vec<(Path, Vec<Vec2>)>,
    /// First of the blocks that only show where others would land, and their number.
    pub ghost: Option<(Path, usize)>,
    in_ghost: bool,
}

impl<'a> Scene<'a> {
    pub fn new(fonts: &'a FontAtlas) -> Self {
        Self {
            fonts,
            shadows: Vec::new(),
            draws: Vec::new(),
            zones: Vec::new(),
            gaps: Vec::new(),
            outlines: Vec::new(),
            ghost: None,
            in_ghost: false,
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
            Arg::Empty => Vec2::new(44.0, h),
            Arg::Num(_) | Arg::Text(_) => {
                let arrow = if dropdown(slot) { 15.0 } else { 0.0 };
                Vec2::new((self.text(&caption(arg)) + 20.0 + arrow).max(36.0), h)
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
    /// Space left and right of the label. Shapes that follow the edge may come closer.
    fn pads(&self, b: &Block) -> [f32; 2] {
        let spec = b.op.spec();
        if !spec.shape.is_value() {
            return [PAD; 2];
        }
        let parts = label_parts(spec.label);
        let slot = |i: usize| match (spec.slots.get(i), b.args.get(i)) {
            (_, Some(Arg::Block(b))) if b.op.spec().shape == Shape::Condition => End::Pointed,
            (Some(Slot::Bool), _) => End::Pointed,
            _ => End::Round,
        };
        let end = |text: Option<&String>, i: usize| match text {
            Some(t) if !t.is_empty() => End::Text,
            _ => slot(i),
        };
        let last = spec.slots.len().saturating_sub(1);
        [end(parts.first(), 0), end(parts.last(), last)].map(|end| match (spec.shape, end) {
            (Shape::Condition, End::Text) => 15.0,
            (Shape::Condition, End::Round) => 12.0,
            (Shape::Condition, End::Pointed) => 7.0,
            (_, End::Round) => 4.0,
            (_, End::Text | End::Pointed) => 12.0,
        })
    }
    fn head(&self, b: &Block) -> f32 {
        let hat = b.op.spec().shape == Shape::Hat;
        (self.row(b).y + 12.0).max(BAR) + if hat { HAT } else { 0.0 }
    }
    fn list_height(&self, list: &[Block]) -> f32 {
        let sum: f32 = list.iter().map(|b| self.size(b).y).sum();
        sum.max(EMPTY_BODY)
    }
    fn middle(&self) -> f32 {
        self.line() + 12.0
    }
    pub fn size(&self, b: &Block) -> Vec2 {
        let row = self.row(b);
        let [left, right] = self.pads(b);
        let width = row.x + left + right;
        match b.op.spec().shape {
            Shape::Value | Shape::Condition => Vec2::new(width, row.y + 6.0),
            shape => {
                let least = if shape == Shape::Hat { 124.0 } else { 100.0 };
                let mut size = Vec2::new(width.max(least), self.head(b));
                if shape.has_body() {
                    size.x = size.x.max(136.0);
                    size.y += self.list_height(&b.body) + FOOT;
                }
                if shape == Shape::WrapElse {
                    size.y += self.list_height(&b.other) + self.middle();
                }
                size
            }
        }
    }

    /// Lays out a stack. `place` is `None` for blocks that are only shown, such as the
    /// palette and the blocks in hand: those get no zones.
    pub fn stack(&mut self, blocks: &[Block], at: Vec2, place: Option<usize>) {
        let path = place.map(|s| Path::root(s, 0));
        match blocks.first() {
            Some(b) if b.op.spec().shape.is_value() => {
                let area = Rect::from_pos_size(at + SHADE, self.size(b));
                let edge = value_edge(b.op.spec().shape, area);
                self.shadows.push(Draw::Poly(edge, SHADOW));
                self.block(b, at, path.as_ref(), None);
            }
            _ => self.list(blocks, at, path.as_ref()),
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
        // Bottom first, so the nose of each block covers the one below.
        for (i, b) in blocks.iter().enumerate().rev() {
            let path = nth(i);
            let outer = self.in_ghost;
            self.in_ghost |= path.as_ref().is_some_and(|p| self.is_ghost(p));
            self.block(b, Vec2::new(at.x, tops[i]), path.as_ref(), None);
            self.in_ghost = outer;
        }
    }
    fn is_ghost(&self, path: &Path) -> bool {
        let Some((first, count)) = &self.ghost else {
            return false;
        };
        let (Some((a, rest_a)), Some((b, rest_b))) =
            (first.steps.split_last(), path.steps.split_last())
        else {
            return false;
        };
        let inside = match (a, b) {
            (Step::Body(a), Step::Body(b)) | (Step::Other(a), Step::Other(b)) => {
                (*a..a + count).contains(b)
            }
            _ => false,
        };
        inside && first.stack == path.stack && rest_a == rest_b
    }

    /// `around` is the category and brightness of the block that holds this one in a slot.
    fn block(&mut self, b: &Block, at: Vec2, path: Option<&Path>, around: Option<(Category, f32)>) {
        let spec = b.op.spec();
        let size = self.size(b);
        // Equal colors inside each other alternate, or nested sums become one blob.
        let light = match around {
            Some((category, 1.0)) if category == spec.category => 0.82,
            _ => 1.0,
        };
        let paint = if self.in_ghost {
            Paint::Ghost
        } else {
            Paint::Solid(spec.category.rgb(), light)
        };
        let area = Rect::from_pos_size(at, size);
        let zone = |scene: &mut Self, rect| {
            if let Some(path) = path {
                scene.zones.push((rect, Zone::Block(path.clone())));
            }
        };
        let outline;
        let mut row = Rect::new(at, Vec2::new(area.max.x, area.min.y + size.y));
        if spec.shape.is_value() {
            outline = value_edge(spec.shape, area);
            self.draws.push(Draw::Poly(outline.clone(), paint.fill()));
            let edge = Draw::Line(outline.clone(), paint.edge(), 1.0, true);
            self.draws.push(edge);
            zone(self, area);
        } else {
            let shape = spec.shape;
            let head = self.head(b);
            let top = if shape == Shape::Hat { HAT } else { 0.0 };
            let mut bars = vec![[top, head]];
            let mut y = head;
            if shape.has_body() {
                y += self.list_height(&b.body);
                if shape == Shape::WrapElse {
                    bars.push([y, y + self.middle()]);
                    y += self.middle() + self.list_height(&b.other);
                }
                bars.push([y, y + FOOT]);
            }
            let command = Command {
                at,
                width: size.x,
                shape,
                bars: &bars,
            };
            if !self.in_ghost {
                let shade = Command {
                    at: at + SHADE,
                    ..command
                };
                shade.pieces(SHADOW, &mut self.shadows);
            }
            command.paint(paint, &mut self.draws);
            outline = command.outline();
            if shape.has_body() {
                zone(self, Rect::from_pos_size(at, Vec2::new(INDENT, size.y)));
            }
            for [y0, y1] in &bars {
                let (a, b) = (Vec2::new(0.0, *y0), Vec2::new(size.x, *y1));
                zone(self, Rect::new(at + a, at + b));
            }
            if shape.has_body() {
                let step = |s| path.map(|p| p.then(s));
                let inside = at + Vec2::new(INDENT, head);
                self.list(&b.body, inside, step(Step::Body(0)).as_ref());
                // The nose of the upper bar covers the first wrapped block.
                self.hook(paint, inside);
                if shape == Shape::WrapElse {
                    let [y0, y1] = bars[1];
                    if !self.in_ghost {
                        let text = at + Vec2::new(PAD, y0 + 6.0);
                        self.draws.push(Draw::Text(text, INK, "else".into()));
                    }
                    let inside = at + Vec2::new(INDENT, y1);
                    self.list(&b.other, inside, step(Step::Other(0)).as_ref());
                    self.hook(paint, inside);
                }
            }
            row.min.y = at.y + top;
            row.max.y = at.y + head;
        }
        if let Some(path) = path {
            self.outlines.push((path.clone(), outline));
        }
        if !self.in_ghost {
            row.min.x += self.pads(b)[0];
            self.label(b, row.min, row.size().y, path, (spec.category, light));
        }
    }
    fn hook(&mut self, paint: Paint, at: Vec2) {
        let nose: Vec<_> = skin::nose(at, false).collect();
        let over = nose.iter().map(|p| *p - Vec2::new(0.0, 1.0)).collect();
        self.draws.push(Draw::Poly(over, paint.fill()));
        self.draws.push(Draw::Line(nose, paint.edge(), 1.0, false));
    }

    fn label(
        &mut self,
        b: &Block,
        at: Vec2,
        height: f32,
        path: Option<&Path>,
        tone: (Category, f32),
    ) {
        let spec = b.op.spec();
        let dark = skin::color(tone.0.rgb(), 0.66 * tone.1);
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
                self.block(inner, pos, path.as_ref(), Some(tone));
            } else {
                self.field(slot, arg, rect, dark);
            }
            x += size.x + GAP;
        }
    }
    fn field(&mut self, slot: Slot, arg: &Arg, rect: Rect, dark: u32) {
        let menu = dropdown(slot);
        let sunken = menu || slot == Slot::Bool;
        let (back, ink) = if sunken {
            (dark, INK)
        } else {
            (INK, FIELD_INK)
        };
        let edge = slot_edge(slot, rect);
        self.draws.push(Draw::Poly(edge.clone(), back));
        if !sunken {
            self.draws.push(Draw::Line(edge, dark, 1.0, true));
        }
        let text = rect.min + Vec2::new(10.0, 3.0);
        self.draws.push(Draw::Text(text, ink, caption(arg)));
        if menu {
            let c = Vec2::new(rect.max.x - 14.0, rect.center().y);
            let arrow = [(-4.0, -2.0), (0.0, 2.0), (4.0, -2.0)];
            let arrow = arrow.map(|(x, y)| c + Vec2::new(x, y));
            self.draws.push(Draw::Line(arrow.to_vec(), INK, 1.8, false));
        }
    }

    pub fn paint(&self, dl: &mut DrawList) {
        for draw in self.shadows.iter().chain(&self.draws) {
            match draw {
                Draw::Rect(r, c, round, flags) => {
                    dl.add_rect_filled_ex(r.min, r.max, *c, *round, *flags);
                }
                Draw::Poly(points, c) => dl.add_convex_poly_filled(points, *c),
                Draw::Line(points, c, width, closed) => {
                    let flags = if *closed {
                        DrawFlags::CLOSED
                    } else {
                        DrawFlags::NONE
                    };
                    dl.add_polyline(points, *c, flags, *width);
                }
                Draw::Text(at, c, text) => dl.add_text_with_atlas(self.fonts, *at, *c, text),
            }
        }
    }
    /// Topmost zone under the pointer.
    pub fn hit(&self, at: Vec2) -> Option<&(Rect, Zone)> {
        self.zones.iter().rev().find(|(r, _)| r.contains(at))
    }
}

/// Offset of the shadow below a stack.
const SHADE: Vec2 = Vec2 { x: 0.0, y: 3.0 };

fn value_edge(shape: Shape, r: Rect) -> Vec<Vec2> {
    if shape == Shape::Condition {
        skin::hexagon(r)
    } else {
        skin::pill(r)
    }
}
/// The edge of a field, or of a value block that fills it.
pub fn slot_edge(slot: Slot, r: Rect) -> Vec<Vec2> {
    if slot == Slot::Bool {
        skin::hexagon(r)
    } else {
        skin::pill(r)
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
