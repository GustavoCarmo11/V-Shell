mod deformation;
mod exit_fade;
mod frame_clock;
mod presets;
mod spring;

pub use exit_fade::ExitFade;
pub(crate) use frame_clock::with_frame;
pub use spring::{Spring, SpringConfig};

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use amane::{Service, Transform, request_frame};

use self::deformation::{BlobDeformer, BlobState, PanelVelocity};
use self::presets::{
    LAUNCHER_CLOSE, LAUNCHER_OPEN, PANEL_CLOSE, PANEL_OPEN, POWER_MENU, STATUS_CLOSE,
};
use self::spring::SpringSample;

/// Brief delay so re-entering a panel cancels an accidental hover exit.
pub const PANEL_HOVER_LEAVE_GRACE: Duration = Duration::from_millis(80);
/// Allows time to cross from a rail trigger into its panel's hit region.
pub const TRIGGER_HOVER_LEAVE_GRACE: Duration = Duration::from_millis(140);

const CONTACT_DEPTH_GAIN: f32 = 1.25;
const CONTACT_PRESSURE_GAIN: f32 = 1.12;
const POWER_MENU_PRESSURE_GAIN: f32 = 0.46;
const STATUS_POPOUT_PRESSURE_GAIN: f32 = 0.37;
const TRAY_PRESSURE_GAIN: f32 = 0.36;

/// Vertical screen bounds in a panel's layout coordinates.
pub(crate) fn panel_screen_rows(
    panel_top: f32,
    panel_width: f32,
    panel_height: f32,
    screen_height: f32,
    deformation: Transform,
) -> Range<f32> {
    let half_height = panel_height * 0.5;
    let center = panel_top + half_height + deformation.ty;
    // Include both corners so a sheared row starts drawing as soon as either enters.
    let shear = deformation.ky.abs() * panel_width * 0.5;
    let first = half_height + (-center - shear) / deformation.sy;
    let last = half_height + (screen_height - center + shear) / deformation.sy;
    first..last
}

/// Returns the position and slope as a panel approaches its attachment limit.
fn soft_panel_limit(position: f32, limit: f32) -> (f32, f32) {
    if position <= 0.0 {
        return (position, 1.0);
    }
    if position >= limit {
        return (limit, 0.0);
    }

    // Ease the remaining distance continuously instead of switching curves
    // a fixed number of pixels from the edge. A cubic residual brings both
    // velocity and acceleration to zero at contact, independent of panel size.
    let x = position / limit;
    let remaining = 1.0 - x;
    let weight = 0.045 * x * x;
    let denominator = remaining + x * weight;
    let ratio = remaining / denominator;
    let residual = ratio * ratio;
    // Differentiate the same curve for the velocity driving the wobble.
    let slope = residual * (1.0 + 2.0 * weight * (x + 3.0 * remaining) / denominator);
    (position + (limit - position) * (1.0 - residual), slope)
}

#[cfg(test)]
#[test]
fn panel_limit_follows_its_derivative_and_joins_the_frame_at_rest() {
    for limit in [112.0, 336.0, 530.0, 680.0] {
        assert_eq!(soft_panel_limit(0.0, limit), (0.0, 1.0));
        assert_eq!(soft_panel_limit(limit, limit), (limit, 0.0));
        assert_eq!(soft_panel_limit(limit + 1.0, limit), (limit, 0.0));
        let step = limit * 0.0001;
        for i in 1..1000 {
            let x = limit * i as f32 / 1000.0;
            let (position, slope) = soft_panel_limit(x, limit);
            let before = soft_panel_limit(x - step, limit).0;
            let after = soft_panel_limit(x + step, limit).0;
            assert!((x..=limit).contains(&position) && slope >= 0.0);
            assert!((slope - (after - before) / (2.0 * step)).abs() < 0.002);
        }
    }
}

/// Start the gap after the outgoing content has cleared and keep drawing until it expires.
pub fn icon_gap_elapsed(deadline: &mut Option<Instant>, now: Instant, duration: Duration) -> bool {
    let until = *deadline.get_or_insert(now + duration);
    if now < until {
        request_frame();
        return false;
    }
    true
}

