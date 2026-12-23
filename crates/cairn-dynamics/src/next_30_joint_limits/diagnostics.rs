//! Optional read-only GPU checks of the final poses. The CPU owns projection.
//! All records are plain 32-bit words, with no extra crate dependencies.

use super::{Joint, JointBody, Settings, nonnegative, valid_joint};
use glam::Vec3;

pub const SHADER: &str = include_str!("residuals.wgsl");
pub type PoseRecord = [[f32; 4]; 2];
pub type JointRecord = [[u32; 4]; 7];

const POSITION: u32 = 1;
const ALIGN: u32 = 2;
const LIMIT: u32 = 4;
const WELD: u32 = 8;

/// Binding 0, one record per validated body in the projection's slot order.
pub fn pack_pose(body: &JointBody) -> PoseRecord {
    [
        body.position.extend(0.0).to_array(),
        body.rotation.to_array(),
    ]
}

fn row(xyz: Vec3, w: f32) -> [u32; 4] {
    xyz.extend(w).to_array().map(f32::to_bits)
}

/// Binding 1, one record per joint. Preserve the raw bits when uploading.
pub fn pack_joint(joint: &Joint, settings: Settings) -> Option<JointRecord> {
    if !valid_joint(joint)
        || !nonnegative(settings.position_tolerance)
        || !nonnegative(settings.angle_tolerance)
    {
        return None;
    }
    let (a, b) = joint.body_pair();
    if a == b {
        return None;
    }
    let mut record = [[0; 4]; 7];
    let mut flags = 0;
    let (anchor_a, anchor_b, compliance, rest) = match joint {
        Joint::BallSocket(j) => (j.anchor_a, j.anchor_b, j.compliance, 0.0),
        Joint::DistanceSpring(j) => (j.anchor_a, j.anchor_b, j.compliance, j.rest_length),
        Joint::Fixed(j) => {
            if j.rot_compliance.is_finite() {
                flags |= WELD;
                record[3] = j.rest_orientation.to_array().map(f32::to_bits);
            }
            (j.anchor_a, j.anchor_b, j.pos_compliance, 0.0)
        }
        Joint::Hinge(j) => {
            if j.align_compliance.is_finite() {
                flags |= ALIGN;
            }
            if j.limits.is_some() && j.limit_compliance.is_finite() {
                flags |= LIMIT;
            }
            let (lo, hi) = j.limits.unwrap_or_default();
            record[3] = row(j.axis_a, lo);
            record[4] = row(j.axis_b, hi);
            record[5] = row(j.ref_a, 0.0);
            record[6] = row(j.ref_b, 0.0);
            (j.anchor_a, j.anchor_b, j.pos_compliance, 0.0)
        }
    };
    if compliance.is_finite() {
        flags |= POSITION;
    }
    record[0] = [
        a.try_into().ok()?,
        b.try_into().ok()?,
        flags,
        rest.to_bits(),
    ];
    record[1] = row(anchor_a, settings.position_tolerance);
    record[2] = row(anchor_b, settings.angle_tolerance);
    Some(record)
}
