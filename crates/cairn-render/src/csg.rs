//! Plane-based polygon splitting, winding validation, and convex box CSG helpers.
//!
//! All geometry routines assume right-handed coordinates and counter-clockwise
//! (CCW) front-facing winding when viewed from the direction of a polygon's
//! outward normal.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Default geometric tolerance used for plane classification and vertex merging.
pub const DEFAULT_EPSILON: f32 = 1e-5;

/// Classification of a point relative to an oriented [`Plane`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PointSide {
    /// Strictly in front of the plane (`signed_distance > eps`).
    Front,
    /// Strictly behind the plane (`signed_distance < -eps`).
    Back,
    /// Within `eps` of the plane.
    OnPlane,
}

/// Classification of a [`Polygon`] relative to an oriented [`Plane`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PolygonClassification {
    /// All vertices lie on the plane and the polygon normal aligns with the plane normal.
    CoplanarFront,
    /// All vertices lie on the plane and the polygon normal opposes the plane normal.
    CoplanarBack,
    /// All non-coplanar vertices lie in front of the plane.
    Front,
    /// All non-coplanar vertices lie behind the plane.
    Back,
    /// Vertices lie strictly on both sides of the plane.
    Spanning,
}

/// An oriented plane defined by a unit normal and signed distance from the origin.
///
/// A point `p` lies on the plane when `normal.dot(p) - distance == 0.0`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Plane {
    /// Unit-length plane normal pointing toward the front half-space.
    pub normal: Vec3,
    /// Signed offset from the origin along `normal`.
    pub distance: f32,
}

impl Plane {
    /// Creates a plane from a normal vector and signed distance, normalizing the normal.
    ///
    /// Returns `None` if `normal` is zero-length or non-finite, or if `distance` is non-finite.
    pub fn new(normal: Vec3, distance: f32) -> Option<Self> {
        if !normal.is_finite() || !distance.is_finite() {
            return None;
        }
        let len = normal.length();
        if len <= f32::EPSILON {
            return None;
        }
        Some(Self {
            normal: normal / len,
            distance: distance / len,
        })
    }

    /// Creates a plane passing through `point` with the given `normal`.
    ///
    /// Returns `None` if `normal` is degenerate or any input is non-finite.
    pub fn from_normal_point(normal: Vec3, point: Vec3) -> Option<Self> {
        if !normal.is_finite() || !point.is_finite() {
            return None;
        }
        let len = normal.length();
        if len <= f32::EPSILON {
            return None;
        }
        let unit = normal / len;
        Some(Self {
            normal: unit,
            distance: unit.dot(point),
        })
    }

    /// Creates a plane from three CCW-ordered points `(a, b, c)`.
    ///
    /// Returns `None` if the points are collinear or contain non-finite coordinates.
    pub fn from_points(a: Vec3, b: Vec3, c: Vec3) -> Option<Self> {
        let normal = (b - a).cross(c - a);
        Self::from_normal_point(normal, a)
    }

    /// Computes the signed distance from the plane to `point`.
    #[inline]
    pub fn signed_distance(&self, point: Vec3) -> f32 {
        self.normal.dot(point) - self.distance
    }

    /// Classifies `point` relative to this plane using tolerance `eps`.
    #[inline]
    pub fn classify_point(&self, point: Vec3, eps: f32) -> PointSide {
        let d = self.signed_distance(point);
        if d > eps {
            PointSide::Front
        } else if d < -eps {
            PointSide::Back
        } else {
            PointSide::OnPlane
        }
    }

    /// Returns a plane with the opposite orientation.
    #[inline]
    pub fn flipped(&self) -> Self {
        Self {
            normal: -self.normal,
            distance: -self.distance,
        }
    }

    /// Returns `true` if `other` represents the same oriented plane within `eps`.
    pub fn approx_eq(&self, other: &Self, eps: f32) -> bool {
        (self.normal.dot(other.normal) - 1.0).abs() <= eps
            && (self.distance - other.distance).abs() <= eps
    }

    /// Intersects the closed line segment `[a, b]` with this plane.
    ///
    /// Returns `Some((point, t))` where `point = a.lerp(b, t)` and `t` is in `[0.0, 1.0]`,
    /// or `None` if the segment is parallel to the plane or does not cross it.
    pub fn intersect_segment(&self, a: Vec3, b: Vec3, eps: f32) -> Option<(Vec3, f32)> {
        let da = self.signed_distance(a);
        let db = self.signed_distance(b);
        let denom = da - db;
        if denom.abs() <= eps {
            return None;
        }
        let t = (da / denom).clamp(0.0, 1.0);
        if (da > eps && db > eps) || (da < -eps && db < -eps) {
            return None;
        }
        Some((a.lerp(b, t), t))
    }
}

