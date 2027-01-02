//! Builds a model from a list of parts, step by step, so that the user can watch.
pub mod glb;
mod paint;
mod shapes;

use anyhow::{Context, Result, bail, ensure};
use cairn_render::gltf_import::{ImportedMesh, import_gltf_bytes};
use glam::{EulerRot, Mat4, Quat, Vec2, Vec3};
use paint::Surface;
use serde::Deserialize;
use shapes::Tri;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
};

pub use paint::Surface as SurfaceKind;

const MAX_PARTS: usize = 800;
const MAX_TRIANGLES: usize = 600_000;
const CLAY: Vec3 = Vec3::new(0.52, 0.53, 0.55);

/// What the builder does, in order. Every step changes the model that is on screen.
pub const STEPS: [&str; 7] = [
    "Blocking it out",
    "Adding the parts",
    "Rounding the edges",
    "Painting",
    "Ageing",
    "Checking",
    "Placing it",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Box,
    Cylinder,
    Cone,
    Sphere,
    Capsule,
    Torus,
    Prism,
    Wedge,
    Extrude,
    Lathe,
}

impl Shape {
    pub const NAMES: [&'static str; 10] = [
        "box", "cylinder", "cone", "sphere", "capsule", "torus", "prism", "wedge", "extrude",
        "lathe",
    ];
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Color {
    Hex(String),
    Rgb([f32; 3]),
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Repeat {
    count: usize,
    #[serde(default)]
    step: Vec3,
    /// Degrees around the vertical axis of the model, added with every copy.
    #[serde(default)]
    turn: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    #[serde(default)]
    name: String,
    shape: Shape,
    #[serde(default)]
    position: Vec3,
    size: Vec3,
    #[serde(default)]
    rotation: Vec3,
    color: Option<Color>,
    #[serde(default)]
    surface: Surface,
    roughness: Option<f32>,
    metallic: Option<f32>,
    #[serde(default)]
    glow: f32,
    opacity: Option<f32>,
    #[serde(default)]
    bevel: f32,
    #[serde(default)]
    lumpy: f32,
    #[serde(default)]
    wear: f32,
    taper: Option<f32>,
    #[serde(default)]
    points: Vec<Vec2>,
    repeat: Option<Repeat>,
    #[serde(default)]
    mirror: String,
}

impl Part {
    fn check(&self) -> Result<()> {
        let name = if self.name.is_empty() {
            "a part"
        } else {
            &self.name
        };
        let repeat = self.repeat.unwrap_or(Repeat {
            count: 1,
            step: Vec3::ZERO,
            turn: 0.0,
        });
        let near = |v: Vec3, most: f32| v.is_finite() && v.abs().max_element() <= most;
        ensure!(
            near(self.position, 1e4)
                && near(repeat.step, 1e3)
                && near(self.rotation, 36_000.0)
                && repeat.turn.abs() <= 36_000.0,
            "{name}: a position, rotation or repeat is out of range"
        );
        ensure!(
            self.size.min_element() > 0.0 && self.size.max_element() <= 1000.0,
            "{name}: every size must be above 0 and at most 1000 meters"
        );
        if matches!(self.shape, Shape::Extrude | Shape::Lathe) {
            let least = if self.shape == Shape::Lathe { 2 } else { 3 };
            ensure!(
                (least..=200).contains(&self.points.len())
                    && self
                        .points
                        .iter()
                        .all(|p| p.is_finite() && p.abs().max_element() <= 1e3),
                "{name}: this shape needs {least} to 200 points"
            );
        }
        ensure!(
            matches!(self.mirror.as_str(), "" | "x" | "z"),
            "{name}: mirror is \"x\" or \"z\""
        );
        self.linear_color().with_context(|| name.to_owned())?;
        Ok(())
    }

    fn linear_color(&self) -> Result<Vec3> {
        let srgb = match &self.color {
            None => Vec3::splat(0.8),
            Some(Color::Rgb(c)) => Vec3::from(*c),
            Some(Color::Hex(text)) => {
                let digits = text.trim_start_matches('#');
                ensure!(digits.len() == 6, "a color looks like #a05030");
                let value =
                    u32::from_str_radix(digits, 16).context("a color looks like #a05030")?;
                Vec3::from([16, 8, 0].map(|s| (value >> s & 255) as f32 / 255.0))
            }
        };
        ensure!(srgb.is_finite(), "a color must be finite");
        Ok(Vec3::from(
            srgb.clamp(Vec3::ZERO, Vec3::ONE)
                .to_array()
                .map(paint::linear),
        ))
    }

    /// The bare shape, or the finished one with rounded edges and lumps.
    fn shape(&self, finished: bool, seed: f32) -> Vec<Tri> {
        let size = self.size;
        let small = size.min_element();
        let bevel = if finished {
            self.bevel.clamp(0.0, small * 0.49)
        } else {
            0.0
        };
        let taper = self.taper.unwrap_or(1.0);
        let half = size * 0.5;
        let corners = |list: &[[f32; 2]]| -> Vec<Vec2> {
            list.iter()
                .map(|p| Vec2::from(*p) * Vec2::new(half.x, half.y))
                .collect()
        };
        let sides = (12.0 + size.x.max(size.z).sqrt() * 22.0).clamp(14.0, 64.0) as usize;
        let tris = match self.shape {
            Shape::Box => shapes::cuboid(size, bevel),
            Shape::Cylinder => shapes::cylinder(size, taper, bevel, sides),
            Shape::Cone => shapes::cylinder(size, self.taper.unwrap_or(0.0), bevel, sides),
            Shape::Sphere => shapes::sphere(size),
            Shape::Capsule => shapes::capsule(size),
            Shape::Torus => shapes::torus(size),
            Shape::Prism => {
                shapes::extrude(&corners(&[[-1., -1.], [1., -1.], [0., 1.]]), size.z, bevel)
            }
            Shape::Wedge => {
                shapes::extrude(&corners(&[[-1., -1.], [1., -1.], [1., 1.]]), size.z, bevel)
            }
            Shape::Extrude => shapes::extrude(&self.points, size.z, bevel),
            Shape::Lathe => shapes::lathe(&self.points, sides),
        };
        if finished && self.lumpy > 0.0 {
            let feature = (size.element_product().cbrt() * 0.45).clamp(0.06, 1.2);
            shapes::lumpy(tris, self.lumpy.min(1.0) * feature * 0.35, feature, seed)
        } else {
            tris
        }
    }

    fn material(&self, color: Vec3) -> glb::Material {
        glb::Material {
            color,
            surface: self.surface,
            roughness: self
                .roughness
                .unwrap_or(self.surface.roughness())
                .clamp(0.03, 1.0),
            metallic: self
                .metallic
                .unwrap_or(self.surface.metallic())
                .clamp(0.0, 1.0),
            glow: self.glow.clamp(0.0, 50.0),
            opacity: self.opacity.unwrap_or(1.0).clamp(0.02, 1.0),
            wear: self.wear.clamp(0.0, 1.0),
            ..Default::default()
        }
    }
}

/// One copy of a part in its place.
pub struct Placed {
    part: usize,
    matrix: Mat4,
    flip: bool,
}

fn place(parts: &[Part]) -> Vec<Placed> {
    let mut out = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let r = part.rotation * std::f32::consts::PI / 180.0;
        let own = Mat4::from_rotation_translation(
            Quat::from_euler(EulerRot::YXZ, r.y, r.x, r.z),
            part.position,
        );
        let repeat = part.repeat.unwrap_or(Repeat {
            count: 1,
            step: Vec3::ZERO,
            turn: 0.0,
        });
        for i in 0..repeat.count.clamp(1, 200) {
            let i = i as f32;
            let matrix = Mat4::from_rotation_y((repeat.turn * i).to_radians())
                * Mat4::from_translation(repeat.step * i)
                * own;
            out.push(Placed {
                part: index,
                matrix,
                flip: false,
            });
            let mirror = match part.mirror.as_str() {
                "x" => Vec3::new(-1.0, 1.0, 1.0),
                "z" => Vec3::new(1.0, 1.0, -1.0),
                _ => continue,
            };
            out.push(Placed {
                part: index,
                matrix: Mat4::from_scale(mirror) * matrix,
                flip: true,
            });
        }
    }
    out
}

/// Rough radius of the finished model, to point the camera at it from the start.
pub fn radius(parts: &[Part]) -> Result<f32> {
    for part in parts {
        part.check()?;
    }
    let (lo, hi) = place(parts)
        .iter()
        .fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| {
            let half = Vec3::splat(block_size(&parts[p.part]).length() * 0.35);
            let at = p.matrix.transform_point3(Vec3::ZERO);
            (lo.min(at - half), hi.max(at + half))
        });
    Ok(if lo.cmple(hi).all() {
        (hi - lo).length() * 0.5
    } else {
        2.0
    })
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub parts: usize,
    pub triangles: usize,
    pub low: Vec3,
    pub high: Vec3,
    /// Parts that touch nothing that stands on the ground.
    pub loose: Vec<String>,
}