/// Stable identifiers for independent shell-panel transitions.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PanelId {
    Dashboard,
    Launcher,
    QuickSettings,
    Tray,
    PowerMenu,
    Media,
}

impl PanelId {
    const ALL: [Self; 6] = [
        Self::Dashboard,
        Self::Launcher,
        Self::QuickSettings,
        Self::Tray,
        Self::PowerMenu,
        Self::Media,
    ];

    fn surface_deformation(self, wobble: BlobState) -> (Transform, f32) {
        let stretch = match self {
            Self::Launcher => 0.68,
            Self::Dashboard => 0.49,
            Self::QuickSettings | Self::Tray => 0.75,
            Self::PowerMenu => 0.45,
            Self::Media => 1.0,
        };
        (
            wobble.matrix.as_transform(stretch),
            wobble.contact_pressure
                * match self {
                    Self::PowerMenu => POWER_MENU_PRESSURE_GAIN,
                    Self::QuickSettings => STATUS_POPOUT_PRESSURE_GAIN,
                    Self::Tray => TRAY_PRESSURE_GAIN,
                    _ => CONTACT_PRESSURE_GAIN,
                },
        )
    }

    fn spring(self, opening: bool) -> SpringConfig {
        match (self, opening) {
            (Self::Launcher, true) => LAUNCHER_OPEN,
            (Self::Launcher, false) => LAUNCHER_CLOSE,
            (Self::QuickSettings | Self::Tray, false) => STATUS_CLOSE,
            (Self::PowerMenu, _) => POWER_MENU,
            (_, true) => PANEL_OPEN,
            (_, false) => PANEL_CLOSE,
        }
    }

    fn wobble_speed(self) -> f32 {
        match self {
            Self::Launcher | Self::Dashboard => 1.12,
            _ => 1.0,
        }
    }
}

/// Coherent sample shared by panel layout, hit testing and the surface shader.
#[derive(Clone, Copy, Debug)]
pub struct PanelMotionSample {
    /// Animated position from closed (0) to open (1).
    pub progress: f32,
    /// Contact pressure decays independently after the edge enters the frame.
    contact_pressure: f32,
    /// Center-relative affine matrix used by the panel widget and its SDF.
    pub deformation: Transform,
    /// Destination state; it does not imply that the spring has settled.
    pub is_open: bool,
    pub settled: bool,
    pub content_opacity: f32,
}

impl PanelMotionSample {
    /// The shader's visibility slot also carries the contact depth (negative pixels).
    /// Penetration is measured from the inner wall to the last deformed panel edge.
    pub fn surface_signal(self, penetration: f32, thickness: f32, fillet: f32) -> f32 {
        let overlap = fillet * (1.0 - std::f32::consts::FRAC_1_SQRT_2);
        let depth = ((penetration - overlap) * CONTACT_DEPTH_GAIN).clamp(0.0, thickness);
        let sink = (depth * self.contact_pressure).min(thickness);
        if sink > 0.0 {
            -sink
        } else {
            self.progress.clamp(0.0, 1.0)
        }
    }
}

struct PanelState {
    id: PanelId,
    motion: Spring,
    deformer: BlobDeformer,
    travel: (f32, f32),
    settled: bool,
    last_sample: Instant,
    close_deadline: Option<Instant>,
    exit_fade: ExitFade,
}

impl PanelState {
    fn new(id: PanelId) -> Self {
        Self {
            id,
            motion: Spring::new(0.0, PANEL_OPEN),
            deformer: BlobDeformer::new(Instant::now(), id.wobble_speed()),
            travel: (0.0, 0.0),
            settled: true,
            last_sample: Instant::now(),
            close_deadline: None,
            exit_fade: ExitFade::default(),
        }
    }

    fn wobble_at(&mut self, now: Instant, movement: SpringSample) -> BlobState {
        if self.settled {
            return BlobState::REST;
        }
        let travel = self.travel;
        let motion = &self.motion;
        let rigid_return = self.id == PanelId::PowerMenu && motion.target() == 0.0;
        let state = self.deformer.sample(now, |time| {
            let movement = motion.sample_panel_at(time);
            let speed = movement.velocity;
            PanelVelocity {
                scene: if rigid_return || movement.position < 0.0 {
                    (0.0, 0.0)
                } else {
                    (speed * travel.0, speed * travel.1)
                },
                progress: movement.velocity,
            }
        });
        self.settled = movement.settled && state.at_rest();
        if self.settled { BlobState::REST } else { state }
    }