/// A planar convex polygon with CCW vertex winding and an optional material tag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Polygon {
    /// Ordered CCW vertices around the polygon perimeter.
    pub vertices: Vec<Vec3>,
    /// Unit outward-facing normal computed from the vertex loop.
    pub normal: Vec3,
    /// Arbitrary material identifier preserved across splits and clips.
    pub material_id: u32,
}

impl Polygon {
    /// Constructs a polygon from `vertices` and a `material_id`.
    ///
    /// Computes the face normal using Newell's method. Returns `None` if fewer than
    /// 3 vertices are provided, any vertex is non-finite, or the polygon has zero area.
    pub fn new(vertices: Vec<Vec3>, material_id: u32) -> Option<Self> {
        if vertices.len() < 3 || vertices.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let normal = compute_newell_normal(&vertices)?;
        Some(Self {
            vertices,
            normal,
            material_id,
        })
    }

    /// Constructs a polygon with `material_id = 0`.
    pub fn from_vertices(vertices: Vec<Vec3>) -> Option<Self> {
        Self::new(vertices, 0)
    }

    /// Returns the supporting [`Plane`] of this polygon.
    pub fn plane(&self) -> Plane {
        Plane {
            normal: self.normal,
            distance: self.normal.dot(self.vertices[0]),
        }
    }

    /// Computes the unsigned surface area of the polygon.
    pub fn area(&self) -> f32 {
        if self.vertices.len() < 3 {
            return 0.0;
        }
        let origin = self.vertices[0];
        let mut cross_sum = Vec3::ZERO;
        for i in 1..self.vertices.len() - 1 {
            let e1 = self.vertices[i] - origin;
            let e2 = self.vertices[i + 1] - origin;
            cross_sum += e1.cross(e2);
        }
        0.5 * cross_sum.length()
    }

    /// Computes the arithmetic centroid of the polygon's vertices.
    pub fn centroid(&self) -> Vec3 {
        if self.vertices.is_empty() {
            return Vec3::ZERO;
        }
        let sum = self
            .vertices
            .iter()
            .copied()
            .fold(Vec3::ZERO, |acc, v| acc + v);
        sum / self.vertices.len() as f32
    }

    /// Returns `true` if the polygon is convex with respect to its normal within `eps`.
    pub fn is_convex(&self, eps: f32) -> bool {
        let n = self.vertices.len();
        if n < 3 {
            return false;
        }
        for i in 0..n {
            let a = self.vertices[i];
            let b = self.vertices[(i + 1) % n];
            let c = self.vertices[(i + 2) % n];
            let cross = (b - a).cross(c - b);
            if cross.dot(self.normal) < -eps {
                return false;
            }
        }
        true
    }

    /// Returns a copy of this polygon with reversed vertex winding and negated normal.
    pub fn flipped(&self) -> Self {
        let mut vertices = self.vertices.clone();
        vertices.reverse();
        Self {
            vertices,
            normal: -self.normal,
            material_id: self.material_id,
        }
    }

    /// Fan-triangulates a convex polygon into triangles with matching winding.
    pub fn triangulate(&self) -> Vec<[Vec3; 3]> {
        if self.vertices.len() < 3 {
            return Vec::new();
        }
        let a = self.vertices[0];
        let mut tris = Vec::with_capacity(self.vertices.len() - 2);
        for i in 1..self.vertices.len() - 1 {
            tris.push([a, self.vertices[i], self.vertices[i + 1]]);
        }
        tris
    }

    /// Removes consecutive duplicate vertices (including wrap-around) within `eps`.
    pub fn dedup_vertices(&mut self, eps: f32) {
        dedup_loop(&mut self.vertices, eps);
    }

    /// Classifies this polygon relative to `plane` using tolerance `eps`.
    pub fn classify_against_plane(&self, plane: &Plane, eps: f32) -> PolygonClassification {
        let mut has_front = false;
        let mut has_back = false;

        for &v in &self.vertices {
            match plane.classify_point(v, eps) {
                PointSide::Front => has_front = true,
                PointSide::Back => has_back = true,
                PointSide::OnPlane => {}
            }
        }

        match (has_front, has_back) {
            (true, true) => PolygonClassification::Spanning,
            (true, false) => PolygonClassification::Front,
            (false, true) => PolygonClassification::Back,
            (false, false) => {
                if self.normal.dot(plane.normal) >= 0.0 {
                    PolygonClassification::CoplanarFront
                } else {
                    PolygonClassification::CoplanarBack
                }
            }
        }
    }
}

