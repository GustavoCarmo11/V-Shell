use std::time::{Duration, Instant};

/// Physical parameters for a damped harmonic oscillator.
#[derive(Clone, Copy, Debug)]
pub struct SpringConfig {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
    pub rest_delta: f32,
    pub rest_speed: f32,
    pub max_duration: Duration,
}

impl SpringConfig {
    /// Material 3 fast spatial response for compact interactive controls.
    pub const fn component() -> Self {
        Self {
            stiffness: crate::material::motion::CONTROL_STIFFNESS,
            damping: crate::material::motion::CONTROL_DAMPING,
            mass: 1.0,
            rest_delta: 0.02,
            rest_speed: 0.2,
            max_duration: crate::material::motion::SPATIAL_FAST,
        }
    }

    pub fn expressive_default_spatial() -> Self {
        use crate::material::motion;
        Self::expressive(
            motion::EXPRESSIVE_DEFAULT_SPATIAL_STIFFNESS,
            motion::EXPRESSIVE_DEFAULT_SPATIAL_DAMPING_RATIO,
            motion::SPATIAL_DEFAULT,
        )
    }

    pub fn expressive_fast_effects() -> Self {
        use crate::material::motion;
        Self::expressive(
            motion::EXPRESSIVE_FAST_EFFECTS_STIFFNESS,
            motion::EXPRESSIVE_FAST_EFFECTS_DAMPING_RATIO,
            motion::EFFECTS_FAST,
        )
    }

    fn expressive(stiffness: f32, damping_ratio: f32, max_duration: Duration) -> Self {
        Self {
            stiffness,
            damping: 2.0 * damping_ratio * stiffness.sqrt(),
            mass: 1.0,
            rest_delta: 0.0015,
            rest_speed: 0.05,
            max_duration,
        }
    }

    /// Responsive opening motion with a restrained overshoot.
    pub const fn panel_open() -> Self {
        Self {
            stiffness: 165.0,
            damping: 20.0,
            mass: 1.0,
            rest_delta: 0.0015,
            rest_speed: 0.02,
            max_duration: Duration::from_millis(1200),
        }
    }

    /// Slightly slower return with a similar damping ratio to the opening.
    pub const fn panel_close() -> Self {
        Self {
            stiffness: 150.0,
            damping: 19.0,
            mass: 1.0,
            rest_delta: 0.0015,
            rest_speed: 0.02,
            max_duration: Duration::from_millis(1200),
        }
    }

    /// Elastic resizing with a short, controlled overshoot in logical pixels.
    pub const fn panel_resize() -> Self {
        Self {
            stiffness: 190.0,
            damping: 19.0,
            mass: 1.0,
            rest_delta: 0.08,
            rest_speed: 0.8,
            max_duration: Duration::from_millis(850),
        }
    }

    /// Backwards-compatible default profile.
    pub const fn panel() -> Self {
        Self::panel_open()
    }

    fn sanitized(self) -> Self {
        Self {
            stiffness: finite_positive(self.stiffness, 380.0),
            damping: finite_non_negative(self.damping, 34.0),
            mass: finite_positive(self.mass, 1.0),
            rest_delta: finite_positive(self.rest_delta, 0.0015),
            rest_speed: finite_positive(self.rest_speed, 0.02),
            max_duration: if self.max_duration.is_zero() {
                Duration::from_millis(1300)
            } else {
                self.max_duration
            },
        }
    }
}

