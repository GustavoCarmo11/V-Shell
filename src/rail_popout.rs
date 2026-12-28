use std::time::Duration;

use amane::{Color, End, InputArea, Parent, Point, Rectangle, Start, Text, Transform};

use crate::material::{FONT_BODY, motion, shape, space, type_size};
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

pub fn sample(panel: PanelId) -> PanelMotionSample {
    Motion::sample(panel, TRAVEL)
}

pub fn label(text: impl Into<String>, color: Color, size: f32) -> Text {
    Text::new(text)
        .font(FONT_BODY)
        .size(size + type_size::POPOUT_INCREMENT)
        .color(color)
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

    pub fn contains(self, point: Point) -> bool {
        self.viewport_point(point).is_some()
    }

    pub fn content_point(self, point: Point, content_width: f32) -> Option<Point> {
        let mut point = self.viewport_point(point)?;
        // Content is aligned to the right of the animated viewport.
        point.x += content_width - self.bounds[2];
        Some(point)
    }

    fn viewport_point(self, point: Point) -> Option<Point> {
        if point.x < crate::RAIL_WIDTH || self.progress <= 0.001 {
            return None;
        }
        let [x, y, width, height] = self.bounds;
        let half_width = width * 0.5;
        let half_height = height * 0.5;
        let inverse = self.deformation.invert()?;
        let (x, y) = inverse.map(point.x - x - half_width, point.y - y - half_height);
        (x.abs() <= half_width && y.abs() <= half_height).then_some(Point {
            x: x + half_width,
            y: y + half_height,
        })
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
#[test]
fn the_popout_hit_region_excludes_the_rail_and_tracks_its_deformation() {
    let panel = Geometry {
        bounds: [crate::RAIL_WIDTH - 8.0, 120.0, 300.0, 200.0],
        progress: 1.0,
        surface_signal: 1.0,
        deformation: Transform::from_scale(1.02, 0.98),
    };
    assert!(panel.contains(Point {
        x: crate::RAIL_WIDTH,
        y: 220.0
    }));
    assert!(!panel.contains(Point {
        x: crate::RAIL_WIDTH - 1.0,
        y: 220.0
    }));
    assert!(!panel.contains(Point {
        x: crate::RAIL_WIDTH + 1.0,
        y: 121.0
    }));
}

#[cfg(test)]
#[test]
fn pointer_maps_to_visible_content_as_the_viewport_opens() {
    let panel = Geometry {
        bounds: [crate::RAIL_WIDTH - 8.0, 120.0, 80.0, 100.0],
        progress: 0.25,
        surface_signal: 0.25,
        deformation: Transform::from_scale(1.0, 1.25),
    };
    let center = crate::RAIL_WIDTH + 32.0;
    let point = panel
        .content_point(
            Point {
                x: center,
                y: 195.0,
            },
            320.0,
        )
        .unwrap();
    assert_eq!((point.x, point.y), (280.0, 70.0));
    assert!(
        panel
            .content_point(
                Point {
                    x: crate::RAIL_WIDTH - 1.0,
                    y: 195.0
                },
                320.0
            )
            .is_none()
    );
}