    fn retarget(&mut self, open: bool, now: Instant) {
        let now = now.max(self.last_sample);
        self.last_sample = now;
        // Finish the old trajectory up to the actual input event, including
        // the fractional tick, before changing direction.
        let state = self.wobble_at(now, self.motion.sample_panel_at(now));
        // An interrupted power-menu opening releases its existing stretch
        // naturally. The rigid return adds no new stretch.
        self.deformer.rebase(now, state);
        self.settled = false;
        let config = SpringConfig {
            // Position is normalized here; a 0.0015 snap is visible on large panels.
            rest_delta: 0.00005,
            rest_speed: 0.001,
            ..self.id.spring(open)
        };
        let target = if open { 1.0 } else { 0.0 };
        self.motion.reverse_panel_at(now, target, config);
    }
}

struct MotionState {
    // Reading the service registers the view dependency. The mutex allows a
    // frame sample to advance deformation physics without writing the Service
    // and recursively invalidating the window on every frame.
    inner: Mutex<HashMap<PanelId, PanelState>>,
}

impl Service for MotionState {
    fn new() -> Self {
        let panels = PanelId::ALL
            .into_iter()
            .map(|panel| (panel, PanelState::new(panel)))
            .collect();

        Self {
            inner: Mutex::new(panels),
        }
    }

    // The Amane frame clock drives active panel motions; no polling thread.
    fn listen() {}
}

/// Shared panel motion and BlobRect-style deformation engine.
pub struct Motion;

impl Motion {
    /// Keep an active panel visible while its pointer is inside.
    pub fn cancel_scheduled_close(panel: PanelId) {
        let state = MotionState::read();
        let mut inner = state
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(panel_state) = inner.get_mut(&panel) {
            panel_state.close_deadline = None;
        }
    }

    pub fn open(panel: PanelId) {
        Self::set_open(panel, true);
    }

    /// Explicit close for clicks/actions. Unlike hover exit, this is immediate.
    pub fn close(panel: PanelId) {
        Self::set_open(panel, false);
    }

    /// Delay closing one panel while the pointer crosses between hit regions.
    pub fn schedule_close(panel: PanelId, grace: Duration) {
        let state = MotionState::write();
        let mut inner = state
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let panel_state = inner
            .get_mut(&panel)
            .expect("PanelId must be registered in MotionState::new");

        let candidate = Instant::now() + grace;
        let should_request = if panel_state.motion.target() >= 0.5 {
            match panel_state.close_deadline {
                Some(existing) if existing <= candidate => false,
                _ => {
                    panel_state.close_deadline = Some(candidate);
                    true
                }
            }
        } else {
            false
        };

        drop(inner);
        drop(state);

        if should_request {
            request_frame();
        }
    }

    /// A Wayland pointer-leave can occur when crossing an input-region gap.
    /// Schedule all active panels, allowing whichever panel is entered next
    /// to cancel its own pending close. A panel's own exit handler can shorten
    /// this deadline when the cursor has actually left that panel.
    pub fn schedule_close_all(grace: Duration) {
        let state = MotionState::write();
        let mut inner = state
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let deadline = Instant::now() + grace;
        let mut scheduled = false;

        for panel_state in inner.values_mut() {
            if panel_state.motion.target() < 0.5 {
                continue;
            }

            match panel_state.close_deadline {
                Some(existing) if existing <= deadline => {}
                _ => {
                    panel_state.close_deadline = Some(deadline);
                    scheduled = true;
                }
            }
        }

        drop(inner);
        drop(state);

        if scheduled {
            request_frame();
        }
    }

