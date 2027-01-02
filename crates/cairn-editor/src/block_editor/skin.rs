//! Colors, outlines and icons of the blocks.
use cairn_components::comp_blocks::{Category, Shape};
use rimgui::{DrawFlags, DrawList, Rect, Vec2, im_col32};
use std::f32::consts::PI;

pub const BACKGROUND: u32 = im_col32(24, 24, 28, 255);
pub const INK: u32 = im_col32(255, 255, 255, 255);
pub const FIELD_INK: u32 = im_col32(21, 21, 25, 255);
pub const GLOW: u32 = im_col32(255, 255, 255, 245);
/// Soft line along the upper edge of a block.
const SHINE: u32 = im_col32(255, 255, 255, 58);
/// Opaque, so the overlapping pieces of a shadow do not show.
pub const SHADOW: u32 = im_col32(13, 13, 17, 255);
/// Where the blocks in hand would land.
const GHOST: [u32; 2] = [im_col32(60, 60, 64, 255), im_col32(118, 132, 158, 255)];

/// Width of the arm that connects the bars of a loop.
pub const INDENT: f32 = 16.0;
pub const HAT: f32 = 16.0;
const ROUND: f32 = 6.0;
/// Left end, right end, slope and depth of the nose below a block.
const NOSE: [f32; 4] = [14.0, 44.0, 6.0, 5.0];
/// The dome of a hat block spans this much of its width.
pub const DOME: f32 = 104.0;

pub fn color([r, g, b]: [u8; 3], light: f32) -> u32 {
    // Above 1 it mixes in white, so strong colors do not clip.
    let white = (light - 1.0).max(0.0);
    let c = |v: u8| {
        let v = f32::from(v) * light.min(1.0);
        (v + (255.0 - v) * white).clamp(0.0, 255.0) as u8
    };
    im_col32(c(r), c(g), c(b), 255)
}

/// How a block is filled.
#[derive(Clone, Copy)]
pub enum Paint {
    Solid([u8; 3], f32),
    Ghost,
}
impl Paint {
    pub fn fill(self) -> u32 {
        match self {
            Self::Solid(rgb, light) => color(rgb, light),
            Self::Ghost => GHOST[0],
        }
    }
    pub fn edge(self) -> u32 {
        match self {
            Self::Solid(rgb, light) => color(rgb, 0.7 * light.min(1.0)),
            Self::Ghost => GHOST[1],
        }
    }
}

pub enum Draw {
    Rect(Rect, u32, f32, DrawFlags),
    Poly(Vec<Vec2>, u32),
    /// Points, color, width and whether the last point joins the first.
    Line(Vec<Vec2>, u32, f32, bool),
    Text(Vec2, u32, String),
}

pub fn circle(center: Vec2, radius: f32, from: f32, to: f32) -> impl Iterator<Item = Vec2> {
    let steps = 6;
    (0..=steps).map(move |i| {
        let a = from + (to - from) * i as f32 / steps as f32;
        center + Vec2::new(a.cos(), a.sin()) * radius
    })
}

/// A command block. `bars` are its horizontal parts from top to bottom; the lists of blocks
/// that it wraps lie between them.
#[derive(Clone, Copy)]
pub struct Command<'a> {
    pub at: Vec2,
    pub width: f32,
    pub shape: Shape,
    pub bars: &'a [[f32; 2]],
}