pub struct Progress {
    pub step: usize,
    pub detail: String,
    /// Share of the whole work.
    pub done: f32,
    /// False if the step had nothing to do.
    pub needed: bool,
    pub mesh: Option<ImportedMesh>,
}

pub enum Update {
    Progress(Progress),
    Finished {
        glb: Vec<u8>,
        mesh: Box<ImportedMesh>,
        report: Report,
    },
    Failed(String),
}

pub struct Forge {
    updates: Receiver<Update>,
    cancel: Arc<AtomicBool>,
}

impl Forge {
    pub fn start(parts: Vec<Part>) -> Result<Self> {
        ensure!(!parts.is_empty(), "a model needs at least one part");
        for part in &parts {
            part.check()?;
        }
        let placed = place(&parts);
        ensure!(
            placed.len() <= MAX_PARTS,
            "{} parts with all copies; at most {MAX_PARTS} are possible",
            placed.len()
        );
        // A short queue keeps the work in step with what the user sees.
        let (send, updates) = sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        std::thread::Builder::new()
            .name("Cairn model builder".into())
            .spawn(move || {
                let builder = Builder {
                    parts,
                    placed,
                    send,
                    stop,
                };
                if let Err(e) = builder.run()
                    && !builder.stop.load(Ordering::Relaxed)
                {
                    let _ = builder.send.send(Update::Failed(format!("{e:#}")));
                }
            })?;
        Ok(Self { updates, cancel })
    }