    pub fn set_open(panel: PanelId, open: bool) {
        let state = MotionState::write();
        let mut inner = state
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut dashboard_closed = false;
        let now = Instant::now();
        if open {
            for (other, other_state) in inner.iter_mut() {
                if *other == panel || other_state.motion.target() < 0.5 {
                    continue;
                }
                other_state.close_deadline = None;
                other_state.retarget(false, now);
                dashboard_closed |= *other == PanelId::Dashboard;
            }
        }

        let panel_state = inner
            .get_mut(&panel)
            .expect("PanelId must be registered in MotionState::new");

        // Re-entering the trigger or panel cancels a pending delayed close,
        // even if the spring destination is already open.
        panel_state.close_deadline = None;

        let target = if open { 1.0 } else { 0.0 };

        // Ignore duplicate notifications without restarting the spring.
        if (panel_state.motion.target() - target).abs() > f32::EPSILON {
            // Retarget from the current position and velocity.
            panel_state.retarget(open, now);
            dashboard_closed |= panel == PanelId::Dashboard && !open;
        }
        drop(inner);
        drop(state);
        if dashboard_closed {
            crate::wallpaper::WallpaperService::cancel_preview();
        }
    }

    /// Sample the bounded path and its deformation at the same frame time.
    /// `travel_per_progress` is the scene-space displacement for progress 0 -> 1.
    pub fn sample(panel: PanelId, travel_per_progress: (f32, f32)) -> PanelMotionSample {
        let state = MotionState::read();
        let mut inner = state
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let panel_state = inner
            .get_mut(&panel)
            .expect("PanelId must be registered in MotionState::new");

        let now = Instant::now();
        let mut waiting_for_hover_destination = false;
        let mut dashboard_closed = false;
        if let Some(deadline) = panel_state.close_deadline {
            if now >= deadline {
                panel_state.close_deadline = None;

                if panel_state.motion.target().abs() > f32::EPSILON {
                    panel_state.retarget(false, now);
                    dashboard_closed = panel == PanelId::Dashboard;
                }
            } else {
                waiting_for_hover_destination = true;
            }
        }

        panel_state.travel = (
            finite_or_zero(travel_per_progress.0),
            finite_or_zero(travel_per_progress.1),
        );
        let now = frame_clock::sample_time().max(panel_state.last_sample);
        panel_state.last_sample = now;
        let movement = panel_state.motion.sample_panel_at(now);
        let progress = movement.position.max(0.0);
        let wobble = panel_state.wobble_at(now, movement);
        let (deformation, contact_pressure) = panel.surface_deformation(wobble);
        let target_is_open = panel_state.motion.target() >= 0.5;
        let settled = panel_state.settled;
        let content_opacity = panel_state.exit_fade.opacity(target_is_open, settled);
        drop(inner);
        drop(state);

        if dashboard_closed {
            crate::wallpaper::WallpaperService::cancel_preview();
        }

        if waiting_for_hover_destination || !settled {
            request_frame();
        }

        PanelMotionSample {
            progress,
            contact_pressure,
            deformation,
            is_open: target_is_open,
            settled,
            content_opacity,
        }
    }

    pub fn is_fully_closed(panel: PanelId) -> bool {
        let state = MotionState::read();
        let inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        let motion = &inner[&panel].motion;
        motion.target() == 0.0 && motion.sample().settled
    }

    pub fn is_open(panel: PanelId) -> bool {
        let state = MotionState::read();
        let inner = state
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        inner
            .get(&panel)
            .expect("PanelId must be registered in MotionState::new")
            .motion
            .target()
            >= 0.5
    }
}

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

#[cfg(test)]
mod panel_tests {
    use super::*;

    fn scales(panel: &mut PanelState, now: Instant) -> [f32; 2] {
        let matrix = panel
            .wobble_at(now, panel.motion.sample_panel_at(now))
            .matrix;
        [matrix.m00, matrix.m11]
    }