/// Output buckets produced by [`split_polygon`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SplitResult {
    /// Pieces lying on the plane with a normal aligned with the splitting plane.
    pub coplanar_front: Vec<Polygon>,
    /// Pieces lying on the plane with a normal opposing the splitting plane.
    pub coplanar_back: Vec<Polygon>,
    /// Pieces lying in the front half-space of the splitting plane.
    pub front: Vec<Polygon>,
    /// Pieces lying in the back half-space of the splitting plane.
    pub back: Vec<Polygon>,
}

/// Splits a convex [`Polygon`] against an oriented [`Plane`].
///
/// Edge intersections are interpolated linearly and consecutive vertices within
/// `eps` are merged to prevent degenerate zero-length edges.
pub fn split_polygon(polygon: &Polygon, plane: &Plane, eps: f32) -> SplitResult {
    let mut result = SplitResult::default();
    let classification = polygon.classify_against_plane(plane, eps);

    match classification {
        PolygonClassification::CoplanarFront => {
            result.coplanar_front.push(polygon.clone());
        }
        PolygonClassification::CoplanarBack => {
            result.coplanar_back.push(polygon.clone());
        }
        PolygonClassification::Front => {
            result.front.push(polygon.clone());
        }
        PolygonClassification::Back => {
            result.back.push(polygon.clone());
        }
        PolygonClassification::Spanning => {
            let mut front_verts = Vec::with_capacity(polygon.vertices.len() + 1);
            let mut back_verts = Vec::with_capacity(polygon.vertices.len() + 1);

            let count = polygon.vertices.len();
            for i in 0..count {
                let current = polygon.vertices[i];
                let next = polygon.vertices[(i + 1) % count];
                let current_side = plane.classify_point(current, eps);
                let next_side = plane.classify_point(next, eps);

                match current_side {
                    PointSide::Front => front_verts.push(current),
                    PointSide::Back => back_verts.push(current),
                    PointSide::OnPlane => {
                        front_verts.push(current);
                        back_verts.push(current);
                    }
                }

                let crosses = (current_side == PointSide::Front && next_side == PointSide::Back)
                    || (current_side == PointSide::Back && next_side == PointSide::Front);

                if crosses && let Some((hit, _)) = plane.intersect_segment(current, next, eps) {
                    front_verts.push(hit);
                    back_verts.push(hit);
                }
            }

            dedup_loop(&mut front_verts, eps);
            dedup_loop(&mut back_verts, eps);

            if let Some(poly) =
                build_split_piece(front_verts, polygon.normal, polygon.material_id, eps)
            {
                result.front.push(poly);
            }
            if let Some(poly) =
                build_split_piece(back_verts, polygon.normal, polygon.material_id, eps)
            {
                result.back.push(poly);
            }
        }
    }

    result
}

/// Computes the unit normal of a vertex loop using Newell's method.
///
/// Returns `None` if fewer than 3 vertices are given, any coordinate is non-finite,
/// or the accumulated normal has near-zero length.
pub fn compute_newell_normal(vertices: &[Vec3]) -> Option<Vec3> {
    if vertices.len() < 3 {
        return None;
    }
    let mut n = Vec3::ZERO;
    let count = vertices.len();
    for i in 0..count {
        let a = vertices[i];
        let b = vertices[(i + 1) % count];
        if !a.is_finite() || !b.is_finite() {
            return None;
        }
        n.x += (a.y - b.y) * (a.z + b.z);
        n.y += (a.z - b.z) * (a.x + b.x);
        n.z += (a.x - b.x) * (a.y + b.y);
    }
    let len = n.length();
    if len <= f32::EPSILON {
        return None;
    }
    Some(n / len)
}

/// Computes twice the signed projected area of `vertices` along `reference_normal`.
///
/// Positive values indicate CCW winding relative to `reference_normal`.
pub fn polygon_signed_area_along(vertices: &[Vec3], reference_normal: Vec3) -> f32 {
    if vertices.len() < 3 {
        return 0.0;
    }
    let origin = vertices[0];
    let mut cross_sum = Vec3::ZERO;
    for i in 1..vertices.len() - 1 {
        cross_sum += (vertices[i] - origin).cross(vertices[i + 1] - origin);
    }
    0.5 * cross_sum.dot(reference_normal)
}

/// Returns `true` if `vertices` are wound CCW when viewed from `expected_normal`.
pub fn is_winding_ccw(vertices: &[Vec3], expected_normal: Vec3, eps: f32) -> bool {
    let Some(unit) = expected_normal.try_normalize() else {
        return false;
    };
    polygon_signed_area_along(vertices, unit) > eps
}