    pub fn next(&self) -> Option<Update> {
        match self.updates.try_recv() {
            Ok(update) => Some(update),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Update::Failed("the builder stopped".into())),
        }
    }
}

impl Drop for Forge {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

struct Builder {
    parts: Vec<Part>,
    placed: Vec<Placed>,
    send: SyncSender<Update>,
    stop: Arc<AtomicBool>,
}

/// Rounds of one step that the user can tell apart.
fn chunks(count: usize, rounds: usize) -> Vec<usize> {
    let rounds = rounds.min(count).max(1);
    (1..=rounds).map(|i| count * i / rounds).collect()
}

impl Builder {
    fn tell(
        &self,
        step: usize,
        part: f32,
        detail: String,
        mesh: Option<&[u8]>,
        needed: bool,
    ) -> Result<()> {
        ensure!(!self.stop.load(Ordering::Relaxed), "stopped");
        let mesh = mesh.map(|glb| import_gltf_bytes(glb, None)).transpose()?;
        let progress = Progress {
            step,
            detail,
            done: (step as f32 + part) / STEPS.len() as f32,
            needed,
            mesh,
        };
        if self.send.send(Update::Progress(progress)).is_err() {
            bail!("stopped");
        }
        Ok(())
    }

    /// Shapes of all parts. Counts every copy as it goes, so that a model that is too large is
    /// refused before it fills the memory.
    fn tessellate(&self, shape: impl Fn(&Part, usize) -> Vec<Tri>) -> Result<Vec<Vec<Tri>>> {
        let mut copies = vec![0; self.parts.len()];
        for p in &self.placed {
            copies[p.part] += 1;
        }
        let mut total = 0;
        let mut out = Vec::with_capacity(self.parts.len());
        for (i, part) in self.parts.iter().enumerate() {
            let tris = shape(part, i);
            total += tris.len() * copies[i];
            ensure!(
                total <= MAX_TRIANGLES,
                "more than {MAX_TRIANGLES} triangles; use fewer copies, fewer points or less `lumpy`"
            );
            out.push(tris);
        }
        Ok(out)
    }