    #[test]
    fn reversing_near_either_edge_preserves_motion_and_promptly_changes_direction() {
        for id in [
            PanelId::Launcher,
            PanelId::Dashboard,
            PanelId::Tray,
            PanelId::QuickSettings,
            PanelId::PowerMenu,
        ] {
            for opening in [false, true] {
                for elapsed_ms in [210, 290, 390] {
                    let mut panel = PanelState::new(id);
                    let initial = Instant::now();
                    if !opening {
                        panel.retarget(true, initial);
                    }
                    let start = initial + Duration::from_secs(2);
                    panel.retarget(opening, start);
                    let reversal = start + Duration::from_millis(elapsed_ms);
                    let before = panel.motion.sample_panel_at(reversal);
                    panel.retarget(!opening, reversal);
                    let after = panel.motion.sample_panel_at(reversal);
                    assert!((after.position - before.position).abs() < 0.00001);
                    assert!((after.velocity - before.velocity).abs() < 0.00001);

                    let next = panel
                        .motion
                        .sample_panel_at(reversal + Duration::from_millis(32));
                    let direction = if opening { -1.0 } else { 1.0 };
                    let distance = (next.position - before.position.clamp(0.0, 1.0)) * direction;
                    assert!(
                        distance > 0.025,
                        "{id:?}, opening={opening}, {elapsed_ms}ms"
                    );
                    assert!(next.velocity * direction > 0.0);
                    let end = panel
                        .motion
                        .sample_panel_at(reversal + Duration::from_secs(2));
                    assert!(end.settled);
                    assert_eq!(end.position, if opening { 0.0 } else { 1.0 });
                }
            }
        }
    }

    #[test]
    fn another_toggle_during_braking_carries_the_current_motion() {
        for id in [
            PanelId::Launcher,
            PanelId::Dashboard,
            PanelId::Tray,
            PanelId::QuickSettings,
            PanelId::PowerMenu,
        ] {
            let mut panel = PanelState::new(id);
            let start = Instant::now();
            panel.retarget(true, start);
            for (ms, open) in [(220, false), (228, true), (247, false), (262, true)] {
                let now = start + Duration::from_millis(ms);
                let before = panel.motion.sample_panel_at(now);
                panel.retarget(open, now);
                let after = panel.motion.sample_panel_at(now);
                assert!((after.position - before.position).abs() < 0.00001);
                assert!((after.velocity - before.velocity).abs() < 0.00001);
            }
            assert_eq!(
                panel
                    .motion
                    .sample_panel_at(start + Duration::from_secs(2))
                    .position,
                1.0
            );
        }
    }

    #[test]
    fn contact_follows_the_entering_edge_and_releases_at_rest() {
        let mut sample = PanelMotionSample {
            progress: 0.02,
            contact_pressure: 1.0,
            deformation: Transform::IDENTITY,
            is_open: false,
            settled: false,
            content_opacity: 1.0,
        };
        assert_eq!(sample.surface_signal(4.0, 14.0, 16.0), sample.progress);
        assert!(sample.surface_signal(10.0, 14.0, 16.0) < -5.0);
        assert_eq!(sample.surface_signal(100.0, 14.0, 16.0), -14.0);
        sample.progress = 0.0;
        sample.contact_pressure = 0.5;
        assert_eq!(sample.surface_signal(100.0, 14.0, 16.0), -7.0);
        sample.contact_pressure = 0.0;
        assert_eq!(sample.surface_signal(100.0, 14.0, 16.0), 0.0);
        sample.progress = 0.02;
        assert_eq!(sample.surface_signal(10.0, 14.0, 16.0), sample.progress);
    }

    #[test]
    fn interrupted_power_menu_releases_stretch_without_snapping() {
        let mut panel = PanelState::new(PanelId::PowerMenu);
        panel.travel = (-120.0, 0.0);
        let start = Instant::now();
        let reversed = start + Duration::from_millis(120);
        panel.retarget(true, start);
        let sample = panel.wobble_at(reversed, panel.motion.sample_panel_at(reversed));
        assert!(panel.id.surface_deformation(sample).0.sx > 1.001);
        let scale = panel.id.surface_deformation(sample).0;
        panel.retarget(false, reversed);
        let mut peak = 0.0_f32;
        for ms in (0..=720).step_by(16) {
            let now = reversed + Duration::from_millis(ms);
            let movement = panel.motion.sample_panel_at(now);
            let sample = panel.wobble_at(now, movement);
            let (deformation, contact_pressure) = panel.id.surface_deformation(sample);
            if ms == 0 {
                assert_eq!((deformation.sx, deformation.sy), (scale.sx, scale.sy));
            } else if ms >= 640 {
                assert!((deformation.sx - 1.0).abs() < 0.0002);
                assert!((deformation.sy - 1.0).abs() < 0.0002);
            }
            let progress = movement.position.max(0.0);
            let sample = PanelMotionSample {
                progress,
                deformation,
                contact_pressure,
                is_open: false,
                settled: panel.settled,
                content_opacity: 0.0,
            };
            let frame = crate::BORDER_SIZE;
            peak = peak.max(-sample.surface_signal(
                frame - 120.0 * progress,
                frame,
                crate::material::shape::CONTROL,
            ));
        }
        assert!(
            (crate::BORDER_SIZE * 0.25..crate::BORDER_SIZE).contains(&peak),
            "contact depth: {peak}"
        );
    }

