use std::time::Duration;

const BACKDROP: Duration = Duration::from_millis(780);
const EXIT_DIM_HOLD: Duration = Duration::from_millis(120);
const CONTENT_DELAY: Duration = Duration::from_millis(130);
const CONTENT_FADE: Duration = crate::material::motion::EFFECTS_DEFAULT;
pub(super) const EXIT_DURATION: Duration = BACKDROP.saturating_add(EXIT_DIM_HOLD);

const STANDARD: [f32; 4] = [0.2, 0.0, 0.0, 1.0];

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub backdrop: f32,
    pub content_opacity: f32,
}

pub(super) fn opening(elapsed: Duration, backdrop_elapsed: Option<Duration>) -> Frame {
    Frame {
        backdrop: backdrop_elapsed.map_or(0.0, |time| normalized(time, BACKDROP)),
        content_opacity: normalized(elapsed.saturating_sub(CONTENT_DELAY), CONTENT_FADE),
    }
}

pub(super) fn opening_active(elapsed: Duration, backdrop_elapsed: Option<Duration>) -> bool {
    elapsed < CONTENT_DELAY + CONTENT_FADE || backdrop_elapsed.is_some_and(|time| time < BACKDROP)
}

pub(super) fn closing(origin: Frame, progress: f32) -> Frame {
    let elapsed = EXIT_DURATION.mul_f32(progress.clamp(0.0, 1.0));
    Frame {
        backdrop: origin.backdrop * normalized(BACKDROP.saturating_sub(elapsed), BACKDROP),
        content_opacity: origin.content_opacity * (1.0 - normalized(elapsed, CONTENT_FADE)),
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
        assert_eq!(opening(BACKDROP, Some(BACKDROP)).backdrop, 1.0);
    }

    #[test]
    fn unlocking_fades_content_before_black_cover() {
        let origin = opening(BACKDROP, Some(BACKDROP));
        assert_eq!(closing(origin, 0.0).backdrop, origin.backdrop);
        assert_eq!(closing(origin, 0.0).content_opacity, origin.content_opacity);
        let middle = closing(origin, 0.5);
        assert_eq!(middle.content_opacity, 0.0);
        assert!(middle.backdrop > 0.0);
    }

    #[test]
    fn dimming_on_exit_retraces_the_entry_at_the_same_speed() {
        let origin = opening(BACKDROP, Some(BACKDROP));
        for fraction in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let elapsed = BACKDROP.mul_f32(fraction);
            let progress = elapsed.as_secs_f32() / EXIT_DURATION.as_secs_f32();
            let reverse = BACKDROP.saturating_sub(elapsed);
            let expected = opening(reverse, Some(reverse)).backdrop;
            assert!((closing(origin, progress).backdrop - expected).abs() < 0.00001);
        }
    }

    #[test]
    fn unlocking_holds_the_black_cover_before_releasing_the_session() {
        let origin = opening(BACKDROP, Some(BACKDROP));
        let almost_done = EXIT_DURATION - EXIT_DIM_HOLD / 2;
        let hold_progress = almost_done.as_secs_f32() / EXIT_DURATION.as_secs_f32();
        let frame = closing(origin, hold_progress);
        assert_eq!(frame.backdrop, 0.0);
        assert_eq!(frame.content_opacity, 0.0);
        assert_eq!(closing(origin, 1.0).backdrop, 0.0);
    }
}
