use std::time::{Duration, Instant};

use amane::Transform;

// Reduced visual profile based on Caelestia.Blobs' BlobRect physics.
const STIFFNESS: f32 = 200.0;
const DAMPING: f32 = 16.0;
const DEFORM_SCALE: f32 = 0.00006;
const MAX_STRETCH: f32 = 0.05;

// Less than 0.05 logical pixels at a panel edge 1000 pixels from its center.
const REST_DISTANCE: f32 = 0.00005;
const REST_SPEED: f32 = 0.0005;
// Relax the contact area more slowly than the panel decelerates.
const CONTACT_RELEASE_SECONDS: f32 = 0.112;
const STEP: Duration = Duration::from_millis(4);
// After two seconds the free oscillator's envelope is down to exp(-16).
const HISTORY: Duration = Duration::from_secs(2);

/// Symmetric 2D deformation used by the widget transform and the SDF.
/// The matrix is applied around the widget's center.
#[derive(Clone, Copy, Debug)]
pub struct DeformationMatrix {
    pub m00: f32,
    pub m01: f32,
    pub m11: f32,
}

impl DeformationMatrix {
    pub const IDENTITY: Self = Self {
        m00: 1.0,
        m01: 0.0,
        m11: 1.0,
    };

    /// Builds the linear part of the centered affine transform.
    pub fn as_transform(self, strength: f32) -> Transform {
        let shear = self.m01 * strength;
        Transform::from_row(
            1.0 + (self.m00 - 1.0) * strength,
            shear,
            shear,
            1.0 + (self.m11 - 1.0) * strength,
            0.0,
            0.0,
        )
    }

    pub fn inverse_point(self, x: f32, y: f32) -> (f32, f32) {
        let determinant = self.m00 * self.m11 - self.m01 * self.m01;
        if !determinant.is_finite() || determinant.abs() < 0.0001 {
            return (x, y);
        }

        let inverse_x = (self.m11 * x - self.m01 * y) / determinant;
        let inverse_y = (-self.m01 * x + self.m00 * y) / determinant;
        (inverse_x, inverse_y)
    }
}

pub(super) struct PanelVelocity {
    pub scene: (f32, f32),
    pub progress: f32,
}

#[derive(Clone, Copy)]
pub(super) struct BlobState {
    pub matrix: DeformationMatrix,
    pub contact_pressure: f32,
    velocity: DeformationMatrix,
}

impl BlobState {
    pub(super) const REST: Self = Self {
        matrix: DeformationMatrix::IDENTITY,
        contact_pressure: 0.0,
        velocity: DeformationMatrix {
            m00: 0.0,
            m01: 0.0,
            m11: 0.0,
        },
    };

    pub fn at_rest(self) -> bool {
        (self.matrix.m00 - 1.0).abs() < REST_DISTANCE
            && self.matrix.m01.abs() < REST_DISTANCE
            && (self.matrix.m11 - 1.0).abs() < REST_DISTANCE
            && self.velocity.m00.abs() < REST_SPEED
            && self.velocity.m01.abs() < REST_SPEED
            && self.velocity.m11.abs() < REST_SPEED
            && self.contact_pressure < 0.001
    }

    fn step(&mut self, dt: Duration, velocity: PanelVelocity, wobble_speed: f32) {
        let target = target_from_velocity(velocity.scene.0, velocity.scene.1);
        let dt = dt.as_secs_f32();
        let speed = (-velocity.progress).clamp(0.0, 1.0);
        let pressure = speed * speed * (3.0 - 2.0 * speed);
        if pressure >= self.contact_pressure {
            self.contact_pressure = pressure;
        } else {
            self.contact_pressure = pressure
                + (self.contact_pressure - pressure) * (-dt / CONTACT_RELEASE_SECONDS).exp();
        }
        let wobble_dt = dt * wobble_speed;
        integrate_component(
            &mut self.matrix.m00,
            &mut self.velocity.m00,
            target.m00,
            wobble_dt,
        );
        integrate_component(
            &mut self.matrix.m01,
            &mut self.velocity.m01,
            target.m01,
            wobble_dt,
        );
        integrate_component(
            &mut self.matrix.m11,
            &mut self.velocity.m11,
            target.m11,
            wobble_dt,
        );
    }
}

