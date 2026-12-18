//! Lightweight 4-wheel vehicle dynamics (`VehicleDynamics`) with suspension compression and ground forces.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Wheel index ordering for the 4-wheel chassis array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(usize)]
pub enum WheelId {
    FrontLeft = 0,
    FrontRight = 1,
    RearLeft = 2,
    RearRight = 3,
}

/// Configuration parameters for a 4-wheel [`VehicleDynamics`] instance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VehicleConfig {
    /// Total chassis mass in kilograms.
    pub mass: f32,
    /// Peak longitudinal drive force in Newtons across all driven wheels.
    pub max_engine_force: f32,
    /// Peak longitudinal braking force in Newtons.
    pub max_brake_force: f32,
    /// Maximum front wheel steering angle in radians.
    pub max_steer_angle: f32,
    /// Maximum horizontal speed in meters per second.
    pub max_speed: f32,
    /// Distance between front and rear axles in meters.
    pub wheelbase: f32,
    /// Distance between left and right wheels in meters.
    pub track_width: f32,
    /// Uncompressed suspension travel length in meters.
    pub suspension_rest_length: f32,
    /// Spring constant per wheel in N/m.
    pub suspension_stiffness: f32,
    /// Damper constant per wheel in N*s/m.
    pub suspension_damping: f32,
    /// Wheel radius in meters.
    pub wheel_radius: f32,
    /// Vertical offset of wheel anchors relative to chassis center.
    pub anchor_height_offset: f32,
    /// Quadratic-free linear aerodynamic drag coefficient.
    pub linear_drag: f32,
    /// Rolling resistance deceleration coefficient when grounded.
    pub rolling_resistance: f32,
    /// Lateral tire grip decay rate when grounded (1/s).
    pub lateral_grip: f32,
    /// Downward gravitational acceleration magnitude in m/s^2.
    pub gravity: f32,
}

impl Default for VehicleConfig {
    fn default() -> Self {
        let mass: f32 = 1200.0;
        let gravity: f32 = 9.81;
        // Tune spring stiffness so static sag is roughly 25-30% of rest length.
        let rest_length: f32 = 0.45;
        let per_wheel_weight = (mass * gravity) * 0.25;
        let stiffness = per_wheel_weight / (rest_length * 0.28);
        let damping = 2.0_f32 * (stiffness * (mass * 0.25_f32)).sqrt() * 0.7_f32;
        Self {
            mass,
            max_engine_force: 6500.0,
            max_brake_force: 9000.0,
            max_steer_angle: 0.55,
            max_speed: 45.0,
            wheelbase: 2.6,
            track_width: 1.6,
            suspension_rest_length: rest_length,
            suspension_stiffness: stiffness,
            suspension_damping: damping,
            wheel_radius: 0.35,
            anchor_height_offset: -0.1,
            linear_drag: 0.12,
            rolling_resistance: 0.35,
            lateral_grip: 6.0,
            gravity,
        }
    }
}

/// Runtime state for a single wheel and its suspension strut.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WheelState {
    /// Attachment point in chassis local space (X right, Y up, Z forward).
    pub local_anchor: Vec3,
    /// Uncompressed suspension travel length in meters.
    pub rest_length: f32,
    /// Wheel radius in meters.
    pub wheel_radius: f32,
    /// Current suspension compression in `[0.0, rest_length]`.
    pub compression: f32,
    /// Previous step's suspension compression (for damping calculation).
    pub prev_compression: f32,
    /// Whether the tire is currently in contact with the ground.
    pub grounded: bool,
    /// Upward spring-damper force emitted by this wheel on the last step (N).
    pub spring_force: f32,
    /// Current steering angle in radians.
    pub steer_angle: f32,
    /// Whether this wheel responds to steering input.
    pub is_front: bool,
    /// Whether this wheel receives engine drive force.
    pub is_driven: bool,
}

