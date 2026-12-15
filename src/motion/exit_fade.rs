use amane::{Animation, Easing};

use crate::material::motion::{PANEL_EXIT_FADE_DURATION, PANEL_EXIT_OPACITY};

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
                .easing(Easing::InOut)
        });
        animation.to(if open { 1.0 } else { PANEL_EXIT_OPACITY });
        animation.value()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn exit_fade_stays_visible_until_hidden_and_resets_for_the_next_opening() {
        let mut fade = ExitFade(Some(Animation::new(1.0).duration(Duration::ZERO)));
        assert_eq!(fade.opacity(false, false), PANEL_EXIT_OPACITY);
        assert_eq!(fade.opacity(true, false), 1.0);
        assert_eq!(fade.opacity(false, false), PANEL_EXIT_OPACITY);
        assert_eq!(fade.opacity(false, true), 0.0);
        assert_eq!(fade.opacity(true, false), 1.0);
    }
}
