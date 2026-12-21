use std::time::Duration;

use amane::{End, InputArea, Parent, Rectangle, Start, Transform};

use crate::material::{motion, shape, space};
use crate::motion::{Motion, PanelId, PanelMotionSample, SpringConfig};

pub const RADIUS: f32 = shape::PANEL;
pub const MERGE_RADIUS: f32 = 24.0;
const TRAVEL: (f32, f32) = (182.0, 0.0);
const ANCHOR: f32 = crate::RAIL_WIDTH - space::SM;
const CLOSED_WIDTH: f32 = 40.0;
pub const CONTENT_FADE: Duration = motion::EFFECTS_MEDIUM;
pub const SECTION_RESIZE: SpringConfig = SpringConfig {
    damping: 23.5,
    ..SpringConfig::panel_resize()
};

pub fn sample(panel: PanelId, width: f32) -> PanelMotionSample {
    Motion::sample_bounded(panel, TRAVEL, ANCHOR + width - CLOSED_WIDTH)
}

#[derive(Clone, Copy)]
pub struct Geometry {
    pub bounds: [f32; 4],
    progress: f32,
    pub surface_signal: f32,
    deformation: Transform,
}

impl Geometry {
    pub fn new(motion: PanelMotionSample, width: f32, height: f32, top: f32) -> Self {
        let progress = motion.progress;
        let x = ANCHOR * progress;
        let width = CLOSED_WIDTH + (width - CLOSED_WIDTH) * progress;
        let t = motion.deformation;
        let right = x + (width + t.sx.abs() * width + t.kx.abs() * height) * 0.5;
        Self {
            bounds: [x, top, width, height],
            surface_signal: motion.surface_signal(
                crate::RAIL_WIDTH - right,
                crate::RAIL_WIDTH,
                MERGE_RADIUS,
            ),
            progress,
            deformation: motion.deformation,
        }
    }

    pub fn viewport(self, content: Rectangle) -> Rectangle {
        let [x, y, width, height] = self.bounds;
        Rectangle::new()
            .width(width)
            .height(height)
            .clip()
            .align_child(End, Start)
            .child(content)
            .transform_matrix(self.deformation)
            .translate(x - crate::RAIL_WIDTH, y)
    }

    /// The surface merges into the rail, while its content slides behind it.
    pub fn clip_to_rail(viewport: Rectangle) -> Rectangle {
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .translate(crate::RAIL_WIDTH, 0.0)
            .clip()
            .child(viewport)
    }

    pub fn matrix(self) -> [f32; 4] {
        let t = self.deformation;
        [t.sx, t.kx, t.ky, t.sy]
    }

    pub fn input(self, screen_width: f32, screen_height: f32) -> Option<InputArea> {
        if self.progress <= 0.001 {
            return None;
        }
        let [x, y, width, height] = self.bounds;
        let [sx, kx, ky, sy] = self.matrix();
        let center_x = x + width * 0.5;
        let center_y = y + height * 0.5;
        let extent_x = (sx.abs() * width + kx.abs() * height) * 0.5;
        let extent_y = (ky.abs() * width + sy.abs() * height) * 0.5;
        let left = (center_x - extent_x).floor().max(crate::RAIL_WIDTH);
        let top = (center_y - extent_y).floor().max(0.0);
        let right = (center_x + extent_x).ceil().min(screen_width);
        let bottom = (center_y + extent_y).ceil().min(screen_height);
        (right > left && bottom > top).then(|| InputArea {
            x: left as i32,
            y: top as i32,
            width: (right - left) as i32,
            height: (bottom - top) as i32,
        })
    }
}

pub fn smoothstep(value: f32) -> f32 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