/// Reverses `vertices` in place if they are wound CW relative to `expected_normal`.
///
/// Returns `true` if the vertex slice was reversed.
pub fn ensure_winding_ccw(vertices: &mut [Vec3], expected_normal: Vec3, eps: f32) -> bool {
    let Some(unit) = expected_normal.try_normalize() else {
        return false;
    };
    if polygon_signed_area_along(vertices, unit) < -eps {
        vertices.reverse();
        true
    } else {
        false
    }
}

/// Summary of winding validation checks across a collection of polygons.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindingReport {
    /// Total number of polygons inspected.
    pub total_polygons: usize,
    /// Number of polygons passing all checks.
    pub valid_count: usize,
    /// Indices of polygons whose stored normal disagrees with their computed Newell normal.
    pub mismatched_normal_indices: Vec<usize>,
    /// Indices of polygons with fewer than 3 vertices or near-zero area.
    pub degenerate_indices: Vec<usize>,
    /// Indices of polygons facing inward relative to the reference center point.
    pub flipped_indices: Vec<usize>,
}

impl WindingReport {
    /// Returns `true` if every inspected polygon is non-degenerate, consistent, and outward-facing.
    pub fn is_all_valid(&self) -> bool {
        self.degenerate_indices.is_empty()
            && self.mismatched_normal_indices.is_empty()
            && self.flipped_indices.is_empty()
    }
}

/// Validates winding consistency and outward orientation relative to `center`.
///
/// This is exact for convex closed meshes and star-shaped shells around `center`.
pub fn validate_winding_against_center(
    polygons: &[Polygon],
    center: Vec3,
    eps: f32,
) -> WindingReport {
    let mut report = WindingReport {
        total_polygons: polygons.len(),
        valid_count: 0,
        mismatched_normal_indices: Vec::new(),
        degenerate_indices: Vec::new(),
        flipped_indices: Vec::new(),
    };

    for (idx, poly) in polygons.iter().enumerate() {
        let Some(computed) = compute_newell_normal(&poly.vertices) else {
            report.degenerate_indices.push(idx);
            continue;
        };
        if poly.area() <= eps {
            report.degenerate_indices.push(idx);
            continue;
        }
        if computed.dot(poly.normal) < 1.0 - eps.max(1e-3) {
            report.mismatched_normal_indices.push(idx);
            continue;
        }
        let to_face = poly.centroid() - center;
        if to_face.length_squared() > eps * eps && to_face.dot(poly.normal) < -eps {
            report.flipped_indices.push(idx);
            continue;
        }
        report.valid_count += 1;
    }

    report
}

/// Computes the signed volume of a closed polygon mesh using the divergence theorem.
///
/// A watertight mesh with outward CCW winding has a positive signed volume.
pub fn signed_volume(polygons: &[Polygon]) -> f32 {
    let mut vol6 = 0.0_f32;
    for poly in polygons {
        for [a, b, c] in poly.triangulate() {
            vol6 += a.dot(b.cross(c));
        }
    }
    vol6 / 6.0
}

/// Returns `true` if the mesh has positive signed volume exceeding `eps`.
pub fn is_closed_mesh_outward(polygons: &[Polygon], eps: f32) -> bool {
    signed_volume(polygons) > eps
}

/// An axis-aligned convex box used for CSG clipping and subtraction.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ConvexBox {
    /// Minimum corner `(x_min, y_min, z_min)`.
    pub min: Vec3,
    /// Maximum corner `(x_max, y_max, z_max)`.
    pub max: Vec3,
}

impl ConvexBox {
    /// Creates a box from `min` and `max` corners.
    ///
    /// Returns `None` if any coordinate is non-finite or if `min` is not strictly
    /// less than `max` on all three axes.
    pub fn new(min: Vec3, max: Vec3) -> Option<Self> {
        if !min.is_finite() || !max.is_finite() {
            return None;
        }
        if min.x >= max.x || min.y >= max.y || min.z >= max.z {
            return None;
        }
        Some(Self { min, max })
    }

    /// Creates a box from a `center` and strictly positive `half_extents`.
    pub fn from_center_half_extents(center: Vec3, half_extents: Vec3) -> Option<Self> {
        Self::new(center - half_extents, center + half_extents)
    }

    /// Returns the center point of the box.
    #[inline]
    pub fn center(&self) -> Vec3 {
        0.5 * (self.min + self.max)
    }

    /// Returns the dimensions `(width, height, depth)` of the box.
    #[inline]
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    /// Returns the volume of the box.
    #[inline]
    pub fn volume(&self) -> f32 {
        let s = self.size();
        s.x * s.y * s.z
    }

    /// Returns `true` if `point` lies inside or within `eps` of the box boundary.
    pub fn contains_point(&self, point: Vec3, eps: f32) -> bool {
        point.x >= self.min.x - eps
            && point.x <= self.max.x + eps
            && point.y >= self.min.y - eps
            && point.y <= self.max.y + eps
            && point.z >= self.min.z - eps
            && point.z <= self.max.z + eps
    }