    #[test]
    fn launcher_frame_recedes_further_and_recovers_later_than_instantaneous_contact() {
        let mut panel = PanelState::new(PanelId::Launcher);
        let opened = Instant::now();
        let closed = opened + Duration::from_secs(2);
        let height = 516.0;
        let travel = height + crate::BORDER_SIZE;
        panel.travel = (0.0, -travel);
        panel.retarget(true, opened);
        panel.retarget(false, closed);
        let mut peaks = [0.0_f32; 2];
        let mut last_visible_ms = [0; 2];
        for ms in (0..1000).step_by(4) {
            let now = closed + Duration::from_millis(ms);
            let movement = panel.motion.sample_panel_at(now);
            let wobble = panel.wobble_at(now, movement);
            let progress = movement.position.max(0.0);
            let (deformation, contact_pressure) = panel.id.surface_deformation(wobble);
            let penetration =
                crate::BORDER_SIZE - travel * progress + height * (1.0 - deformation.sy) * 0.5;
            let speed = (-movement.velocity).clamp(0.0, 1.0);
            let overlap = crate::material::shape::CARD * (1.0 - std::f32::consts::FRAC_1_SQRT_2);
            let old = (penetration - overlap).clamp(0.0, crate::BORDER_SIZE)
                * speed
                * speed
                * (3.0 - 2.0 * speed);
            let sample = PanelMotionSample {
                progress,
                deformation,
                contact_pressure,
                is_open: false,
                settled: panel.settled,
                content_opacity: 0.0,
            };
            let new = -sample.surface_signal(
                penetration,
                crate::BORDER_SIZE,
                crate::material::shape::CARD,
            );
            for (i, depth) in [old, new].into_iter().enumerate() {
                peaks[i] = peaks[i].max(depth);
                if depth >= 0.5 {
                    last_visible_ms[i] = ms;
                }
            }
        }
        assert!(peaks[1] > peaks[0] + 1.0);
        assert!(last_visible_ms[1] > last_visible_ms[0] + 80);
    }

    #[test]
    fn all_panels_brake_gradually_and_depart_on_the_first_refresh() {
        for id in [
            PanelId::Launcher,
            PanelId::Dashboard,
            PanelId::QuickSettings,
            PanelId::Tray,
            PanelId::PowerMenu,
        ] {
            let mut panel = PanelState::new(id);
            let start = Instant::now();
            panel.retarget(true, start);
            let mut positions = [0.0; 4];
            for i in 0..=30 {
                let now = start + Duration::from_secs_f64(i as f64 / 60.0);
                positions.rotate_left(1);
                positions[3] = panel.motion.sample_panel_at(now).position;
                if i >= 14 {
                    // Bound the change in deceleration during the last part
                    // of the approach to two pixels for a 530 px panel.
                    let [a, b, c, d] = positions;
                    let jerk = (d - 3.0 * c + 3.0 * b - a).abs() * 530.0;
                    assert!(jerk < 2.0, "{id:?}, frame {i}: {jerk}");
                }
            }
            let close = start + Duration::from_secs(2);
            panel.retarget(false, close);
            let first = panel
                .motion
                .sample_panel_at(close + Duration::from_secs_f64(1.0 / 60.0));
            assert!(first.position < 0.985, "{id:?} stalled on departure");
        }
    }