    fn run(&self) -> Result<()> {
        let total = self.placed.len();
        let clay = glb::Material {
            color: CLAY,
            roughness: 0.8,
            ..Default::default()
        };
        let blocks: Vec<Vec<Tri>> = self
            .parts
            .iter()
            .map(|p| shapes::cuboid(block_size(p), 0.0))
            .collect();
        let bare = self.tessellate(|p, _| p.shape(false, 0.0))?;
        let empty = self.parts.iter().zip(&bare).find(|(_, t)| t.is_empty());
        ensure!(
            empty.is_none(),
            "{}: these points enclose no area",
            empty.unwrap().0.name
        );

        for n in chunks(total, 6) {
            let list = self.placed[..n].iter().map(|p| (p, &blocks[p.part][..], 0));
            let glb = glb::write(list, std::slice::from_ref(&clay), false)?;
            self.tell(
                0,
                n as f32 / total as f32,
                format!("{n} of {total} blocks"),
                Some(&glb),
                true,
            )?;
        }
        for n in chunks(total, 22) {
            let list = self.placed.iter().enumerate().map(|(i, p)| {
                let source = if i < n { &bare } else { &blocks };
                (p, &source[p.part][..], 0)
            });
            let glb = glb::write(list, std::slice::from_ref(&clay), false)?;
            let name = &self.parts[self.placed[n - 1].part].name;
            let detail = if name.is_empty() {
                format!("{n} of {total}")
            } else {
                format!("{name}, {n} of {total}")
            };
            self.tell(1, n as f32 / total as f32, detail, Some(&glb), true)?;
        }

        let soft = self
            .parts
            .iter()
            .filter(|p| p.bevel > 0.0 || p.lumpy > 0.0)
            .count();
        let finished = self.tessellate(|p, i| p.shape(true, i as f32 * 3.7))?;
        let triangles: usize = self.placed.iter().map(|p| finished[p.part].len()).sum();
        if soft == 0 {
            self.tell(2, 1.0, "Nothing to round".into(), None, false)?;
        }
        for n in if soft == 0 { vec![] } else { chunks(total, 5) } {
            let list = self.placed.iter().enumerate().map(|(i, p)| {
                let source = if i < n { &finished } else { &bare };
                (p, &source[p.part][..], 0)
            });
            let glb = glb::write(list, std::slice::from_ref(&clay), false)?;
            self.tell(
                2,
                n as f32 / total as f32,
                format!("{soft} soft parts"),
                Some(&glb),
                true,
            )?;
        }

        // Material 0 is the clay of everything that has no paint yet.
        let mut materials = vec![clay];
        let mut paint_of = Vec::new();
        for part in &self.parts {
            let own = part.material(part.linear_color()?);
            let at = materials.iter().skip(1).position(|m| *m == own);
            paint_of.push(at.map_or_else(
                || {
                    materials.push(own);
                    materials.len() - 1
                },
                |i| i + 1,
            ));
        }
        for material in materials.iter_mut() {
            material.prepare(false)?;
        }
        let paint = |limit: usize, materials: &[glb::Material]| {
            let list = self.placed.iter().map(|p| {
                let m = paint_of[p.part];
                (p, &finished[p.part][..], if m <= limit { m } else { 0 })
            });
            glb::write(list, materials, true)
        };
        let colors = materials.len() - 1;
        for n in chunks(colors, 10) {
            let glb = paint(n, &materials)?;
            self.tell(
                3,
                n as f32 / colors as f32,
                format!("{n} of {colors} materials"),
                Some(&glb),
                true,
            )?;
        }
        if materials.iter().any(|m| m.wear > 0.0) {
            for material in materials.iter_mut() {
                material.prepare(true)?;
            }
            self.tell(
                4,
                1.0,
                "Dirt and wear".into(),
                Some(&paint(colors, &materials)?),
                true,
            )?;
        } else {
            self.tell(4, 1.0, "Meant to look new".into(), None, false)?;
        }

        let report = self.inspect(&finished, triangles);
        let found = match report.loose.len() {
            0 => format!("{triangles} triangles, all parts connected"),
            n => format!("{triangles} triangles, {n} loose parts"),
        };
        self.tell(5, 1.0, found, None, true)?;
        let glb = paint(colors, &materials)?;
        let mesh = Box::new(import_gltf_bytes(&glb, None)?);
        let _ = self.send.send(Update::Finished { glb, mesh, report });
        Ok(())
    }

