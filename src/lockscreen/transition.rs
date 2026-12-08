use std::time::Duration;

use amane::Blend;

// Match the standard and expressive phases in Caelestia's LockSurface,
// including the 1.3 duration multiplier in the local configuration.
const SMALL: u64 = 260;
const NORMAL: u64 = 520;
const LARGE: u64 = 780;
const FAST_SPATIAL: u64 = 455;
const DEFAULT_SPATIAL: u64 = 650;
const DEFAULT_EFFECTS: u64 = 260;
pub(super) const EXIT_DURATION: Duration = Duration::from_millis(LARGE);

const STANDARD: [f32; 4] = [0.2, 0.0, 0.0, 1.0];
const ACCEL: [f32; 4] = [0.3, 0.0, 1.0, 1.0];
const DECEL: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const FAST: [f32; 4] = [0.42, 1.67, 0.21, 0.9];
const SPATIAL: [f32; 4] = [0.38, 1.21, 0.22, 1.0];
const EFFECTS: [f32; 4] = [0.34, 0.8, 0.34, 1.0];

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub backdrop: f32,
    pub scale: f32,
    pub rotation: f32,
    pub expansion: f32,
    pub opacity: f32,
    pub icon_rotation: f32,
    pub icon_opacity: f32,
    pub form_scale: f32,
    pub form_opacity: f32,
}

pub(super) fn opening(elapsed: Duration, backdrop_elapsed: Option<Duration>) -> Frame {
    let elapsed = elapsed.as_secs_f32() * 1000.0;
    let expand = elapsed - FAST_SPATIAL as f32;
    let backdrop = backdrop_elapsed.map_or(0.0, |time| {
        ease(time.as_secs_f32() * 1000.0, LARGE, STANDARD)
    });
    Frame {
        backdrop,
        scale: ease(elapsed, FAST_SPATIAL, FAST),
        rotation: 180.0 + 180.0 * ease(elapsed, FAST_SPATIAL, ACCEL),
        expansion: ease(expand, DEFAULT_SPATIAL, SPATIAL),
        opacity: 1.0,
        icon_rotation: 180.0 + 180.0 * ease(expand, DEFAULT_SPATIAL, DECEL),
        icon_opacity: 1.0 - ease(expand, DEFAULT_EFFECTS, EFFECTS),
        form_scale: ease(expand, DEFAULT_SPATIAL, SPATIAL),
        form_opacity: ease(expand, DEFAULT_EFFECTS, EFFECTS),
    }
}

pub(super) fn opening_active(elapsed: Duration, backdrop_elapsed: Option<Duration>) -> bool {
    elapsed < Duration::from_millis(FAST_SPATIAL + DEFAULT_SPATIAL)
        || backdrop_elapsed.is_some_and(|time| time < Duration::from_millis(LARGE))
}

pub(super) fn opened() -> Frame {
    opening(
        Duration::from_millis(FAST_SPATIAL + DEFAULT_SPATIAL),
        Some(EXIT_DURATION),
    )
}

pub(super) fn closing(origin: Frame, progress: f32) -> Frame {
    let elapsed = progress * LARGE as f32;
    let spatial = 1.0 - ease(elapsed, DEFAULT_SPATIAL, SPATIAL);
    let standard = ease(elapsed, LARGE, STANDARD);
    Frame {
        backdrop: origin.backdrop * (1.0 - standard),
        expansion: origin.expansion * spatial,
        opacity: origin.opacity * (1.0 - ease(elapsed - SMALL as f32, NORMAL, STANDARD)),
        icon_opacity: f32::blend(origin.icon_opacity, 1.0, standard),
        form_scale: (origin.form_scale * spatial).max(0.0),
        form_opacity: origin.form_opacity * (1.0 - ease(elapsed, SMALL, STANDARD)),
        ..origin
    }
}

fn ease(elapsed: f32, duration: u64, [x1, y1, x2, y2]: [f32; 4]) -> f32 {
    let progress = (elapsed / duration as f32).clamp(0.0, 1.0);
    if progress == 0.0 || progress == 1.0 {
        return progress;
    }

    let cubic = |t: f32, a: f32, b: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let (mut left, mut right) = (0.0, 1.0);
    for _ in 0..18 {
        let middle = (left + right) * 0.5;
        if cubic(middle, x1, x2) < progress {
            left = middle;
        } else {
            right = middle;
        }
    }
    cubic((left + right) * 0.5, y1, y2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_reveals_the_blur_in_parallel_with_the_emblem() {
        let start = opening(Duration::ZERO, Some(Duration::ZERO));
        assert_eq!(start.scale, 0.0);
        let phase = Duration::from_millis(FAST_SPATIAL);
        let emblem = opening(phase, Some(phase));
        assert_eq!(emblem.rotation, 360.0);
        assert_eq!(emblem.icon_opacity, 1.0);
        assert_eq!(emblem.form_opacity, 0.0);
        assert!(emblem.backdrop > 0.0);
        let end = Duration::from_millis(FAST_SPATIAL + DEFAULT_SPATIAL);
        let form = opening(end, Some(end));
        assert_eq!(form.expansion, 1.0);
        assert_eq!(form.form_opacity, 1.0);
        assert_eq!(form.icon_opacity, 0.0);
        assert_eq!(form.backdrop, 1.0);
    }

    #[test]
    fn closing_starts_at_the_current_frame_and_finishes_with_the_blur_gone() {
        let time = Duration::from_millis(FAST_SPATIAL + DEFAULT_SPATIAL);
        let origin = opening(time, Some(time));
        let start = closing(origin, 0.0);
        assert_eq!(start.form_opacity, origin.form_opacity);
        assert_eq!(start.expansion, origin.expansion);
        let middle = closing(origin, 0.5);
        assert_eq!(middle.form_opacity, 0.0);
        assert!(middle.icon_opacity > 0.0);
        assert!(middle.opacity > 0.0);
        let end = closing(origin, 1.0);
        assert_eq!(end.opacity, 0.0);
        assert_eq!(end.expansion, 0.0);
        assert_eq!(end.backdrop, 0.0);
    }
}