    /// Returns `true` if `self` overlaps `other` (including within `eps`).
    pub fn intersects(&self, other: &Self, eps: f32) -> bool {
        self.min.x <= other.max.x + eps
            && self.max.x >= other.min.x - eps
            && self.min.y <= other.max.y + eps
            && self.max.y >= other.min.y - eps
            && self.min.z <= other.max.z + eps
            && self.max.z >= other.min.z - eps
    }

    /// Returns the 6 outward-facing boundary planes (`+X, -X, +Y, -Y, +Z, -Z`).
    pub fn planes(&self) -> [Plane; 6] {
        [
            Plane {
                normal: Vec3::X,
                distance: self.max.x,
            },
            Plane {
                normal: Vec3::NEG_X,
                distance: -self.min.x,
            },
            Plane {
                normal: Vec3::Y,
                distance: self.max.y,
            },
            Plane {
                normal: Vec3::NEG_Y,
                distance: -self.min.y,
            },
            Plane {
                normal: Vec3::Z,
                distance: self.max.z,
            },
            Plane {
                normal: Vec3::NEG_Z,
                distance: -self.min.z,
            },
        ]
    }

    /// Converts this box into 6 outward-facing CCW quad polygons.
    pub fn to_polygons(&self, material_id: u32) -> Vec<Polygon> {
        let min = self.min;
        let max = self.max;

        let p000 = Vec3::new(min.x, min.y, min.z);
        let p100 = Vec3::new(max.x, min.y, min.z);
        let p110 = Vec3::new(max.x, max.y, min.z);
        let p010 = Vec3::new(min.x, max.y, min.z);
        let p001 = Vec3::new(min.x, min.y, max.z);
        let p101 = Vec3::new(max.x, min.y, max.z);
        let p111 = Vec3::new(max.x, max.y, max.z);
        let p011 = Vec3::new(min.x, max.y, max.z);

        // Ordered to match `planes()`: +X, -X, +Y, -Y, +Z, -Z.
        vec![
            Polygon {
                vertices: vec![p101, p100, p110, p111],
                normal: Vec3::X,
                material_id,
            },
            Polygon {
                vertices: vec![p000, p001, p011, p010],
                normal: Vec3::NEG_X,
                material_id,
            },
            Polygon {
                vertices: vec![p011, p111, p110, p010],
                normal: Vec3::Y,
                material_id,
            },
            Polygon {
                vertices: vec![p000, p100, p101, p001],
                normal: Vec3::NEG_Y,
                material_id,
            },
            Polygon {
                vertices: vec![p001, p101, p111, p011],
                normal: Vec3::Z,
                material_id,
            },
            Polygon {
                vertices: vec![p100, p000, p010, p110],
                normal: Vec3::NEG_Z,
                material_id,
            },
        ]
    }
}

/// Computes the exact intersection box of `subject` and `clip`.
///
/// Returns `None` if the boxes are disjoint or only touch along a face/edge/corner
/// (i.e., overlap volume is non-positive within `eps`).
pub fn clip_box_to_box(subject: &ConvexBox, clip: &ConvexBox, eps: f32) -> Option<ConvexBox> {
    let min = subject.min.max(clip.min);
    let max = subject.max.min(clip.max);
    if min.x >= max.x - eps || min.y >= max.y - eps || min.z >= max.z - eps {
        return None;
    }
    ConvexBox::new(min, max)
}

/// Clips a convex [`Polygon`] to the volume (including boundary) of `clip_box`.
///
/// Returns `None` if the polygon lies completely outside the box or clips to a
/// degenerate sliver with area `<= eps`.
pub fn clip_polygon_to_box(polygon: &Polygon, clip_box: &ConvexBox, eps: f32) -> Option<Polygon> {
    let mut current = polygon.clone();
    for plane in clip_box.planes() {
        let split = split_polygon(&current, &plane, eps);
        let next = split
            .back
            .into_iter()
            .chain(split.coplanar_front)
            .chain(split.coplanar_back)
            .next()?;
        current = next;
    }
    if current.area() <= eps {
        None
    } else {
        Some(current)
    }
}

/// Subtracts the interior of `cutter` from a convex [`Polygon`], returning the
/// exterior pieces with their original winding and material ID preserved.
pub fn subtract_polygon_by_box(polygon: &Polygon, cutter: &ConvexBox, eps: f32) -> Vec<Polygon> {
    let mut outside = Vec::new();
    let mut remaining = vec![polygon.clone()];

    for plane in cutter.planes() {
        let mut next_remaining = Vec::new();
        for poly in remaining {
            let split = split_polygon(&poly, &plane, eps);
            outside.extend(split.front);
            next_remaining.extend(split.back);
            next_remaining.extend(split.coplanar_front);
            next_remaining.extend(split.coplanar_back);
        }
        remaining = next_remaining;
        if remaining.is_empty() {
            break;
        }
    }

    outside.retain(|p| p.area() > eps);
    outside
}

