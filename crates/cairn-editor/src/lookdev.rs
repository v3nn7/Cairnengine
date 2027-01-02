//! Edit scene lighting as one undoable tool, keeping the scene itself authoritative.
use cairn_scene::Scene;
use glam::Vec3;
use rimgui::{Context, DrawFlags, Vec2, im_col32 as c};
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub sun: [f32; 3],
    pub ambient: [f32; 3],
    pub sky: [f32; 3],
    pub direction: Vec3,
    pub night: f32,
    pub clear_air: f32,
    pub bounce_light: Option<f32>,
    pub snow: Option<cairn_scene::Snow>,
}
impl Look {
    pub fn from_scene(scene: &Scene) -> Self {
        Self {
            sun: scene.sun_color,
            ambient: scene.ambient_color,
            sky: scene.sky_color,
            direction: scene.sun_direction,
            night: scene.night,
            clear_air: scene.clear_air,
            bounce_light: scene.bounce_light,
            snow: scene.snow,
        }
    }
    pub fn write(self, scene: &mut Scene) {
        scene.sun_color = self.sun;
        scene.ambient_color = self.ambient;
        scene.sky_color = self.sky;
        scene.sun_direction = self.direction;
        scene.night = self.night;
        scene.clear_air = self.clear_air;
        scene.bounce_light = self.bounce_light;
        scene.snow = self.snow;
    }
    pub fn angles(self) -> (f32, f32) {
        let dir = self.direction.try_normalize().unwrap_or(Vec3::NEG_Y);
        (
            dir.z.atan2(dir.x).to_degrees().rem_euclid(360.0),
            (-dir.y).clamp(-1.0, 1.0).asin().to_degrees(),
        )
    }
    pub fn direct(&mut self, az: f32, el: f32) {
        let (az, el) = (az.to_radians(), el.to_radians());
        self.direction = Vec3::new(az.cos() * el.cos(), -el.sin(), az.sin() * el.cos()).normalize();
    }
    pub fn preset(i: usize) -> Self {
        let (sun, ambient, sky, az, el) = match i {
            0 => (
                [1., 0.98, 0.94],
                [0.16, 0.19, 0.24],
                [0.10, 0.14, 0.20],
                215.,
                68.,
            ),
            1 => (
                [1., 0.72, 0.42],
                [0.18, 0.14, 0.18],
                [0.16, 0.10, 0.11],
                255.,
                16.,
            ),
            _ => (
                [0.58, 0.68, 0.95],
                [0.08, 0.10, 0.16],
                [0.04, 0.05, 0.09],
                300.,
                12.,
            ),
        };
        let mut r = Self {
            night: 0.,
            clear_air: 0.,
            bounce_light: None,
            snow: None,
            sun,
            ambient,
            sky,
            direction: Vec3::NEG_Y,
        };
        r.direct(az, el);
        r
    }
}
/// A schematic driven by the current scene, not a second render or a static illustration.
pub fn compass(ctx: &mut Context, look: Look) {
    let p = ctx.get_cursor_screen_pos();
    let w = ctx.get_content_region_avail().x.max(32.0);
    let h = 110.0;
    let (az, el) = look.angles();
    let atlas = ctx.fonts.clone();
    let dl = ctx.current_draw_list_mut();
    let swatch = |rgb: [f32; 3]| {
        let f =
            |v: f32| ((1.055 * v.clamp(0.0, 1.0).powf(1.0 / 2.4) - 0.055).max(0.0) * 255.0) as u8;
        c(f(rgb[0]), f(rgb[1]), f(rgb[2]), 255)
    };
    let a = |x: f32, y: f32| Vec2::new(p.x + x, p.y + y);
    dl.add_rect_filled_ex(p, a(w, h), c(17, 24, 31, 255), 5.0, DrawFlags::NONE);
    dl.add_text_with_atlas(
        &atlas,
        a(12.0, 8.0),
        c(172, 190, 204, 255),
        "SUN / WORLD SPACE",
    );
    let cx = w * 0.5;
    let cy = 66.0;
    let rx = (w * 0.3).min(63.0);
    let ry = 18.0;
    let curve = (0..=48)
        .map(|i| {
            let v = i as f32 * std::f32::consts::TAU / 48.0;
            a(cx + rx * v.cos(), cy + ry * v.sin())
        })
        .collect::<Vec<_>>();
    dl.add_polyline(&curve, c(60, 82, 92, 255), DrawFlags::NONE, 1.2);
    dl.add_line(a(cx - rx, cy), a(cx + rx, cy), c(50, 66, 79, 255), 1.0);
    dl.add_line(a(cx, cy - ry), a(cx, cy + ry), c(50, 66, 79, 255), 1.0);
    let r = el.to_radians().cos();
    let fx = cx - rx * r * az.to_radians().cos();
    let fy = cy - ry * r * az.to_radians().sin();
    let tip = a(fx, fy - 24.0 * el.to_radians().sin());
    dl.add_line(a(cx, cy), a(fx, fy), c(100, 136, 137, 255), 1.4);
    dl.add_line(a(fx, fy), tip, c(104, 144, 141, 255), 1.2);
    dl.add_line(a(cx, cy), tip, swatch(look.sun), 1.7);
    dl.add_circle(tip, 7.0, swatch(look.sun));
    dl.add_circle_filled(tip, 3.8, swatch(look.sun));
    dl.add_circle_filled(a(cx, cy), 2.5, c(149, 173, 186, 255));
    dl.add_text_with_atlas(
        &atlas,
        a(12.0, 89.0),
        c(224, 231, 236, 255),
        &format!("Az {:.0}°   /   El {:.0}°", az, el),
    );
    for (i, color) in [look.sky, look.ambient, look.sun].into_iter().enumerate() {
        dl.add_rect_filled_ex(
            a(w - 59.0 + i as f32 * 15.0, 91.0),
            a(w - 48.0 + i as f32 * 15.0, 102.0),
            swatch(color),
            2.0,
            DrawFlags::NONE,
        );
    }
    ctx.dummy(Vec2::new(w, h));
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn authored_direction_round_trips() {
        let mut look = Look::from_scene(&Scene::default_demo());
        for (az, el) in [(12., 65.), (340., -25.), (75., 0.)] {
            look.direct(az, el);
            let (a, b) = look.angles();
            assert!((az - a).abs() < 0.001 && (el - b).abs() < 0.001);
        }
    }
    #[test]
    fn presets_write_direction_and_colors_and_can_be_reversed() {
        let mut scene = Scene::default_demo();
        let before = Look::from_scene(&scene);
        let noon = Look::preset(0);
        noon.write(&mut scene);
        let sunset = Look::preset(1);
        sunset.write(&mut scene);
        assert!(scene.sun_direction.distance(noon.direction) > 0.3);
        assert_eq!(Look::from_scene(&scene), sunset);
        before.write(&mut scene);
        assert_eq!(Look::from_scene(&scene), before);
    }
}