impl Command<'_> {
    fn hat(&self) -> bool {
        self.shape == Shape::Hat
    }

    /// The edge of the block, clockwise from its upper left corner.
    pub fn outline(&self) -> Vec<Vec2> {
        let Self {
            at, width, bars, ..
        } = *self;
        let p = |x: f32, y: f32| at + Vec2::new(x, y);
        let last = bars.len() - 1;
        let [top, bottom] = [bars[0][0], bars[last][1]];
        let mut out = Vec::new();
        if self.hat() {
            out.extend(dome(at));
        } else {
            out.extend(circle(p(ROUND, top + ROUND), ROUND, PI, 1.5 * PI));
            out.extend(nose(p(0.0, top), false));
        }
        for (i, &[y0, y1]) in bars.iter().enumerate() {
            let x = width - ROUND;
            out.extend(circle(p(x, y0 + ROUND), ROUND, -0.5 * PI, 0.0));
            out.extend(circle(p(x, y1 - ROUND), ROUND, 0.0, 0.5 * PI));
            if let Some(next) = bars.get(i + 1) {
                // The first wrapped block hangs on a nose, too.
                out.extend(nose(p(INDENT, y1), true));
                let x = INDENT + ROUND;
                out.extend(circle(p(x, y1 + ROUND), ROUND, 1.5 * PI, PI));
                out.extend(circle(p(x, next[0] - ROUND), ROUND, PI, 0.5 * PI));
            }
        }
        if !self.shape.is_end() {
            out.extend(nose(p(0.0, bottom), true));
        }
        out.extend(circle(p(ROUND, bottom - ROUND), ROUND, 0.5 * PI, PI));
        out
    }

    /// Convex pieces that cover the block and overlap a little.
    pub fn pieces(&self, fill: u32, out: &mut Vec<Draw>) {
        let Self {
            at, width, bars, ..
        } = *self;
        let p = |x: f32, y: f32| at + Vec2::new(x, y);
        let all = DrawFlags::NONE;
        let last = bars.len() - 1;
        let [a, b, slope, deep] = NOSE;
        let [y0, y1] = bars[0];
        if self.hat() {
            out.push(Draw::Poly(dome(at).collect(), fill));
            let round = DrawFlags::ROUND_CORNERS_TOP_RIGHT | DrawFlags::ROUND_CORNERS_BOTTOM;
            let body = Rect::new(p(0.0, y0), p(width, y1));
            out.push(Draw::Rect(body, fill, ROUND, round));
        } else {
            // Left and right of the notch, below it, and its two slopes.
            let (left, right) = (
                Rect::new(p(0.0, y0), p(a, y1)),
                Rect::new(p(b, y0), p(width, y1)),
            );
            out.push(Draw::Rect(left, fill, ROUND, DrawFlags::ROUND_CORNERS_LEFT));
            out.push(Draw::Rect(
                right,
                fill,
                ROUND,
                DrawFlags::ROUND_CORNERS_RIGHT,
            ));
            let below = Rect::new(p(a - 1.0, y0 + deep), p(b + 1.0, y1));
            out.push(Draw::Rect(below, fill, 0.0, all));
            for (x, dir) in [(a, 1.0), (b, -1.0)] {
                let mut wedge = vec![
                    p(x - dir, y0),
                    p(x, y0),
                    p(x + dir * slope, y0 + deep + 0.5),
                    p(x - dir, y0 + deep + 0.5),
                ];
                if dir < 0.0 {
                    wedge.reverse();
                }
                out.push(Draw::Poly(wedge, fill));
            }
        }
        for &[y0, y1] in &bars[1..] {
            out.push(Draw::Rect(
                Rect::new(p(0.0, y0), p(width, y1)),
                fill,
                ROUND,
                all,
            ));
        }
        if last > 0 {
            // The arm, and the round inner corners that the bars leave open.
            let arm = Rect::new(p(0.0, y1 - ROUND), p(INDENT, bars[last][0] + ROUND));
            out.push(Draw::Rect(arm, fill, 0.0, all));
            for pair in bars.windows(2) {
                for (y, dir) in [(pair[0][1], 1.0), (pair[1][0], -1.0)] {
                    let center = p(INDENT + ROUND, y + dir * ROUND);
                    let corner = p(INDENT - 1.0, y - dir);
                    let arc: Vec<_> = circle(center, ROUND, PI, PI + dir * 0.5 * PI).collect();
                    for pair in arc.windows(2) {
                        let mut tri = vec![corner, pair[0], pair[1]];
                        if dir < 0.0 {
                            tri.reverse();
                        }
                        out.push(Draw::Poly(tri, fill));
                    }
                }
                let hook = nose(p(INDENT, pair[0][1] - 1.0), false);
                out.push(Draw::Poly(hook.collect(), fill));
            }
        }
        if !self.shape.is_end() {
            let foot = nose(p(0.0, bars[last][1] - 1.0), false);
            out.push(Draw::Poly(foot.collect(), fill));
        }
    }

    pub fn paint(&self, paint: Paint, out: &mut Vec<Draw>) {
        self.pieces(paint.fill(), out);
        if matches!(paint, Paint::Solid(..)) {
            let y = self.bars[0][0] + 1.5;
            let from = if self.hat() { DOME } else { NOSE[1] + 2.0 };
            let line = [from, self.width - ROUND].map(|x| self.at + Vec2::new(x, y));
            out.push(Draw::Line(line.to_vec(), SHINE, 1.0, false));
        }
        out.push(Draw::Line(self.outline(), paint.edge(), 1.0, true));
    }
}