/// Performs exact CSG subtraction (`subject \ cutter`) between two [`ConvexBox`]es.
///
/// Returns the outward-CCW boundary polygons of the resulting solid. The result
/// may be empty if `cutter` completely encloses `subject`.
pub fn subtract_box_from_box(
    subject: &ConvexBox,
    cutter: &ConvexBox,
    material_id: u32,
    eps: f32,
) -> Vec<Polygon> {
    // Disjoint or face-touching boxes leave the subject unchanged.
    if clip_box_to_box(subject, cutter, eps).is_none() {
        return subject.to_polygons(material_id);
    }

    let mut result = Vec::new();

    // 1. Keep the parts of subject's outer faces that lie outside cutter.
    for face in subject.to_polygons(material_id) {
        result.extend(subtract_polygon_by_box(&face, cutter, eps));
    }

    // 2. Add inward-flipped cutter faces clipped to subject as new cavity walls,
    //    skipping any cutter face that is coplanar with a subject boundary face.
    let subject_planes = subject.planes();
    let cutter_planes = cutter.planes();
    for (cutter_face, cutter_plane) in cutter
        .to_polygons(material_id)
        .into_iter()
        .zip(cutter_planes)
    {
        let on_subject_boundary = subject_planes
            .iter()
            .any(|sp| sp.approx_eq(&cutter_plane, eps));
        if on_subject_boundary {
            continue;
        }
        let inward_face = cutter_face.flipped();
        if let Some(cap) = clip_polygon_to_box(&inward_face, subject, eps) {
            result.push(cap);
        }
    }

    result
}

fn dedup_loop(vertices: &mut Vec<Vec3>, eps: f32) {
    let eps_sq = eps * eps;
    vertices.dedup_by(|a, b| a.distance_squared(*b) <= eps_sq);
    while vertices.len() > 1 && vertices[0].distance_squared(*vertices.last().unwrap()) <= eps_sq {
        vertices.pop();
    }
}

