use std::time::Duration;

use amane::{Animation, Easing, End, InputArea, Parent, Rectangle, Start, Transform};

use crate::material::{motion, shape};
use crate::motion::{PanelMotionSample, SpringConfig};

pub const RADIUS: f32 = shape::PANEL;
pub const MERGE_RADIUS: f32 = 24.0;
pub const TRAVEL: (f32, f32) = (182.0, 0.0);
pub const CONTENT_FADE: Duration = motion::EFFECTS_MEDIUM;
pub const SECTION_RESIZE: SpringConfig = SpringConfig {
    damping: 23.5,
    ..SpringConfig::panel_resize()
};

pub struct ExitFade {
    animation: Animation<f32>,
    duration: Duration,
    closing_opacity: f32,
}

impl Default for ExitFade {
    fn default() -> Self {
        Self::new(CONTENT_FADE, 0.0)
    }
}

impl ExitFade {
    pub fn new(duration: Duration, closing_opacity: f32) -> Self {
        Self {
            animation: Animation::new(1.0).duration(duration).easing(Easing::InOut),
            duration,
            closing_opacity,
        }
    }

    pub fn opacity(&mut self, motion: PanelMotionSample) -> f32 {
        if !motion.is_open && motion.settled {
            *self = Self::new(self.duration, self.closing_opacity);
            return 0.0;
        }
        self.animation.to(if motion.is_open {
            1.0
        } else {
            self.closing_opacity
        });
        self.animation.value()
    }
}

#[derive(Clone, Copy)]
pub struct Geometry {
    pub bounds: [f32; 4],
    pub progress: f32,
    deformation: Transform,
}

impl Geometry {
    pub fn new(motion: PanelMotionSample, width: f32, height: f32, top: f32) -> Self {
        let progress = motion.progress.clamp(0.0, 1.0);
        Self {
            bounds: [
                52.0 * progress,
                top,
                40.0 + (width - 40.0) * progress,
                height,
            ],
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_fade_keeps_its_closing_opacity_after_reopening() {
        let closing = PanelMotionSample {
            progress: 0.5,
            velocity: -1.0,
            deformation: Transform::IDENTITY,
            is_open: false,
            settled: false,
        };
        let mut fade = ExitFade::new(Duration::ZERO, 0.85);
        assert_eq!(fade.opacity(closing), 0.85);
        assert_eq!(
            fade.opacity(PanelMotionSample {
                progress: 0.0,
                velocity: 0.0,
                settled: true,
                ..closing
            }),
            0.0
        );
        assert_eq!(
            fade.opacity(PanelMotionSample {
                is_open: true,
                ..closing
            }),
            1.0
        );
        assert_eq!(fade.opacity(closing), 0.85);
    }
}