    fn inspect(&self, shapes: &[Vec<Tri>], triangles: usize) -> Report {
        let boxes: Vec<(Vec3, Vec3)> = self
            .placed
            .iter()
            .map(|p| {
                shapes[p.part]
                    .iter()
                    .flatten()
                    .fold((Vec3::MAX, Vec3::MIN), |(lo, hi), (v, _)| {
                        let v = p.matrix.transform_point3(*v);
                        (lo.min(v), hi.max(v))
                    })
            })
            .collect();
        let (low, high) = boxes.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), b| {
            (lo.min(b.0), hi.max(b.1))
        });
        let near = 0.02 + (high - low).max_element() * 0.003;
        let mut held: Vec<bool> = boxes.iter().map(|b| b.0.y <= low.y + near).collect();
        let mut queue: Vec<usize> = (0..boxes.len()).filter(|i| held[*i]).collect();
        while let Some(i) = queue.pop() {
            for j in 0..boxes.len() {
                let touch = (boxes[i].0 - near).cmple(boxes[j].1).all()
                    && (boxes[i].1 + near).cmpge(boxes[j].0).all();
                if !held[j] && touch {
                    held[j] = true;
                    queue.push(j);
                }
            }
        }
        let mut loose: Vec<String> = Vec::new();
        for (placed, _) in self.placed.iter().zip(&held).filter(|(_, h)| !**h) {
            let name = &self.parts[placed.part].name;
            let name = if name.is_empty() {
                format!("part {}", placed.part + 1)
            } else {
                name.clone()
            };
            if !loose.contains(&name) {
                loose.push(name);
            }
        }
        Report {
            parts: self.placed.len(),
            triangles,
            low,
            high,
            loose,
        }
    }
}