fn build_split_piece(
    mut vertices: Vec<Vec3>,
    expected_normal: Vec3,
    material_id: u32,
    eps: f32,
) -> Option<Polygon> {
    if vertices.len() < 3 {
        return None;
    }
    ensure_winding_ccw(&mut vertices, expected_normal, eps);
    let poly = Polygon::new(vertices, material_id)?;
    if poly.area() <= eps {
        return None;
    }
    Some(poly)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_approx(actual: f32, expected: f32, tol: f32) {
        assert!(
            (actual - expected).abs() <= tol,
            "expected {expected}, got {actual} (diff {})",
            (actual - expected).abs()
        );
    }

    fn unit_quad_z0() -> Polygon {
        Polygon::from_vertices(vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ])
        .unwrap()
    }

    #[test]
    fn plane_constructors_and_classification() {
        assert!(Plane::new(Vec3::ZERO, 1.0).is_none());
        assert!(Plane::from_points(Vec3::ZERO, Vec3::X, Vec3::X * 2.0).is_none());

        let p =
            Plane::from_normal_point(Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 3.0, 0.0)).unwrap();
        assert_approx(p.normal.length(), 1.0, 1e-6);
        assert_approx(p.distance, 3.0, 1e-6);
        assert_eq!(
            p.classify_point(Vec3::new(5.0, 4.0, -2.0), DEFAULT_EPSILON),
            PointSide::Front
        );
        assert_eq!(
            p.classify_point(Vec3::new(0.0, 2.0, 0.0), DEFAULT_EPSILON),
            PointSide::Back
        );
        assert_eq!(
            p.classify_point(Vec3::new(1.0, 3.0, 9.0), DEFAULT_EPSILON),
            PointSide::OnPlane
        );

        let flipped = p.flipped();
        assert_eq!(
            flipped.classify_point(Vec3::new(0.0, 4.0, 0.0), DEFAULT_EPSILON),
            PointSide::Back
        );
    }

    #[test]
    fn plane_segment_intersection_handles_crossing_and_parallel() {
        let p = Plane::from_normal_point(Vec3::X, Vec3::new(2.0, 0.0, 0.0)).unwrap();
        let (hit, t) = p
            .intersect_segment(
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(4.0, 1.0, 0.0),
                DEFAULT_EPSILON,
            )
            .unwrap();
        assert_approx(t, 0.5, 1e-6);
        assert!((hit - Vec3::new(2.0, 1.0, 0.0)).length() < 1e-5);

        // Parallel segment
        assert!(
            p.intersect_segment(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 5.0, 0.0),
                DEFAULT_EPSILON
            )
            .is_none()
        );
        // Entirely on one side
        assert!(
            p.intersect_segment(
                Vec3::new(3.0, 0.0, 0.0),
                Vec3::new(5.0, 0.0, 0.0),
                DEFAULT_EPSILON
            )
            .is_none()
        );
    }

    #[test]
    fn split_polygon_spanning_preserves_area_and_material() {
        let quad = Polygon::new(
            vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(2.0, 1.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            7,
        )
        .unwrap();
        let splitter = Plane::from_normal_point(Vec3::X, Vec3::new(0.5, 0.0, 0.0)).unwrap();

        let split = split_polygon(&quad, &splitter, DEFAULT_EPSILON);
        assert_eq!(split.front.len(), 1);
        assert_eq!(split.back.len(), 1);
        assert!(split.coplanar_front.is_empty());
        assert!(split.coplanar_back.is_empty());

        assert_eq!(split.front[0].material_id, 7);
        assert_eq!(split.back[0].material_id, 7);
        assert_approx(split.front[0].area(), 1.5, 1e-5);
        assert_approx(split.back[0].area(), 0.5, 1e-5);
        assert_approx(split.front[0].normal.dot(Vec3::Z), 1.0, 1e-5);
        assert_approx(split.back[0].normal.dot(Vec3::Z), 1.0, 1e-5);
    }

    #[test]
    fn split_polygon_coplanar_and_one_sided_cases() {
        let quad = unit_quad_z0();

        let coplanar_same = Plane::from_normal_point(Vec3::Z, Vec3::ZERO).unwrap();
        let s1 = split_polygon(&quad, &coplanar_same, DEFAULT_EPSILON);
        assert_eq!(s1.coplanar_front.len(), 1);

        let coplanar_opp = Plane::from_normal_point(Vec3::NEG_Z, Vec3::ZERO).unwrap();
        let s2 = split_polygon(&quad, &coplanar_opp, DEFAULT_EPSILON);
        assert_eq!(s2.coplanar_back.len(), 1);

        let behind = Plane::from_normal_point(Vec3::X, Vec3::new(5.0, 0.0, 0.0)).unwrap();
        let s3 = split_polygon(&quad, &behind, DEFAULT_EPSILON);
        assert_eq!(s3.back.len(), 1);
        assert!(s3.front.is_empty());

        let diagonal =
            Plane::from_normal_point(Vec3::new(1.0, 1.0, 0.0), Vec3::new(0.5, 0.5, 0.0)).unwrap();
        let s4 = split_polygon(&quad, &diagonal, DEFAULT_EPSILON);
        assert_eq!(s4.front.len(), 1);
        assert_eq!(s4.back.len(), 1);
        assert_approx(s4.front[0].area() + s4.back[0].area(), quad.area(), 1e-5);
    }

    #[test]
    fn winding_helpers_detect_and_fix_cw_polygons() {
        let mut verts = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
        ];
        assert!(!is_winding_ccw(&verts, Vec3::Z, DEFAULT_EPSILON));
        assert!(ensure_winding_ccw(&mut verts, Vec3::Z, DEFAULT_EPSILON));
        assert!(is_winding_ccw(&verts, Vec3::Z, DEFAULT_EPSILON));
        assert!(!ensure_winding_ccw(&mut verts, Vec3::Z, DEFAULT_EPSILON));
    }

    #[test]
    fn validate_winding_on_box_and_flipped_face() {
        let b = ConvexBox::new(Vec3::ZERO, Vec3::splat(2.0)).unwrap();
        let mut polys = b.to_polygons(0);

        let report = validate_winding_against_center(&polys, b.center(), DEFAULT_EPSILON);
        assert!(report.is_all_valid());
        assert_eq!(report.valid_count, 6);
        assert!(is_closed_mesh_outward(&polys, DEFAULT_EPSILON));
        assert_approx(signed_volume(&polys), 8.0, 1e-4);

        polys[0] = polys[0].flipped();
        let bad = validate_winding_against_center(&polys, b.center(), DEFAULT_EPSILON);
        assert!(!bad.is_all_valid());
        assert_eq!(bad.flipped_indices, vec![0]);
    }

    #[test]
    fn clip_polygon_to_box_handles_partial_and_outside() {
        let big_quad = Polygon::from_vertices(vec![
            Vec3::new(-2.0, -2.0, 0.5),
            Vec3::new(3.0, -2.0, 0.5),
            Vec3::new(3.0, 3.0, 0.5),
            Vec3::new(-2.0, 3.0, 0.5),
        ])
        .unwrap();
        let unit = ConvexBox::new(Vec3::ZERO, Vec3::ONE).unwrap();

        let clipped = clip_polygon_to_box(&big_quad, &unit, DEFAULT_EPSILON).unwrap();
        assert_approx(clipped.area(), 1.0, 1e-5);
        assert!(clipped.is_convex(DEFAULT_EPSILON));

        let outside = Polygon::from_vertices(vec![
            Vec3::new(5.0, 0.0, 0.0),
            Vec3::new(6.0, 0.0, 0.0),
            Vec3::new(6.0, 1.0, 0.0),
        ])
        .unwrap();
        assert!(clip_polygon_to_box(&outside, &unit, DEFAULT_EPSILON).is_none());
    }

    #[test]
    fn subtract_box_from_box_disjoint_touching_and_enclosed() {
        let a = ConvexBox::new(Vec3::ZERO, Vec3::splat(2.0)).unwrap();
        let disjoint = ConvexBox::new(Vec3::splat(5.0), Vec3::splat(7.0)).unwrap();
        let touching = ConvexBox::new(Vec3::new(2.0, 0.0, 0.0), Vec3::new(4.0, 2.0, 2.0)).unwrap();
        let enclosing = ConvexBox::new(Vec3::splat(-1.0), Vec3::splat(3.0)).unwrap();

        assert_approx(
            signed_volume(&subtract_box_from_box(&a, &disjoint, 1, DEFAULT_EPSILON)),
            8.0,
            1e-4,
        );
        assert_approx(
            signed_volume(&subtract_box_from_box(&a, &touching, 1, DEFAULT_EPSILON)),
            8.0,
            1e-4,
        );
        assert!(subtract_box_from_box(&a, &enclosing, 1, DEFAULT_EPSILON).is_empty());
        assert!(subtract_box_from_box(&a, &a, 1, DEFAULT_EPSILON).is_empty());
    }

    #[test]
    fn subtract_box_from_box_flush_half_cut() {
        let subject = ConvexBox::new(Vec3::ZERO, Vec3::splat(2.0)).unwrap();
        let cutter = ConvexBox::new(Vec3::new(1.0, 0.0, 0.0), Vec3::new(2.0, 2.0, 2.0)).unwrap();

        let mesh = subtract_box_from_box(&subject, &cutter, 3, DEFAULT_EPSILON);
        assert_approx(signed_volume(&mesh), 4.0, 1e-4);
        assert!(mesh.iter().all(|p| p.material_id == 3));
        assert!(mesh.iter().all(|p| p.is_convex(DEFAULT_EPSILON)));
    }

    #[test]
    fn subtract_box_from_box_through_tunnel() {
        let subject = ConvexBox::new(Vec3::ZERO, Vec3::splat(4.0)).unwrap();
        let tunnel = ConvexBox::new(Vec3::new(1.0, 1.0, -1.0), Vec3::new(3.0, 3.0, 5.0)).unwrap();

        let mesh = subtract_box_from_box(&subject, &tunnel, 2, DEFAULT_EPSILON);
        // Volume = 4*4*4 - 2*2*4 = 64 - 16 = 48
        assert_approx(signed_volume(&mesh), 48.0, 1e-3);
        assert!(is_closed_mesh_outward(&mesh, DEFAULT_EPSILON));
    }

    #[test]
    fn subtract_box_from_box_interior_cavity() {
        let subject = ConvexBox::new(Vec3::ZERO, Vec3::splat(4.0)).unwrap();
        let cavity = ConvexBox::new(Vec3::splat(1.0), Vec3::splat(3.0)).unwrap();

        let mesh = subtract_box_from_box(&subject, &cavity, 4, DEFAULT_EPSILON);
        // Volume = 64 - 8 = 56
        assert_approx(signed_volume(&mesh), 56.0, 1e-3);
        assert!(mesh.len() >= 12);
    }

    #[test]
    fn convex_box_rejects_invalid_bounds_and_serde_roundtrips() {
        assert!(ConvexBox::new(Vec3::ONE, Vec3::ONE).is_none());
        assert!(ConvexBox::new(Vec3::new(2.0, 0.0, 0.0), Vec3::ONE).is_none());
        assert!(ConvexBox::new(Vec3::new(f32::NAN, 0.0, 0.0), Vec3::ONE).is_none());

        let b = ConvexBox::from_center_half_extents(Vec3::new(1.0, 2.0, 3.0), Vec3::splat(0.5))
            .unwrap();
        let json = serde_json::to_string(&b).unwrap();
        let roundtrip: ConvexBox = serde_json::from_str(&json).unwrap();
        assert_eq!(b, roundtrip);
    }
}
