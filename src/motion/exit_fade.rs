use amane::{Animation, Easing};

use crate::material::motion::{PANEL_EXIT_FADE_CURVE, PANEL_EXIT_FADE_DURATION};

#[derive(Default)]
pub struct ExitFade(Option<Animation<f32>>);

impl ExitFade {
    pub fn opacity(&mut self, open: bool, settled: bool) -> f32 {
        if !open && settled {
            self.0 = None;
            return 0.0;
        }
        if open && self.0.is_none() {
            return 1.0;
        }
        let animation = self.0.get_or_insert_with(|| {
            Animation::new(1.0)
                .duration(PANEL_EXIT_FADE_DURATION)
                .easing(Easing::Linear)
        });
        animation.to(if open { 1.0 } else { 0.0 });
        1.0 - fade_progress(1.0 - animation.value())
    }
}

fn fade_progress(time: f32) -> f32 {
    if time <= 0.0 || time >= 1.0 {
        return time.clamp(0.0, 1.0);
    }

    let [(x1, y1), (x2, y2)] = PANEL_EXIT_FADE_CURVE;
    let cubic = |t: f32, first: f32, second: f32| {
        let remaining = 1.0 - t;
        3.0 * remaining * t * (remaining * first + t * second) + t * t * t
    };
    // The horizontal coordinate is time. Find its position on the curve first.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..16 {
        let middle = (low + high) * 0.5;
        if cubic(middle, x1, x2) < time {
            low = middle;
        } else {
            high = middle;
        }
    }
    cubic((low + high) * 0.5, y1, y2).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn exit_fade_reaches_zero_even_before_the_panel_finishes_retracting() {
        let mut fade = ExitFade(Some(Animation::new(1.0).duration(Duration::ZERO)));
        assert_eq!(fade.opacity(false, false), 0.0);
        assert_eq!(fade.opacity(true, false), 1.0);
        assert_eq!(fade.opacity(false, false), 0.0);
        assert_eq!(fade.opacity(false, true), 0.0);
        assert_eq!(fade.opacity(true, false), 1.0);
    }

    #[test]
    fn fade_keeps_most_of_the_opacity_through_half_the_duration() {
        assert_eq!(fade_progress(0.0), 0.0);
        assert!((fade_progress(0.5) - 0.37203).abs() < 0.0001);
        assert_eq!(fade_progress(1.0), 1.0);
    }
}