impl WheelState {
    fn new(local_anchor: Vec3, config: &VehicleConfig, is_front: bool, is_driven: bool) -> Self {
        Self {
            local_anchor,
            rest_length: config.suspension_rest_length,
            wheel_radius: config.wheel_radius,
            compression: 0.0,
            prev_compression: 0.0,
            grounded: false,
            spring_force: 0.0,
            steer_angle: 0.0,
            is_front,
            is_driven,
        }
    }

    /// Normalized compression ratio in `[0.0, 1.0]`.
    pub fn compression_ratio(&self) -> f32 {
        if self.rest_length > 1e-5 {
            (self.compression / self.rest_length).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

/// 4-wheel vehicle dynamics stepper operating in right-handed Y-up space (`+Z` forward at `yaw = 0`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VehicleDynamics {
    pub config: VehicleConfig,
    /// World-space chassis center position.
    pub position: Vec3,
    /// World-space chassis linear velocity (m/s).
    pub velocity: Vec3,
    /// Heading angle around the world `+Y` axis in radians.
    pub yaw: f32,
    /// Throttle input in `[-1.0, 1.0]` (negative values drive in reverse).
    pub throttle: f32,
    /// Service brake input in `[0.0, 1.0]`.
    pub brake: f32,
    /// Steering input in `[-1.0, 1.0]` (positive turns right).
    pub steer: f32,
    /// State of the four wheels (`FrontLeft`, `FrontRight`, `RearLeft`, `RearRight`).
    pub wheels: [WheelState; 4],
    last_ground_force: Vec3,
}

impl Default for VehicleDynamics {
    fn default() -> Self {
        Self::new()
    }
}

impl VehicleDynamics {
    /// Creates a new vehicle at the origin with default tuning parameters.
    pub fn new() -> Self {
        Self::with_config(VehicleConfig::default())
    }

    /// Creates a new vehicle at the origin using `config`.
    pub fn with_config(config: VehicleConfig) -> Self {
        let half_w = config.track_width * 0.5;
        let half_l = config.wheelbase * 0.5;
        let y = config.anchor_height_offset;

        let wheels = [
            WheelState::new(Vec3::new(-half_w, y, half_l), &config, true, false),
            WheelState::new(Vec3::new(half_w, y, half_l), &config, true, false),
            WheelState::new(Vec3::new(-half_w, y, -half_l), &config, false, true),
            WheelState::new(Vec3::new(half_w, y, -half_l), &config, false, true),
        ];

        Self {
            config,
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            yaw: 0.0,
            throttle: 0.0,
            brake: 0.0,
            steer: 0.0,
            wheels,
            last_ground_force: Vec3::ZERO,
        }
    }

    /// Sets and clamps driver control inputs.
    pub fn set_input(&mut self, throttle: f32, brake: f32, steer: f32) {
        self.throttle = throttle.clamp(-1.0, 1.0);
        self.brake = brake.clamp(0.0, 1.0);
        self.steer = steer.clamp(-1.0, 1.0);
    }

    /// Horizontal unit forward vector derived from `yaw`.
    pub fn forward(&self) -> Vec3 {
        let (sin_y, cos_y) = self.yaw.sin_cos();
        Vec3::new(sin_y, 0.0, cos_y)
    }

    /// Horizontal unit right vector derived from `yaw`.
    pub fn right(&self) -> Vec3 {
        let (sin_y, cos_y) = self.yaw.sin_cos();
        Vec3::new(cos_y, 0.0, -sin_y)
    }

    /// Overall speed magnitude in m/s.
    pub fn speed(&self) -> f32 {
        self.velocity.length()
    }

    /// Signed speed along the chassis forward direction in m/s.
    pub fn forward_speed(&self) -> f32 {
        self.velocity.dot(self.forward())
    }

    /// Number of wheels currently touching the ground.
    pub fn grounded_wheels(&self) -> usize {
        self.wheels.iter().filter(|w| w.grounded).count()
    }

    /// Returns `true` if at least one wheel is touching the ground.
    pub fn is_grounded(&self) -> bool {
        self.wheels.iter().any(|w| w.grounded)
    }

    /// Net ground force (suspension + tire longitudinal/lateral) computed during the last step.
    pub fn last_ground_force(&self) -> Vec3 {
        self.last_ground_force
    }

    /// Returns the world-space attachment point for the given wheel.
    pub fn wheel_world_anchor(&self, wheel: WheelId) -> Vec3 {
        self.local_to_world(self.wheels[wheel as usize].local_anchor)
    }

    fn local_to_world(&self, local: Vec3) -> Vec3 {
        let (sin_y, cos_y) = self.yaw.sin_cos();
        let rotated = Vec3::new(
            local.x * cos_y + local.z * sin_y,
            local.y,
            -local.x * sin_y + local.z * cos_y,
        );
        self.position + rotated
    }

    /// Advances the vehicle simulation by `dt` seconds over a flat ground plane at `ground_y`.
    pub fn step(&mut self, dt: f32, ground_y: f32) {
        self.step_with_ground(dt, |_, _| ground_y);
    }

    /// Advances the vehicle simulation by `dt` seconds using an arbitrary ground height sampler.
    pub fn step_with_ground(&mut self, dt: f32, ground_height: impl Fn(f32, f32) -> f32) {
        let dt = dt.clamp(0.0, 0.1);
        if dt <= 0.0 {
            return;
        }

        let mass = self.config.mass.max(1.0);
        let max_steer = self.config.max_steer_angle.max(0.0);
        let target_steer_angle = self.steer.clamp(-1.0, 1.0) * max_steer;

        let mut total_spring_force = 0.0;
        let mut grounded_count = 0usize;
        let mut grounded_driven_count = 0usize;
        let mut total_driven_count = 0usize;
        let mut max_floor_penetration = 0.0_f32;

        // 1. Evaluate 4-wheel suspension compression & vertical ground force.
        for wheel in &mut self.wheels {
            if wheel.is_driven {
                total_driven_count += 1;
            }
            wheel.steer_angle = if wheel.is_front {
                target_steer_angle
            } else {
                0.0
            };

            let (sin_y, cos_y) = self.yaw.sin_cos();
            let rotated = Vec3::new(
                wheel.local_anchor.x * cos_y + wheel.local_anchor.z * sin_y,
                wheel.local_anchor.y,
                -wheel.local_anchor.x * sin_y + wheel.local_anchor.z * cos_y,
            );
            let anchor = self.position + rotated;
            let ground_y = ground_height(anchor.x, anchor.z);

            let dist_to_ground = anchor.y - ground_y - wheel.wheel_radius;
            wheel.prev_compression = wheel.compression;

            let was_grounded = wheel.grounded;
            if dist_to_ground <= wheel.rest_length {
                wheel.grounded = true;
                grounded_count += 1;
                if wheel.is_driven {
                    grounded_driven_count += 1;
                }
                let raw_compression = wheel.rest_length - dist_to_ground;
                wheel.compression = raw_compression.clamp(0.0, wheel.rest_length);

                let compression_vel = if was_grounded {
                    (wheel.compression - wheel.prev_compression) / dt
                } else {
                    0.0
                };
                let force = self.config.suspension_stiffness * wheel.compression
                    + self.config.suspension_damping * compression_vel;
                wheel.spring_force = force.max(0.0);
                total_spring_force += wheel.spring_force;

                if dist_to_ground < 0.0 {
                    max_floor_penetration = max_floor_penetration.max(-dist_to_ground);
                }
            } else {
                wheel.grounded = false;
                wheel.compression = 0.0;
                wheel.spring_force = 0.0;
            }
        }

        // 2. Integrate vertical force (suspension support minus gravity).
        let vertical_force = total_spring_force - mass * self.config.gravity;
        self.velocity.y += (vertical_force / mass) * dt;

        // 3. Longitudinal drive, braking, rolling resistance, and lateral grip.
        let forward = self.forward();
        let right = self.right();
        let mut forward_speed = self.velocity.dot(forward);
        let mut lateral_speed = self.velocity.dot(right);
        let mut horizontal_ground_force = Vec3::ZERO;

        if grounded_count > 0 {
            let throttle = self.throttle.clamp(-1.0, 1.0);
            let brake = self.brake.clamp(0.0, 1.0);

            if total_driven_count > 0 && grounded_driven_count > 0 {
                let traction_ratio = grounded_driven_count as f32 / total_driven_count as f32;
                let drive_force = throttle * self.config.max_engine_force * traction_ratio;
                forward_speed += (drive_force / mass) * dt;
                horizontal_ground_force += forward * drive_force;
            }

            if brake > 0.0 && forward_speed.abs() > 1e-4 {
                let brake_force = brake * self.config.max_brake_force;
                let max_dv = (brake_force / mass) * dt;
                let sign = forward_speed.signum();
                let clamped_dv = max_dv.min(forward_speed.abs());
                forward_speed -= sign * clamped_dv;
                horizontal_ground_force -= forward * (sign * clamped_dv * mass / dt);
            }

            // Rolling resistance.
            let roll_factor = (1.0 - self.config.rolling_resistance * dt).clamp(0.0, 1.0);
            forward_speed *= roll_factor;

            // Lateral tire grip resists sideways slip.
            let grip_factor = (1.0 - self.config.lateral_grip * dt).clamp(0.0, 1.0);
            let new_lateral = lateral_speed * grip_factor;
            horizontal_ground_force += right * ((new_lateral - lateral_speed) * mass / dt);
            lateral_speed = new_lateral;

            // Bicycle steering yaw integration.
            if self.config.wheelbase > 1e-3 && target_steer_angle.abs() > 1e-5 {
                let yaw_rate = (forward_speed / self.config.wheelbase) * target_steer_angle.tan();
                self.yaw += yaw_rate * dt;
            }
        }

        // Aerodynamic drag applies even while airborne.
        let drag_factor = (1.0 - self.config.linear_drag.max(0.0) * dt).clamp(0.0, 1.0);
        forward_speed *= drag_factor;
        lateral_speed *= drag_factor;

        // Reconstruct world-space horizontal velocity and clamp to max speed.
        let new_forward = self.forward();
        let new_right = self.right();
        let mut horiz_vel = new_forward * forward_speed + new_right * lateral_speed;
        let max_speed = self.config.max_speed.max(0.0);
        if horiz_vel.length_squared() > max_speed * max_speed {
            horiz_vel = horiz_vel.normalize() * max_speed;
        }
        self.velocity.x = horiz_vel.x;
        self.velocity.z = horiz_vel.z;

        // 4. Integrate position and prevent tunneling past bottomed-out suspension.
        self.position += self.velocity * dt;
        if max_floor_penetration > 0.0 {
            self.position.y += max_floor_penetration;
            if self.velocity.y < 0.0 {
                self.velocity.y = 0.0;
            }
        }

        self.last_ground_force = Vec3::new(
            horizontal_ground_force.x,
            total_spring_force,
            horizontal_ground_force.z,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle_on_flat_ground(vehicle: &mut VehicleDynamics, ground_y: f32, steps: usize) {
        for _ in 0..steps {
            vehicle.step(1.0 / 60.0, ground_y);
        }
    }

    #[test]
    fn suspension_settles_with_positive_compression_and_supports_weight() {
        let mut vehicle = VehicleDynamics::new();
        vehicle.position = Vec3::new(0.0, 1.2, 0.0);

        settle_on_flat_ground(&mut vehicle, 0.0, 240);

        assert_eq!(vehicle.grounded_wheels(), 4);
        assert!(vehicle.is_grounded());
        for wheel in &vehicle.wheels {
            assert!(wheel.compression > 0.0);
            assert!(wheel.compression < wheel.rest_length);
            assert!(wheel.spring_force > 0.0);
        }
        let expected_weight = vehicle.config.mass * vehicle.config.gravity;
        let ground_y_force = vehicle.last_ground_force().y;
        assert!((ground_y_force - expected_weight).abs() < expected_weight * 0.15);
    }

    #[test]
    fn throttle_accelerates_forward_and_brake_stops() {
        let mut vehicle = VehicleDynamics::new();
        vehicle.position = Vec3::new(0.0, 0.75, 0.0);
        settle_on_flat_ground(&mut vehicle, 0.0, 60);

        vehicle.set_input(1.0, 0.0, 0.0);
        settle_on_flat_ground(&mut vehicle, 0.0, 240);

        let peak_speed = vehicle.forward_speed();
        assert!(peak_speed > 5.0);
        assert!(vehicle.position.z > 5.0);

        vehicle.set_input(0.0, 1.0, 0.0);
        settle_on_flat_ground(&mut vehicle, 0.0, 180);

        assert!(vehicle.forward_speed().abs() < 0.25);
        assert!(vehicle.forward_speed() >= -1e-4);
    }

    #[test]
    fn steering_updates_front_wheel_angles_and_yaw() {
        let mut vehicle = VehicleDynamics::new();
        vehicle.position = Vec3::new(0.0, 0.75, 0.0);
        vehicle.set_input(0.8, 0.0, 1.0);
        settle_on_flat_ground(&mut vehicle, 0.0, 120);

        assert!(vehicle.wheels[WheelId::FrontLeft as usize].steer_angle > 0.0);
        assert!(vehicle.wheels[WheelId::FrontRight as usize].steer_angle > 0.0);
        assert_eq!(vehicle.wheels[WheelId::RearLeft as usize].steer_angle, 0.0);
        assert_eq!(vehicle.wheels[WheelId::RearRight as usize].steer_angle, 0.0);
        assert!(vehicle.yaw > 0.1);
        assert!(vehicle.position.x > 0.5);
    }

    #[test]
    fn airborne_vehicle_reports_zero_compression_and_falls() {
        let mut vehicle = VehicleDynamics::new();
        vehicle.position = Vec3::new(0.0, 10.0, 0.0);
        vehicle.set_input(1.0, 0.0, 0.5);

        vehicle.step(1.0 / 60.0, 0.0);

        assert_eq!(vehicle.grounded_wheels(), 0);
        assert!(!vehicle.is_grounded());
        for wheel in &vehicle.wheels {
            assert_eq!(wheel.compression, 0.0);
            assert_eq!(wheel.spring_force, 0.0);
        }
        assert!(vehicle.velocity.y < 0.0);
        assert_eq!(vehicle.last_ground_force().y, 0.0);
    }

    #[test]
    fn input_clamping_and_max_speed_hold() {
        let mut vehicle = VehicleDynamics::new();
        vehicle.position = Vec3::new(0.0, 0.75, 0.0);
        vehicle.set_input(5.0, -2.0, 9.0);
        assert_eq!(vehicle.throttle, 1.0);
        assert_eq!(vehicle.brake, 0.0);
        assert_eq!(vehicle.steer, 1.0);

        vehicle.set_input(1.0, 0.0, 0.0);
        vehicle.velocity = Vec3::new(0.0, 0.0, vehicle.config.max_speed * 2.0);
        vehicle.step(1.0 / 60.0, 0.0);
        let horiz_speed = Vec3::new(vehicle.velocity.x, 0.0, vehicle.velocity.z).length();
        assert!(horiz_speed <= vehicle.config.max_speed + 1e-3);
    }

    #[test]
    fn sloped_ground_produces_differential_wheel_compression() {
        let mut vehicle = VehicleDynamics::new();
        vehicle.position = Vec3::new(0.0, 0.85, 0.0);

        // Ground rises along +X so right wheels compress more than left wheels.
        vehicle.step_with_ground(1.0 / 60.0, |x, _z| x * 0.15);

        let left = vehicle.wheels[WheelId::FrontLeft as usize].compression;
        let right = vehicle.wheels[WheelId::FrontRight as usize].compression;
        assert!(right > left);
    }
}