/// Only complete physics ticks advance the stored state. A redraw between ticks
/// gets its own fractional step, so additional draws cannot change the trajectory.
pub struct BlobDeformer {
    state: BlobState,
    tick: Instant,
    wobble_speed: f32,
}

impl BlobDeformer {
    pub fn new(now: Instant, wobble_speed: f32) -> Self {
        Self {
            state: BlobState::REST,
            tick: now,
            wobble_speed,
        }
    }

    pub fn rebase(&mut self, now: Instant, state: BlobState) {
        self.tick = now;
        self.state = state;
    }

    pub fn sample(
        &mut self,
        now: Instant,
        velocity_at: impl Fn(Instant) -> PanelVelocity,
    ) -> BlobState {
        if now.saturating_duration_since(self.tick) > HISTORY {
            self.rebase(now - HISTORY, BlobState::REST);
        }
        while now.saturating_duration_since(self.tick) >= STEP {
            self.state
                .step(STEP, velocity_at(self.tick + STEP / 2), self.wobble_speed);
            self.tick += STEP;
        }
        let remainder = now.saturating_duration_since(self.tick);
        let mut sample = self.state;
        if !remainder.is_zero() {
            sample.step(
                remainder,
                velocity_at(self.tick + remainder / 2),
                self.wobble_speed,
            );
        }
        sample
    }
}

fn target_from_velocity(velocity_x: f32, velocity_y: f32) -> DeformationMatrix {
    let speed = (velocity_x * velocity_x + velocity_y * velocity_y).sqrt();
    if !speed.is_finite() || speed == 0.0 {
        return DeformationMatrix::IDENTITY;
    }

    // Exact BlobRect target: R(theta) * diag(stretch, compress) * R(theta)^T.
    let target_stretch = 1.0 + (speed * DEFORM_SCALE).min(MAX_STRETCH);
    let target_compress = 1.0 / target_stretch;
    let cos_a = velocity_x / speed;
    let sin_a = velocity_y / speed;
    let cos2 = cos_a * cos_a;
    let sin2 = sin_a * sin_a;
    let cos_sin = cos_a * sin_a;

    DeformationMatrix {
        m00: target_stretch * cos2 + target_compress * sin2,
        m01: (target_stretch - target_compress) * cos_sin,
        m11: target_stretch * sin2 + target_compress * cos2,
    }
}

