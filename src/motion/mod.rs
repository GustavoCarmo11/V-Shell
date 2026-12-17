mod deformation;
mod exit_fade;
mod presets;
mod spring;

pub use exit_fade::ExitFade;
pub use spring::{Spring, SpringConfig};

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use amane::{Rectangle, Service, Transform, request_frame};

use self::deformation::BlobDeformer;
use self::presets::{
    LAUNCHER_CLOSE, LAUNCHER_OPEN, PANEL_CLOSE, PANEL_OPEN, POWER_MENU, STATUS_CLOSE,
};

/// Brief delay so re-entering a panel cancels an accidental hover exit.
pub const PANEL_HOVER_LEAVE_GRACE: Duration = Duration::from_millis(80);
/// Allows time to cross from a rail trigger into its panel's hit region.
pub const TRIGGER_HOVER_LEAVE_GRACE: Duration = Duration::from_millis(140);

const PANEL_LIMIT_APPROACH: f32 = 40.0;

/// Returns the position and slope as a panel approaches its attachment limit.
pub(crate) fn soft_panel_limit(position: f32, limit: f32) -> (f32, f32) {
    let approach = (limit * 0.125).min(PANEL_LIMIT_APPROACH);
    let remaining = (limit - position).max(0.0);
    if remaining >= approach {
        return (position, 1.0);
    }

    // Unit slope where the curve meets the free motion, zero at the limit.
    let t = remaining / approach;
    (limit - remaining * t * (2.0 - t), t * (4.0 - 3.0 * t))
}

#[cfg(test)]
#[test]
fn a_panel_arrives_at_its_attachment_limit_with_no_position_jump() {
    let limit = 500.0;
    let curve_start = limit - PANEL_LIMIT_APPROACH;
    let step = 0.25;

    assert_eq!(
        soft_panel_limit(curve_start - step, limit),
        (curve_start - step, 1.0)
    );
    let (position, slope) = soft_panel_limit(curve_start + step, limit);
    assert!((position - curve_start - step).abs() < 0.01);
    assert!((slope - 1.0).abs() < 0.02);
    let (position, slope) = soft_panel_limit(limit - step, limit);
    assert!(limit - position < 0.02);
    assert!(slope < 0.03);
    assert_eq!(soft_panel_limit(limit, limit), (limit, 0.0));
    assert_eq!(soft_panel_limit(limit + step, limit), (limit, 0.0));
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
}

/// Coherent sample shared by panel layout, hit testing and the surface shader.
#[derive(Clone, Copy, Debug)]
pub struct PanelMotionSample {
    /// Animated position from closed (0) to open (1).
    pub progress: f32,
    /// Derivative of progress, in normalized units per second.
    pub velocity: f32,
    /// Center-relative affine matrix used by the panel widget and its SDF.
    pub deformation: Transform,
    /// Destination state; it does not imply that the spring has settled.
    pub is_open: bool,
    pub settled: bool,
    pub content_opacity: f32,
}

struct PanelState {
    motion: Spring,
    deformer: BlobDeformer,
    close_deadline: Option<Instant>,
    exit_fade: ExitFade,
}

impl PanelState {
    fn new() -> Self {
        Self {
            motion: Spring::new(0.0, PANEL_OPEN),
            deformer: BlobDeformer::new(),
            close_deadline: None,
            exit_fade: ExitFade::default(),
        }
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
            .map(|panel| (panel, PanelState::new()))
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
    /// Binds panel hover and runs cleanup when the pointer leaves.
    /// The close is delayed so the cursor can cross a gap into another target.
    pub fn panel_hover_with_exit(
        panel: PanelId,
        widget: Rectangle,
        on_exit: impl Fn() + 'static,
    ) -> Rectangle {
        widget.on_hover(move |inside| {
            if inside {
                Self::open(panel);
            } else {
                Self::schedule_close(panel, PANEL_HOVER_LEAVE_GRACE);
                on_exit();
            }
        })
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
        if open {
            for (other, other_state) in inner.iter_mut() {
                if *other == panel || other_state.motion.target() < 0.5 {
                    continue;
                }
                other_state.close_deadline = None;
                other_state
                    .motion
                    .set_target_with_config(0.0, other.spring(false));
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
            panel_state
                .motion
                .set_target_with_config(target, panel.spring(open));
            dashboard_closed |= panel == PanelId::Dashboard && !open;
        }
        drop(inner);
        drop(state);
        if dashboard_closed {
            crate::wallpaper::WallpaperService::cancel_preview();
        }
    }

    /// Samples a panel and updates its deformation from the panel's path.
    /// `travel_per_progress` is the scene-space displacement for progress 0 -> 1.
    pub fn sample(panel: PanelId, travel_per_progress: (f32, f32)) -> PanelMotionSample {
        Self::sample_panel(panel, travel_per_progress, None)
    }

    /// Feed the deformer the velocity of the visible panel, including edge easing.
    pub fn sample_bounded(
        panel: PanelId,
        travel_per_progress: (f32, f32),
        edge_travel: f32,
    ) -> PanelMotionSample {
        Self::sample_panel(panel, travel_per_progress, Some(edge_travel))
    }

    fn sample_panel(
        panel: PanelId,
        travel_per_progress: (f32, f32),
        edge_travel: Option<f32>,
    ) -> PanelMotionSample {
        let state = MotionState::read();
        let mut inner = state
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let panel_state = inner
            .get_mut(&panel)
            .expect("PanelId must be registered in MotionState::new");

        let mut waiting_for_hover_destination = false;
        let mut dashboard_closed = false;
        if let Some(deadline) = panel_state.close_deadline {
            if Instant::now() >= deadline {
                panel_state.close_deadline = None;

                if panel_state.motion.target().abs() > f32::EPSILON {
                    panel_state
                        .motion
                        .set_target_with_config(0.0, panel.spring(false));
                    dashboard_closed = panel == PanelId::Dashboard;
                }
            } else {
                waiting_for_hover_destination = true;
            }
        }

        let movement = panel_state.motion.sample();
        let (progress, velocity) = match edge_travel {
            Some(_) if movement.position < 0.0 => (0.0, 0.0),
            Some(travel) => {
                let (position, slope) = soft_panel_limit(movement.position * travel, travel);
                (position / travel, slope * movement.velocity)
            }
            None => (movement.position, movement.velocity),
        };
        let velocity_x = velocity * finite_or_zero(travel_per_progress.0);
        let velocity_y = velocity * finite_or_zero(travel_per_progress.1);
        let deformation_active = panel_state.deformer.update(velocity_x, velocity_y);
        let deformation_strength = match panel {
            PanelId::Launcher => 0.55,
            PanelId::Dashboard => 0.64,
            PanelId::PowerMenu => 0.24,
            _ => 1.0,
        };
        let deformation = panel_state
            .deformer
            .matrix()
            .as_transform(deformation_strength);
        let target_is_open = panel_state.motion.target() >= 0.5;
        let settled = movement.settled && !deformation_active;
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
            velocity,
            deformation,
            is_open: target_is_open,
            settled,
            content_opacity,
        }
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
