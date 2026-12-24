//! Camera-position sampling of authored post-process volumes.
//! Scene entities remain the only source of truth; no mutable per-camera state.
use crate::Scene;
use cairn_components::comp_post_process::PostProcessSettings;
use glam::Vec3;
impl Scene {
    /// Returns None when no volume contributes, preserving the caller's original rendering.
    /// Volumes blend from low to high priority. Equal-priority local volumes layer over global
    /// volumes; ID breaks remaining ties without depending on entity storage order.
    /// Bounds and falloff are in world units; a parent affects the center, not the shape axes.
    pub fn camera_post_process(
        &self,
        camera_position: Vec3,
        mut base: PostProcessSettings,
    ) -> Option<PostProcessSettings> {
        if !camera_position.is_finite() {
            return None;
        }
        let mut active: Vec<(i32, bool, u64, f32, PostProcessSettings)> = self
            .entities
            .iter()
            .filter_map(|entity| {
                let source = entity.post_process_volume.as_ref()?;
                if !source.enabled || !self.is_effectively_visible(entity.id) {
                    return None;
                }
                if !source.weight.is_finite() {
                    return None;
                }
                let mut v = source.clone();
                v.sanitize();
                let center = if v.is_global() {
                    Vec3::ZERO
                } else {
                    self.world_position(entity.id)
                };
                let w = v.compute_blend_weight(center, camera_position);
                if w > 0.0 {
                    Some((v.priority, v.is_local(), entity.id, w, v.settings))
                } else {
                    None
                }
            })
            .collect();
        if active.is_empty() {
            return None;
        }
        active.sort_by_key(|(priority, local, id, _, _)| (*priority, *local, *id));
        base.sanitize();
        for (_, _, _, weight, settings) in active {
            base = base.lerp(&settings, weight);
        }
        base.sanitize();
        Some(base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_components::comp_post_process::{PostProcessVolumeComponent, PostProcessVolumeShape};
    fn base() -> PostProcessSettings {
        PostProcessSettings {
            bloom_intensity: 0.0,
            ..Default::default()
        }
    }
    fn volume(
        scene: &mut Scene,
        at: Vec3,
        parent: Option<u64>,
        v: PostProcessVolumeComponent,
    ) -> u64 {
        let id = scene.add_empty("Volume", parent);
        let ent = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
        ent.position = at;
        ent.post_process_volume = Some(v);
        id
    }
    fn exposure(ev: f32) -> PostProcessSettings {
        PostProcessSettings {
            exposure: ev,
            ..base()
        }
    }
    #[test]
    fn global_fallback_local_fade_overlaps_and_stable_order() {
        let mut s = Scene::default_demo();
        s.entities.clear();
        // Allocate local first to prove globals are applied first at equal priority.
        volume(
            &mut s,
            Vec3::ZERO,
            None,
            PostProcessVolumeComponent::new_sphere(2., 2., 0, exposure(-1.)),
        );
        volume(
            &mut s,
            Vec3::ZERO,
            None,
            PostProcessVolumeComponent::new_global(0, exposure(1.)),
        );
        let evaluate = |scene: &Scene, p: f32| {
            scene
                .camera_post_process(Vec3::new(p, 0., 0.), base())
                .unwrap()
                .exposure
        };
        assert_eq!(evaluate(&s, 0.), -1.);
        assert_eq!(evaluate(&s, 3.), 0.);
        assert_eq!(evaluate(&s, 4.), 1.);
        assert_eq!(evaluate(&s, 100.), 1.);
        let mut higher = PostProcessVolumeComponent::new_box(Vec3::ONE, 0.0, 7, exposure(3.));
        higher.weight = 0.5;
        let high = volume(&mut s, Vec3::ZERO, None, higher);
        assert_eq!(evaluate(&s, 0.), 1.);
        s.entities.reverse();
        assert_eq!(evaluate(&s, 0.), 1.);
        s.entities
            .iter_mut()
            .find(|e| e.id == high)
            .unwrap()
            .visible = false;
        assert_eq!(evaluate(&s, 0.), -1.);
    }
    #[test]
    fn hierarchy_center_and_no_effect_outside() {
        let mut s = Scene::default_demo();
        let p = s.add_empty("Volume parent", None);
        s.entities.iter_mut().find(|e| e.id == p).unwrap().position = Vec3::X * 8.;
        let id = volume(
            &mut s,
            Vec3::X * 2.,
            Some(p),
            PostProcessVolumeComponent::new_box(Vec3::ONE, 2., 0, exposure(2.)),
        );
        assert!(s.camera_post_process(Vec3::ZERO, base()).is_none());
        let blended = s.camera_post_process(Vec3::X * 12., base()).unwrap();
        assert_eq!(blended.exposure, 1.);
        s.entities.iter_mut().find(|e| e.id == p).unwrap().visible = false;
        assert!(s.camera_post_process(Vec3::X * 10., base()).is_none());
        let e = s.entities.iter().find(|e| e.id == id).unwrap();
        assert!(matches!(
            e.post_process_volume.as_ref().unwrap().shape,
            PostProcessVolumeShape::Box { .. }
        ));
    }
    #[test]
    fn legacy_json_has_no_implicit_volume_and_roundtrip_retains_authored() {
        use crate::next_38_save_migrations::{ReadPolicy, decode, encode};
        let scene = Scene::default_demo();
        let old_json = serde_json::to_value(&scene).unwrap();
        assert!(
            old_json["entities"]
                .as_array()
                .unwrap()
                .iter()
                .all(|e| e.get("post_process_volume").is_none())
        );
        let mut restored = decode(
            &serde_json::to_vec(&old_json).unwrap(),
            ReadPolicy::AllowLegacy,
        )
        .unwrap()
        .scene;
        assert_eq!(restored.camera_post_process(Vec3::ZERO, base()), None);
        let id = volume(
            &mut restored,
            Vec3::ZERO,
            None,
            PostProcessVolumeComponent::new_global(12, exposure(-2.)),
        );
        let bytes = encode(&restored).unwrap();
        let roundtrip = decode(&bytes, ReadPolicy::RequireChecksum).unwrap().scene;
        assert_eq!(
            roundtrip
                .entities
                .iter()
                .find(|e| e.id == id)
                .unwrap()
                .post_process_volume,
            restored
                .entities
                .iter()
                .find(|e| e.id == id)
                .unwrap()
                .post_process_volume
        );
    }
    #[test]
    fn malformed_values_do_not_pollute_camera_uniforms() {
        let mut s = Scene::default_demo();
        let mut v = PostProcessVolumeComponent::default();
        v.settings.exposure = f32::NAN;
        v.settings.bloom_intensity = f32::INFINITY;
        volume(&mut s, Vec3::ZERO, None, v.clone());
        let sampled = s.camera_post_process(Vec3::ZERO, base()).unwrap();
        assert!(sampled.exposure.is_finite() && sampled.bloom_intensity.is_finite());
        assert!(
            s.camera_post_process(Vec3::splat(f32::NAN), base())
                .is_none()
        );
        v.weight = f32::NAN;
        volume(&mut s, Vec3::ZERO, None, v);
        assert!(
            s.camera_post_process(Vec3::ZERO, base())
                .unwrap()
                .bloom_intensity
                .is_finite()
        );
    }
}
