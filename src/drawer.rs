use std::cell::Cell;
use std::time::Duration;

use amane::Rectangle;

use crate::motion::{
    Motion, PANEL_HOVER_LEAVE_GRACE, PanelId, PanelMotionSample, TRIGGER_HOVER_LEAVE_GRACE,
};

thread_local! {
    static KEYBOARD_OPEN: Cell<bool> = const { Cell::new(false) };
}

/// Dashboard controls backed by the shared motion and deformation engine.
pub struct DrawerState;

impl DrawerState {
    pub fn open() {
        crate::launcher::LauncherState::clear_focus();
        crate::status_popouts::clear_wifi_focus();
        KEYBOARD_OPEN.set(true);
        Motion::open(PanelId::Dashboard);
    }

    pub fn close() {
        KEYBOARD_OPEN.set(false);
        Motion::close(PanelId::Dashboard);
    }

    pub fn keep_open_for_keyboard() {
        if !KEYBOARD_OPEN.replace(true) {
            Motion::open(PanelId::Dashboard);
        }
    }

    pub fn origin_hover(widget: Rectangle) -> Rectangle {
        widget.on_hover(|inside| {
            if inside {
                if !Self::is_open() {
                    KEYBOARD_OPEN.set(false);
                    crate::launcher::LauncherState::clear_focus();
                    crate::status_popouts::clear_wifi_focus();
                }
                Motion::open(PanelId::Dashboard);
            } else {
                Self::schedule_hover_close(TRIGGER_HOVER_LEAVE_GRACE);
            }
        })
    }

    pub fn panel_hover(widget: Rectangle) -> Rectangle {
        widget.on_hover(|inside| {
            if inside && Self::is_open() {
                Motion::open(PanelId::Dashboard);
            } else if !inside {
                Self::schedule_hover_close(PANEL_HOVER_LEAVE_GRACE);
            }
        })
    }

    fn schedule_hover_close(grace: Duration) {
        if !KEYBOARD_OPEN.get() {
            Motion::schedule_close(PanelId::Dashboard, grace);
        }
    }

    /// Samples the panel with its actual vertical travel in logical pixels.
    pub fn sample(travel_y: f32) -> PanelMotionSample {
        Motion::sample(PanelId::Dashboard, (0.0, travel_y))
    }

    pub fn is_open() -> bool {
        Motion::is_open(PanelId::Dashboard)
    }
}