/// The curve over a hat block, from left to right.
fn dome(at: Vec2) -> impl Iterator<Item = Vec2> {
    let points = [
        (0.0, HAT),
        (27.0, HAT - 21.0),
        (77.0, HAT - 21.0),
        (DOME, HAT),
    ];
    (0..=18).map(move |i| {
        let t = i as f32 / 18.0;
        let u = 1.0 - t;
        let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        let sum = w.iter().zip(points);
        sum.fold(at, |p, (w, (x, y))| p + Vec2::new(x, y) * *w)
    })
}

/// The nose under a block and the notch on top of one have the same form.
pub fn nose(at: Vec2, leftwards: bool) -> impl Iterator<Item = Vec2> {
    let [a, b, slope, deep] = NOSE;
    let mut points = [
        (a, 0.0),
        (a + slope * 0.55, deep * 0.72),
        (a + slope, deep),
        (b - slope, deep),
        (b - slope * 0.55, deep * 0.72),
        (b, 0.0),
    ];
    if leftwards {
        points.reverse();
    }
    points.into_iter().map(move |(x, y)| at + Vec2::new(x, y))
}

pub fn pill(r: Rect) -> Vec<Vec2> {
    let h = r.size().y * 0.5;
    let (left, right) = (
        Vec2::new(r.min.x + h, r.center().y),
        Vec2::new(r.max.x - h, r.center().y),
    );
    circle(left, h, 0.5 * PI, PI)
        .chain(circle(left, h, PI, 1.5 * PI))
        .chain(circle(right, h, -0.5 * PI, 0.0))
        .chain(circle(right, h, 0.0, 0.5 * PI))
        .collect()
}

pub fn hexagon(r: Rect) -> Vec<Vec2> {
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
    points.map(|(x, y)| Vec2::new(x, y)).to_vec()
}

/// A white pictogram, about 16 pixels wide.
pub fn icon(dl: &mut DrawList, category: Category, c: Vec2) {
    let p = |x: f32, y: f32| c + Vec2::new(x, y);
    let mut line = |points: &[Vec2]| dl.add_polyline(points, INK, DrawFlags::NONE, 2.0);
    match category {
        Category::Events => {
            line(&[p(-4.0, 6.5), p(-4.0, -6.0)]);
            let flag = [p(-4.0, -6.0), p(6.0, -3.0), p(-4.0, 1.5)];
            dl.add_convex_poly_filled(&flag, INK);
        }
        Category::Motion => {
            line(&[p(-6.0, 0.0), p(4.0, 0.0)]);
            line(&[p(0.5, -4.5), p(5.0, 0.0), p(0.5, 4.5)]);
        }
        Category::Looks => {
            let eye = |y: f32| {
                (0..=10).map(move |i| {
                    let t = i as f32 / 10.0;
                    p(-7.0 + 14.0 * t, y * (t * PI).sin())
                })
            };
            line(&eye(-5.0).collect::<Vec<_>>());
            line(&eye(5.0).collect::<Vec<_>>());
            dl.add_circle_filled_ex(c, 2.4, INK, 14);
        }
        Category::Control => {
            let turn: Vec<_> = (0..=18)
                .map(|i| {
                    let a = -0.35 * PI + 1.55 * PI * i as f32 / 18.0;
                    p(5.2 * a.cos(), 5.2 * a.sin())
                })
                .collect();
            line(&turn);
            let head = [p(-0.5, -8.2), p(4.6, -4.6), p(-1.2, -2.2)];
            dl.add_convex_poly_filled(&head, INK);
        }
        Category::Sensing => {
            dl.add_circle_ex(c, 5.6, INK, 24, 1.8);
            dl.add_circle_filled_ex(c, 2.2, INK, 14);
        }
        Category::Operators => {
            line(&[p(-5.5, 0.0), p(5.5, 0.0)]);
            line(&[p(0.0, -5.5), p(0.0, 5.5)]);
        }
        Category::Variables => {
            line(&[p(-4.5, -4.5), p(4.5, 4.5)]);
            line(&[p(4.5, -4.5), p(-4.5, 4.5)]);
        }
    }
}