    #[test]
    fn opening_slows_down_without_a_second_kick_before_the_rebound() {
        for (id, travel) in [
            (PanelId::Dashboard, (0.0, 592.0)),
            (PanelId::Launcher, (0.0, -530.0)),
            (PanelId::QuickSettings, (182.0, 0.0)),
            (PanelId::Tray, (182.0, 0.0)),
            (PanelId::PowerMenu, (-140.0, 0.0)),
        ] {
            let mut panel = PanelState::new(id);
            panel.travel = travel;
            let start = Instant::now();
            panel.retarget(true, start);
            let mut previous_speed = f32::INFINITY;
            for ms in 120..=420 {
                let now = start + Duration::from_millis(ms);
                let sample = panel.motion.sample_panel_at(now);
                let (position, speed) = (sample.position, sample.velocity);
                assert!((0.0..=1.0).contains(&position));
                assert!(
                    speed <= previous_speed + 0.0001,
                    "{id:?} accelerated at {ms} ms"
                );
                previous_speed = speed;
            }
        }
    }

    #[test]
    fn launcher_leading_edge_brakes_smoothly_and_keeps_its_rebound() {
        for hz in [60, 90, 120, 144, 240] {
            let mut panel = PanelState::new(PanelId::Launcher);
            let travel = 530.0;
            let height = travel - crate::BORDER_SIZE;
            panel.travel = (0.0, -travel);
            let start = Instant::now();
            panel.retarget(true, start);
            let mut peak = 0.0_f32;
            let mut last_position = 0.0;
            let mut last_step = f32::INFINITY;
            for frame in 1..=hz / 2 {
                let t = frame as f64 / hz as f64;
                let now = start + Duration::from_secs_f64(t);
                let sample = panel.motion.sample_panel_at(now);
                let progress = sample.position.max(0.0);
                let wobble = panel.wobble_at(now, sample);
                let scale = panel.id.surface_deformation(wobble).0.sy;
                let position = travel * progress + (scale - 1.0) * height * 0.5;
                let step = position - last_position;
                if (0.14..0.30).contains(&t) {
                    assert!(step < last_step, "second kick on frame {frame} at {hz} Hz");
                }
                peak = peak.max(position);
                last_position = position;
                last_step = step;
            }
            assert!((8.0..11.0).contains(&(peak - travel)));
            assert!(last_position < travel);
        }
    }

    #[test]
    fn panels_follow_the_same_wobble_across_refresh_rates_and_missed_frames() {
        for (id, travel) in [
            (PanelId::Dashboard, (0.0, 592.0)),
            (PanelId::Launcher, (0.0, -530.0)),
            (PanelId::QuickSettings, (182.0, 0.0)),
            (PanelId::Tray, (182.0, 0.0)),
            (PanelId::PowerMenu, (-140.0, 0.0)),
        ] {
            for hz in [30, 60, 120, 144] {
                let mut regular = PanelState::new(id);
                let mut sparse = PanelState::new(id);
                let start = Instant::now();
                for panel in [&mut regular, &mut sparse] {
                    panel.travel = travel;
                    panel.retarget(true, start);
                }
                let frame = Duration::from_secs_f64(1.0 / hz as f64);
                let mut next = start + frame;
                for ms in [159, 307, 499, 621, 791, 1031] {
                    let now = start + Duration::from_millis(ms);
                    while next < now {
                        scales(&mut regular, next);
                        next += frame;
                    }
                    let expected = scales(&mut regular, now);
                    let actual = scales(&mut sparse, now);
                    if ms == 159 {
                        assert!(expected.iter().any(|s| (1.0 - s).abs() > 0.001));
                    }
                    for (a, b) in actual.into_iter().zip(expected) {
                        assert!((a - b).abs() <= 0.00005, "{id:?}, {hz} Hz at {ms} ms");
                    }
                    if ms == 307 {
                        for panel in [&mut regular, &mut sparse] {
                            panel.retarget(false, now);
                        }
                        assert_eq!(scales(&mut sparse, now), actual);
                    }
                }
                assert_eq!(
                    scales(&mut sparse, start + Duration::from_secs(60)),
                    [1.0; 2]
                );
                assert!(sparse.settled);
            }
        }
    }
}
