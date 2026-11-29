use std::sync::atomic::{AtomicBool, Ordering};

use amane::Rectangle;

use crate::motion::{Motion, PanelId, PanelMotionSample, TRIGGER_HOVER_LEAVE_GRACE};

static KEYBOARD_OPEN: AtomicBool = AtomicBool::new(false);

/// Dashboard controls backed by the shared motion and deformation engine.
pub struct DrawerState;

impl DrawerState {
    pub fn open() {
        crate::launcher::LauncherState::clear_focus();
        crate::status_popouts::clear_wifi_focus();
        KEYBOARD_OPEN.store(true, Ordering::Relaxed);
        Motion::open(PanelId::Dashboard);
    }

    pub fn close() {
        KEYBOARD_OPEN.store(false, Ordering::Relaxed);
        Motion::close(PanelId::Dashboard);
    }

    pub fn hover_area(widget: Rectangle) -> Rectangle {
        widget.on_hover(|inside| {
            if inside && !Motion::is_open(PanelId::PowerMenu) {
                if !Self::is_open() {
                    KEYBOARD_OPEN.store(false, Ordering::Relaxed);
                    crate::launcher::LauncherState::clear_focus();
                    crate::status_popouts::clear_wifi_focus();
                }
                Motion::open(PanelId::Dashboard);
            } else if !inside && !KEYBOARD_OPEN.load(Ordering::Relaxed) {
                Motion::schedule_close(PanelId::Dashboard, TRIGGER_HOVER_LEAVE_GRACE);
            }
        })
    }

    /// Samples the panel with its actual vertical travel in logical pixels.
    pub fn sample(travel_y: f32) -> PanelMotionSample {
        Motion::sample(PanelId::Dashboard, (0.0, travel_y))
    }

    pub fn is_open() -> bool {
        Motion::is_open(PanelId::Dashboard)
    }
}
