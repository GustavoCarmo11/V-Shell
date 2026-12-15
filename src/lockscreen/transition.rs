use std::time::Duration;

const BACKDROP_OPEN: Duration = Duration::from_millis(600);
const BACKDROP_CLOSE: Duration = Duration::from_millis(480);
const EXIT_DIM_HOLD: Duration = Duration::from_millis(180);
const CONTENT_DELAY: Duration = Duration::from_millis(130);
const CONTENT_FADE: Duration = crate::material::motion::EFFECTS_DEFAULT;
pub(super) const EXIT_DURATION: Duration = BACKDROP_CLOSE.saturating_add(EXIT_DIM_HOLD);

const STANDARD: [f32; 4] = [0.2, 0.0, 0.0, 1.0];

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub backdrop: f32,
    pub content_opacity: f32,
    pub dimming: f32,
}

pub(super) fn opening(elapsed: Duration, backdrop_elapsed: Option<Duration>) -> Frame {
    Frame {
        backdrop: backdrop_elapsed.map_or(0.0, |time| normalized(time, BACKDROP_OPEN)),
        content_opacity: normalized(elapsed.saturating_sub(CONTENT_DELAY), CONTENT_FADE),
        dimming: 0.0,
    }
}

pub(super) fn opening_active(elapsed: Duration, backdrop_elapsed: Option<Duration>) -> bool {
    elapsed < CONTENT_DELAY + CONTENT_FADE
        || backdrop_elapsed.is_some_and(|time| time < BACKDROP_OPEN)
}

pub(super) fn closing(origin: Frame, progress: f32) -> Frame {
    let elapsed = EXIT_DURATION.mul_f32(progress.clamp(0.0, 1.0));
    Frame {
        dimming: 1.0 - normalized(BACKDROP_CLOSE.saturating_sub(elapsed), BACKDROP_CLOSE),
        ..origin
    }
}

fn normalized(elapsed: Duration, duration: Duration) -> f32 {
    ease(elapsed.as_secs_f32() / duration.as_secs_f32(), STANDARD)
}

fn ease(progress: f32, [x1, y1, x2, y2]: [f32; 4]) -> f32 {
    let progress = progress.clamp(0.0, 1.0);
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
    fn backdrop_can_reveal_after_the_form_has_started_fading_in() {
        let instant = CONTENT_DELAY + CONTENT_FADE;
        let waiting = opening(instant, None);
        assert_eq!(waiting.content_opacity, 1.0);
        assert_eq!(waiting.backdrop, 0.0);
        assert!(opening_active(instant, Some(Duration::ZERO)));
        assert_eq!(opening(BACKDROP_OPEN, Some(BACKDROP_OPEN)).backdrop, 1.0);
    }

    #[test]
    fn unlocking_dims_the_backdrop_and_content_as_one_scene() {
        let origin = opening(BACKDROP_OPEN, Some(BACKDROP_OPEN));
        assert_eq!(closing(origin, 0.0).dimming, 0.0);
        let frame = closing(origin, 0.5);
        assert_eq!(frame.backdrop, origin.backdrop);
        assert_eq!(frame.content_opacity, origin.content_opacity);
        assert!(frame.dimming > 0.0 && frame.dimming < 1.0);
    }

    #[test]
    fn dimming_on_exit_retraces_the_entry_curve_over_the_shorter_duration() {
        let origin = opening(BACKDROP_OPEN, Some(BACKDROP_OPEN));
        for fraction in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let elapsed = BACKDROP_CLOSE.mul_f32(fraction);
            let progress = elapsed.as_secs_f32() / EXIT_DURATION.as_secs_f32();
            let reverse = BACKDROP_OPEN.mul_f32(1.0 - fraction);
            let expected = 1.0 - opening(reverse, Some(reverse)).backdrop;
            assert!((closing(origin, progress).dimming - expected).abs() < 0.00001);
        }
    }

    #[test]
    fn unlocking_holds_the_black_cover_before_releasing_the_session() {
        let origin = opening(BACKDROP_OPEN, Some(BACKDROP_OPEN));
        let almost_done = EXIT_DURATION - EXIT_DIM_HOLD / 2;
        let hold_progress = almost_done.as_secs_f32() / EXIT_DURATION.as_secs_f32();
        let frame = closing(origin, hold_progress);
        assert_eq!(frame.dimming, 1.0);
        assert_eq!(closing(origin, 1.0).dimming, 1.0);
    }
}