/// Outlines have their own extent, so `size` does not describe their block.
fn block_size(part: &Part) -> Vec3 {
    let (lo, hi) = part
        .points
        .iter()
        .fold((Vec2::MAX, Vec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    match part.shape {
        Shape::Extrude => (hi - lo).extend(part.size.z).max(Vec3::splat(0.005)),
        Shape::Lathe => Vec3::new(2.0 * hi.x, hi.y - lo.y, 2.0 * hi.x).max(Vec3::splat(0.005)),
        _ => part.size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn build(parts: serde_json::Value) -> Result<(Vec<Progress>, Vec<u8>, Report)> {
        let forge = Forge::start(serde_json::from_value(parts)?)?;
        let mut steps = Vec::new();
        for update in forge.updates.iter() {
            match update {
                Update::Progress(p) => steps.push(p),
                Update::Finished { glb, mesh, report } => {
                    assert_eq!(mesh.indices.len() / 3, report.triangles);
                    return Ok((steps, glb, report));
                }
                Update::Failed(e) => bail!(e),
            }
        }
        bail!("no result")
    }

    #[test]
    fn oversized_requests_fail_before_anything_is_shown() {
        // 200 copies of a profile with 200 points: each part is valid, the sum is not.
        let points: Vec<[f32; 2]> = (0..200).map(|i| [1.0, i as f32 * 0.01]).collect();
        let parts = serde_json::json!([{
            "shape": "lathe", "size": [2, 2, 2], "points": points,
            "repeat": {"count": 200, "step": [3, 0, 0]},
        }]);
        let forge = Forge::start(serde_json::from_value(parts).unwrap()).unwrap();
        let first = loop {
            if let Some(update) = forge.next() {
                break update;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        assert!(matches!(first, Update::Failed(text) if text.contains("triangles")));
        for part in [
            serde_json::json!({"shape": "box", "size": [1, 1, 1], "repeat": {"count": 9, "step": [1e38, 0, 0]}}),
            serde_json::json!({"shape": "box", "size": [1, 1, 1], "repeat": {"count": 9, "turn": 1e38}}),
            serde_json::json!({"shape": "box", "size": [1, 1, 1], "position": [0, 1e30, 0]}),
        ] {
            let parts: Vec<Part> = vec![serde_json::from_value(part).unwrap()];
            assert!(radius(&parts).is_err() && Forge::start(parts).is_err());
        }
    }

    #[test]
    fn a_small_house_goes_through_every_step() {
        let (steps, glb, report) = build(json!([
            {"name": "walls", "shape": "box", "size": [4, 2.5, 3], "position": [0, 1.25, 0],
             "color": "#b03a2e", "surface": "brick", "bevel": 0.03, "wear": 0.4},
            {"name": "roof", "shape": "prism", "size": [4.6, 1.6, 3.6], "position": [0, 3.3, 0],
             "color": [0.9, 0.9, 0.95], "surface": "snow", "lumpy": 0.3},
            {"name": "post", "shape": "cylinder", "size": [0.1, 1, 0.1], "position": [2.5, 0.5, 2],
             "surface": "wood", "repeat": {"count": 4, "step": [0, 0, -1]}, "mirror": "x"},
            {"name": "cloud", "shape": "sphere", "size": [1, 1, 1], "position": [0, 9, 0]}
        ]))
        .unwrap();
        assert!(glb.starts_with(b"glTF"));
        assert_eq!((report.parts, report.loose), (11, vec!["cloud".to_owned()]));
        assert!(report.low.y.abs() < 0.02);
        let seen: std::collections::BTreeSet<_> = steps.iter().map(|s| s.step).collect();
        assert!(seen.into_iter().eq(0..6));
        assert!(steps.iter().all(|s| s.needed));
        assert!(steps.windows(2).all(|w| w[0].done <= w[1].done));
    }

    #[test]
    fn steps_without_work_are_marked_and_bad_parts_are_named() {
        let (steps, ..) = build(json!([{"shape": "box", "size": [1, 1, 1]}])).unwrap();
        let idle: Vec<_> = steps.iter().filter(|s| !s.needed).map(|s| s.step).collect();
        assert_eq!(idle, [2, 4]);
        for (parts, reason) in [
            (json!([]), "at least one part"),
            (
                json!([{"name": "lid", "shape": "box", "size": [1, 0, 1]}]),
                "lid",
            ),
            (
                json!([{"name": "gear", "shape": "extrude", "size": [1, 1, 1]}]),
                "gear",
            ),
            (
                json!([{"name": "red", "shape": "box", "size": [1, 1, 1], "color": "red"}]),
                "red",
            ),
            (
                json!([{"shape": "box", "size": [1, 1, 1], "colour": "#ffffff"}]),
                "colour",
            ),
        ] {
            let error = format!("{:#}", build(parts).err().unwrap());
            assert!(error.contains(reason), "{error}");
        }
    }
}