fn finite_positive(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

fn finite_non_negative(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        fallback
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SpringSample {
    pub position: f32,
    pub velocity: f32,
    pub settled: bool,
}

/// A retargetable spring. Retargeting preserves both position and velocity.
pub struct Spring {
    start: f32,
    target: f32,
    initial_velocity: f32,
    reversal: Option<(f32, f32)>,
    started: Instant,
    config: SpringConfig,
}

impl Spring {
    pub fn new(initial: f32, config: SpringConfig) -> Self {
        let initial = if initial.is_finite() { initial } else { 0.0 };
        Self {
            start: initial,
            target: initial,
            initial_velocity: 0.0,
            reversal: None,
            started: Instant::now(),
            config: config.sanitized(),
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.set_target_with_config(target, self.config);
    }

    /// Starts a new impulse from the current position, toward the same resting target.
    pub fn kick(&mut self, velocity: f32) {
        self.start = self.sample().position;
        self.initial_velocity = velocity;
        self.reversal = None;
        self.started = Instant::now();
    }

    /// Retargets the spring and optionally changes its profile for the new
    /// direction. Position and velocity are sampled before the profile change,
    /// so the transition remains continuous when opening is reversed to closing.
    pub fn set_target_with_config(&mut self, target: f32, config: SpringConfig) {
        self.retarget_at(Instant::now(), target, config);
    }

    pub(crate) fn retarget_at(&mut self, now: Instant, target: f32, config: SpringConfig) {
        if !target.is_finite() || (target - self.target).abs() <= f32::EPSILON {
            return;
        }

        self.start_from(self.sample_at(now), now, target, config);
    }

    fn start_from(
        &mut self,
        current: SpringSample,
        now: Instant,
        target: f32,
        config: SpringConfig,
    ) {
        self.start = current.position;
        self.initial_velocity = current.velocity;
        self.reversal = None;
        self.target = target;
        self.config = config.sanitized();
        self.started = now;
    }

    /// Retarget a normalized panel whose rendered travel ends at the frame.
    pub(super) fn reverse_panel_at(&mut self, now: Instant, target: f32, config: SpringConfig) {
        if target == self.target {
            return;
        }
        self.start_from(self.sample_panel_at(now), now, target, config);
        let edge = self.start.clamp(0.0, 1.0);
        let overrun = self.start - edge;
        if overrun != 0.0 || self.initial_velocity * (target - self.start) < 0.0 {
            self.reversal = Some((overrun, self.initial_velocity));
            self.start = edge;
            self.initial_velocity = 0.0;
        }
    }

    /// Brake only on approach. On departure the spring starts from the visible
    /// pose with its visible velocity, without traversing the brake in reverse.
    pub(super) fn sample_panel_at(&self, now: Instant) -> SpringSample {
        let mut sample = self.sample_at(now);
        if self.target == 1.0 && self.start < self.target {
            let (offset, slope) =
                super::soft_panel_limit(sample.position - self.start, self.target - self.start);
            sample.position = self.start + offset;
            sample.velocity *= slope;
        }
        sample
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn sample(&self) -> SpringSample {
        self.sample_at(Instant::now())
    }

    pub(crate) fn sample_at(&self, now: Instant) -> SpringSample {
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        let mut sample = evaluate(
            self.start,
            self.target,
            self.initial_velocity,
            self.config,
            elapsed,
        );

        if let Some((overrun, velocity)) = self.reversal {
            // Carry the outgoing position and tangent through the input frame.
            // Dissipate this residual separately so hidden travel and outward
            // momentum do not hold the visible edge still on the new trajectory.
            const BRAKE_RATE: f32 = 65.0;
            let slope = velocity + BRAKE_RATE * overrun;
            let offset = overrun + slope * elapsed;
            let decay = (-BRAKE_RATE * elapsed).exp();
            sample.position += offset * decay;
            sample.velocity += (slope - BRAKE_RATE * offset) * decay;
        }

        let max_duration = self.config.max_duration.as_secs_f32();
        let reached_rest = (sample.position - self.target).abs() <= self.config.rest_delta
            && sample.velocity.abs() <= self.config.rest_speed;
        let timed_out = elapsed >= max_duration;

        if reached_rest || timed_out {
            SpringSample {
                position: self.target,
                velocity: 0.0,
                settled: true,
            }
        } else {
            SpringSample {
                settled: false,
                ..sample
            }
        }
    }
}

fn evaluate(
    start: f32,
    target: f32,
    initial_velocity: f32,
    config: SpringConfig,
    elapsed: f32,
) -> SpringSample {
    let t = elapsed.max(0.0);
    let mass = config.mass;
    let stiffness = config.stiffness;
    let damping = config.damping;

    let omega = (stiffness / mass).sqrt();
    let damping_ratio = damping / (2.0 * (stiffness * mass).sqrt());
    let displacement = start - target;
    let velocity = initial_velocity;

    let (offset, speed) = if damping_ratio < 0.9999 {
        // Underdamped: a little overshoot, controlled by damping_ratio.
        let damped_omega = omega * (1.0 - damping_ratio * damping_ratio).sqrt();
        let a = displacement;
        let b = (velocity + damping_ratio * omega * displacement) / damped_omega;
        let angle = damped_omega * t;
        let cosine = angle.cos();
        let sine = angle.sin();
        let envelope = (-damping_ratio * omega * t).exp();
        let wave = a * cosine + b * sine;
        let wave_speed = -a * damped_omega * sine + b * damped_omega * cosine;

        (
            envelope * wave,
            envelope * (wave_speed - damping_ratio * omega * wave),
        )
    } else if damping_ratio <= 1.0001 {
        // Critically damped: fastest arrival without oscillation.
        let a = displacement;
        let b = velocity + omega * displacement;
        let envelope = (-omega * t).exp();
        let position_term = a + b * t;

        (
            envelope * position_term,
            envelope * (b - omega * position_term),
        )
    } else {
        // Overdamped: no oscillation, slower return to rest.
        let root = (damping_ratio * damping_ratio - 1.0).sqrt();
        let r1 = -omega * (damping_ratio - root);
        let r2 = -omega * (damping_ratio + root);
        let denominator = r1 - r2;
        let c1 = (velocity - r2 * displacement) / denominator;
        let c2 = displacement - c1;
        let e1 = (r1 * t).exp();
        let e2 = (r2 * t).exp();

        (c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
    };

    SpringSample {
        position: target + offset,
        velocity: speed,
        settled: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressive_button_impulse_grows_gently_and_returns_near_rest() {
        let config = SpringConfig::expressive_default_spatial();
        let impulse = 2.6;
        assert_eq!(evaluate(1.0, 1.0, impulse, config, 0.0).position, 1.0);
        let peak = evaluate(1.0, 1.0, impulse, config, 0.05).position;
        assert!((1.04..1.07).contains(&peak));
        let returning = evaluate(1.0, 1.0, impulse, config, 0.15).position;
        assert!((1.0..peak).contains(&returning));
        let settled = evaluate(1.0, 1.0, impulse, config, 0.32).position;
        assert!((settled - 1.0).abs() < 0.002);
    }

    #[test]
    fn expressive_effect_impulse_returns_to_zero_without_oscillating() {
        let config = SpringConfig::expressive_fast_effects();
        let peak = evaluate(0.0, 0.0, 20.0, config, 0.016).position;
        let fading = evaluate(0.0, 0.0, 20.0, config, 0.080).position;
        let settled = evaluate(0.0, 0.0, 20.0, config, 0.180).position;
        assert!(peak > 0.1 && peak <= 0.12);
        assert!(fading > 0.0 && fading < peak);
        assert!(settled >= 0.0 && settled < 0.001);
    }

    #[test]
    fn panel_preset_reaches_its_target() {
        let config = SpringConfig::panel();
        let sample = evaluate(0.0, 1.0, 0.0, config, 1.0);

        assert!((sample.position - 1.0).abs() < 0.001);
        assert!(sample.velocity.abs() < 0.02);
    }

    #[test]
    fn opening_spring_overshoots_but_the_attachment_stays_in_place() {
        let config = SpringConfig::panel();
        let mut spring = Spring::new(0.0, config);
        let start = Instant::now();
        spring.reverse_panel_at(start, 1.0, config);
        let peak = start + Duration::from_millis(390);
        assert!((1.019..1.022).contains(&spring.sample_at(peak).position));
        let attached = spring.sample_panel_at(peak);
        assert_eq!((attached.position, attached.velocity), (1.0, 0.0));
    }

    #[test]
    fn retargeting_starts_at_the_current_position_and_velocity() {
        let config = SpringConfig::panel();
        let before = evaluate(0.0, 1.0, 0.0, config, 0.18);
        let after = evaluate(before.position, 0.0, before.velocity, config, 0.0);

        assert!((after.position - before.position).abs() < 0.00001);
        assert!((after.velocity - before.velocity).abs() < 0.00001);
    }

    #[test]
    fn status_close_is_about_twelve_percent_faster_than_previous_profile() {
        fn settle_time(config: SpringConfig) -> f32 {
            let mut elapsed = 0.0;
            while elapsed < 1.3 {
                elapsed += 0.0005;
                let sample = evaluate(1.0, 0.0, 0.0, config, elapsed);
                if sample.position.abs() <= config.rest_delta
                    && sample.velocity.abs() <= config.rest_speed
                {
                    return elapsed;
                }
            }
            panic!("spring did not settle within the test window");
        }

        let previous = SpringConfig {
            stiffness: 240.0,
            damping: 30.0,
            mass: 1.0,
            rest_delta: 0.0015,
            rest_speed: 0.02,
            max_duration: Duration::from_millis(1500),
        };
        let previous_time = settle_time(previous);
        let new_time = settle_time(crate::motion::presets::STATUS_CLOSE);

        assert!(new_time < previous_time * 0.90);
        assert!(new_time > previous_time * 0.80);
    }

    #[test]
    fn status_close_has_a_small_controlled_overshoot() {
        let sample = evaluate(1.0, 0.0, 0.0, crate::motion::presets::STATUS_CLOSE, 0.42);
        assert!(sample.position < 0.0);
        assert!(sample.position > -0.003);
    }

    #[test]
    fn spring_supports_critical_and_overdamped_configs() {
        let mut critical = SpringConfig::panel();
        critical.damping = 2.0 * (critical.stiffness * critical.mass).sqrt();
        let critical_sample = evaluate(0.0, 1.0, 0.0, critical, 0.25);
        assert!(critical_sample.position > 0.0 && critical_sample.position < 1.0);

        let mut overdamped = SpringConfig::panel();
        overdamped.damping *= 1.5;
        let overdamped_sample = evaluate(0.0, 1.0, 0.0, overdamped, 0.25);
        assert!(overdamped_sample.position > 0.0 && overdamped_sample.position < 1.0);
    }
    #[test]
    fn closing_profile_is_slower_with_similar_damping_to_opening() {
        let opening = SpringConfig::panel_open();
        let closing = SpringConfig::panel_close();

        let opening_ratio = opening.damping / (2.0 * (opening.stiffness * opening.mass).sqrt());
        let closing_ratio = closing.damping / (2.0 * (closing.stiffness * closing.mass).sqrt());

        assert!(closing.stiffness < opening.stiffness);
        assert!((closing_ratio - opening_ratio).abs() < 0.005);
        let peak = evaluate(1.0, 0.0, 0.0, closing, 0.406);
        assert!((-0.022..-0.020).contains(&peak.position));
        assert!(closing.max_duration >= opening.max_duration);
    }

    #[test]
    fn changing_profile_does_not_change_position_or_velocity_at_retarget() {
        let opening = SpringConfig::panel_open();
        let closing = SpringConfig::panel_close();
        let before = evaluate(0.0, 1.0, 0.0, opening, 0.18);
        let after = evaluate(before.position, 0.0, before.velocity, closing, 0.0);

        assert!((after.position - before.position).abs() < 0.00001);
        assert!((after.velocity - before.velocity).abs() < 0.00001);
    }
}
