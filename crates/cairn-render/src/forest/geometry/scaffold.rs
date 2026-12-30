//! Lower scaffolds from the actual stem centrelines. The camera, all shadow
//! cascades and the mirror use one persistent live / bare / shed decision.
use super::*;

pub(super) struct Bud {
    joint: Vec3,
    direction: Vec3,
    span: f32,
    pigment: f32,
    key: i32,
    tag: f32,
}

impl Mesh {
    // Two forks with a different habit per species. Only the near templates
    // carry them. Each uses 12 trunk, 4 twig and 8 cluster triangles.
    pub(super) fn scaffolds(&mut self, family: usize) -> Vec<Bud> {
        let roots = [
            [[0.020, 0.217, 0.014], [0.036, 0.295, 0.038]],
            [[0.0099, 0.2376, 0.0111], [0.0136, 0.3169, 0.0118]],
            [[0.0026, 0.2242, -0.001], [0.0035, 0.2989, -0.0033]],
        ];
        let mut buds = Vec::with_capacity(8);
        for (i, p) in roots[family].into_iter().enumerate() {
            let root = Vec3::from(p);
            let r = |salt| noise(family as i32, i as i32, salt);
            let angle = 2.52 * i as f32 + 0.94 * r(94) - 0.16;
            let dir = Vec3::new(angle.cos(), 0., angle.sin());
            let side = dir.cross(Vec3::Y);
            let length = [0.216, 0.184, 0.127][family] * (0.84 + 0.29 * r(716));
            let lift = [0.36, 0.18, 0.79][family] + 0.26 * r(761);
            let elbow =
                root + (dir * 0.43 + side * 0.076 + Vec3::Y * (0.21 + 0.42 * lift)) * length;
            let tip = elbow + (dir * 0.57 - side * 0.14 + Vec3::Y * (lift - 0.42)) * length;
            let outside = elbow + (dir * 0.21 + side * 0.49 + Vec3::Y * (lift - 0.31)) * length;
            let guide = tip + (dir * 0.21 + side * 0.21 + Vec3::Y * (lift - 0.18)) * length;
            let start = self.vertices.len();
            self.fork(root, elbow, tip, length * 0.021);
            self.twig(elbow, outside, length * 0.009, -1.);
            self.twig(tip, guide, length * 0.006, -1.);
            // Positive ranges [3,4], [5,6] on permanent wood. Negative
            // values carry the same limb identity and the shoot fade rank.
            let marker = 3. + 2. * i as f32;
            for v in &mut self.vertices[start..] {
                v.tint[1] += marker;
            }
            for (p, parent) in [(elbow, root), (outside, elbow), (tip, elbow), (guide, tip)] {
                let key = 8000 + buds.len() as i32;
                let bud = Bud {
                    joint: p,
                    direction: p - parent,
                    span: length * (0.42 + 0.20 * noise(key, 55, 936)),
                    pigment: 0.68 + 0.38 * noise(key, 912, 801),
                    key,
                    tag: -marker - noise(key, 327, 67),
                };
                let begin = self.vertices.len();
                self.bough(p, bud.direction, bud.span, key, family, bud.pigment);
                for v in &mut self.vertices[begin..] {
                    v.tint[1] = bud.tag;
                }
                buds.push(bud);
            }
        }
        buds
    }

    pub(super) fn scaffold_shoots(
        &mut self,
        family: usize,
        tips: Vec<Bud>,
        bands: &mut Vec<(f32, Range<u32>)>,
    ) {
        for bud in tips {
            let start = self.indices.len() as u32;
            let first = self.vertices.len();
            self.leader(
                bud.joint,
                bud.direction,
                bud.span,
                bud.pigment,
                bud.key,
                family,
            );
            for v in &mut self.vertices[first..] {
                v.tint[1] = bud.tag;
            }
            bands.push((bud.joint.y, start..self.indices.len() as u32));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_forks_carry_matched_buds_and_connected_stems() {
        for family in [BROAD, SILVER, ASPEN] {
            let mut mesh = Mesh::default();
            let buds = mesh.scaffolds(family);
            assert_eq!(buds.len(), 8);
            assert_eq!(mesh.indices.len(), 48 * 3);
            // The same whole limb must disappear in the beauty, shadow
            // and mirror draws. A triangle must never span two tags.
            for (limb, group) in mesh.indices.as_chunks::<{ 24 * 3 }>().0.iter().enumerate() {
                let code = 3. + 2. * limb as f32;
                for (i, &id) in group.iter().enumerate() {
                    let v = mesh.vertices[id as usize];
                    if i < 16 * 3 {
                        assert!(v.uv_kind[2] < 0. && (code..=code + 1.).contains(&v.tint[1]));
                    } else {
                        let bud = &buds[limb * 4 + (i - 48) / 6];
                        assert_eq!(v.tint[1], bud.tag);
                        assert!((-code - 1. ..=-code).contains(&bud.tag));
                    }
                }
                // Compare the tip, not just the tag, with each card's hinge.
                for (i, card) in group[48..].as_chunks::<6>().0.iter().enumerate() {
                    let point = |id: u32| Vec3::from(mesh.vertices[id as usize].position);
                    let hinge = (point(card[1]) + point(card[2])) * 0.5;
                    assert!(hinge.distance(buds[limb * 4 + i].joint) < 1e-6);
                    assert!(
                        group[..48]
                            .iter()
                            .any(|&id| point(id).distance(hinge) < 0.004)
                    );
                }
            }
        }
    }

    #[test]
    fn close_shoots_keep_the_sky_access_of_their_own_cluster() {
        let mut mesh = Mesh::default();
        mesh.templates();
        for tree in &mesh.families {
            let mut levels = std::collections::HashMap::new();
            for tri in mesh.indices[tree.near.start as usize..tree.near.end as usize]
                .as_chunks::<3>()
                .0
            {
                let first = tri[0] as usize;
                let v = mesh.vertices[first];
                if !matches!(v.uv_kind, [0., 1., 0. | 7.]) {
                    continue;
                }
                let mut sky = 0.;
                for corner in &mesh.vertices[first..first + 4] {
                    let light = corner.tint[2] as u32;
                    let level = |n: u32| ((light >> (4 * n)) & 15) as f32;
                    sky += 52. * level(1) + 12. * (level(0) + level(2) + level(3) + level(5));
                }
                levels.insert(v.tint[1].to_bits(), (sky * 63. / 6000.).round());
            }
            assert!(levels.values().any(|&x| x <= 19.));
            assert!(levels.values().any(|&x| x >= 40.));
            for &id in &mesh.indices[tree.sprigs.start as usize..tree.sprigs.end as usize] {
                let v = mesh.vertices[id as usize];
                if matches!(v.uv_kind[2], 18. | 19. | 27.) {
                    let expected = levels[&v.tint[1].to_bits()];
                    assert_eq!(expected, v.tint[2].floor());
                }
            }
        }
    }
}