fn integrate_component(value: &mut f32, velocity: &mut f32, target: f32, dt: f32) {
    // Caelestia's implicit damping step. Unlike explicit Euler, this keeps the
    // friction multiplier positive even when a frame delta is relatively long.
    let inverse_damping = 1.0 / (1.0 + DAMPING * dt);
    *velocity = (*velocity - STIFFNESS * (*value - target) * dt) * inverse_damping;
    *value += *velocity * dt;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sub_tick_redraws_show_motion_without_advancing_the_tick() {
        let start = Instant::now();
        let mut blob = BlobDeformer::new(start, 1.0);
        let at = start + Duration::from_micros(900);
        let drive = |_| PanelVelocity {
            scene: (900.0, 0.0),
            progress: 1.0,
        };
        let sample = blob.sample(at, drive);
        assert!(sample.matrix.m00 > 1.0);
        assert_eq!(blob.tick, start);
        assert_eq!(blob.sample(at, drive).matrix.m00, sample.matrix.m00);
    }

    #[test]
    fn faster_wobble_responds_sooner_with_the_same_contact_pressure() {
        let start = Instant::now();
        let drive = |time| {
            let moving = time < start + Duration::from_millis(40);
            PanelVelocity {
                scene: (0.0, if moving { 900.0 } else { 0.0 }),
                progress: if moving { -1.0 } else { 0.0 },
            }
        };
        let mut normal = BlobDeformer::new(start, 1.0);
        let mut faster = BlobDeformer::new(start, 1.12);
        let at = start + Duration::from_millis(48);
        let normal = normal.sample(at, drive);
        let faster = faster.sample(at, drive);
        assert!(faster.matrix.m11 > normal.matrix.m11);
        assert_eq!(faster.contact_pressure, normal.contact_pressure);
    }

    #[test]
    fn frame_contact_stays_deeper_during_deceleration_and_then_relaxes() {
        let mut blob = BlobState::REST;
        let step = |blob: &mut BlobState, progress| {
            blob.step(
                STEP,
                PanelVelocity {
                    scene: (0.0, 0.0),
                    progress,
                },
                1.0,
            );
        };
        step(&mut blob, -1.0);
        step(&mut blob, -0.5);
        // Instantaneous pressure at half speed would already be 0.5.
        assert!(blob.contact_pressure > 0.9);
        let peak = blob.contact_pressure;
        for _ in 0..28 {
            let previous = blob.contact_pressure;
            step(&mut blob, 0.0);
            assert!(blob.contact_pressure < previous);
        }
        assert!((blob.contact_pressure / peak - (-1.0_f32).exp()).abs() < 0.0001);
        assert!(!blob.at_rest());
        for _ in 0..224 {
            step(&mut blob, 0.0);
        }
        assert!(blob.at_rest());
    }

    #[test]
    fn low_speed_stretch_and_the_last_fraction_of_a_pixel_are_preserved() {
        assert!(target_from_velocity(5.0, 0.0).m00 > 1.0);
        let mut blob = BlobState::REST;
        blob.matrix.m11 += 0.0003;
        assert!(!blob.at_rest());
        blob.matrix.m11 = 1.0 + REST_DISTANCE * 0.5;
        assert!(blob.at_rest());
    }

    #[test]
    fn vertical_motion_stretches_along_y_and_compresses_x() {
        let target = target_from_velocity(0.0, -1200.0);
        assert!(target.m00 < 1.0);
        assert!(target.m11 > 1.0);
        assert!(target.m01.abs() < 0.000001);
    }

    #[test]
    fn diagonal_motion_produces_symmetric_shear() {
        let target = target_from_velocity(900.0, 900.0);
        assert!(target.m01 > 0.0);
        assert!((target.m00 - target.m11).abs() < 0.000001);
    }

    #[test]
    fn deformation_preserves_area() {
        for (vx, vy) in [(0.0, 900.0), (900.0, 0.0), (900.0, -500.0)] {
            let target = target_from_velocity(vx, vy);
            let determinant = target.m00 * target.m11 - target.m01 * target.m01;
            assert!((determinant - 1.0).abs() < 0.0001);
        }
    }

    #[test]
    fn inverse_point_round_trips_a_deformed_point() {
        let matrix = target_from_velocity(0.0, 1100.0);
        let original = (23.0, -41.0);
        let deformed = (
            matrix.m00 * original.0 + matrix.m01 * original.1,
            matrix.m01 * original.0 + matrix.m11 * original.1,
        );
        let restored = matrix.inverse_point(deformed.0, deformed.1);
        assert!((restored.0 - original.0).abs() < 0.0001);
        assert!((restored.1 - original.1).abs() < 0.0001);
    }

    #[test]
    fn implicit_damping_does_not_flip_velocity_on_a_long_frame() {
        let mut value = 1.0;
        let mut velocity = 0.0;

        integrate_component(&mut value, &mut velocity, 0.0, 0.08);

        assert!(velocity < 0.0);
        assert!(value > 0.0);
        assert!(value < 1.0);
        assert!(value.is_finite() && velocity.is_finite());
    }

    #[test]
    fn restrained_deformation_profile_is_used() {
        assert_eq!(STIFFNESS, 200.0);
        assert_eq!(DAMPING, 16.0);
        assert_eq!(DEFORM_SCALE, 0.00006);
        assert_eq!(MAX_STRETCH, 0.05);
    }
    #[test]
    fn reduced_profile_caps_vertical_stretch_at_five_percent() {
        let target = target_from_velocity(0.0, -2000.0);
        assert!(target.m11 <= 1.05 + f32::EPSILON);
        assert!(target.m11 > 1.0);
        assert!(target.m00 < 1.0);
    }
}
