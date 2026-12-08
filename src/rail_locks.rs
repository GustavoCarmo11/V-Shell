use std::fs;
use std::time::Duration;

use amane::{Easing, Service};

use crate::material;
use crate::motion::Animation;

pub const ICON_SIZE: f32 = 18.0;
const ICON_GAP: f32 = material::space::MD;
const CLOCK_GAP: f32 = material::space::XL;
const BOTTOM_CENTER: f32 = CLOCK_GAP + ICON_SIZE * 0.5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyLock {
    Caps,
    Num,
}

pub struct LockIndicator {
    pub key: KeyLock,
    pub center_above_clock: f32,
    pub opacity: f32,
}

pub struct RailLocks {
    enabled: [bool; 2],
    order: [KeyLock; 2],
    opacity: [Animation<f32>; 2],
    centers: [Animation<f32>; 2],
    occupied_height: Animation<f32>,
}

impl Default for RailLocks {
    fn default() -> Self {
        Self {
            enabled: [false; 2],
            order: [KeyLock::Caps, KeyLock::Num],
            opacity: std::array::from_fn(|_| {
                Animation::new(0.0)
                    .duration(material::motion::EFFECTS_FAST)
                    .easing(Easing::InOut)
            }),
            centers: std::array::from_fn(|_| slide(BOTTOM_CENTER)),
            occupied_height: slide(0.0),
        }
    }
}

fn slide(value: f32) -> Animation<f32> {
    Animation::new(value)
        .duration(material::motion::SPATIAL_FAST)
        .easing(Easing::InOut)
}

impl RailLocks {
    pub fn layout(&self) -> ([LockIndicator; 2], f32) {
        let indicators = self.order.map(|key| LockIndicator {
            key,
            center_above_clock: self.centers[key as usize].value(),
            opacity: self.opacity[key as usize].value(),
        });
        (indicators, self.occupied_height.value())
    }

    fn reconcile(&mut self, enabled: [bool; 2]) -> bool {
        if self.enabled == enabled {
            return false;
        }
        for key in [KeyLock::Caps, KeyLock::Num] {
            let i = key as usize;
            if enabled[i] && !self.enabled[i] && self.order[0] == key {
                self.order.swap(0, 1);
            }
            self.opacity[i].to(if enabled[i] { 1.0 } else { 0.0 });
        }
        let mut count = 0;
        for key in self
            .order
            .into_iter()
            .rev()
            .filter(|key| enabled[*key as usize])
        {
            self.centers[key as usize].to(BOTTOM_CENTER + count as f32 * (ICON_SIZE + ICON_GAP));
            count += 1;
        }
        self.occupied_height.to(match count {
            0 => 0.0,
            1 => CLOCK_GAP + ICON_SIZE,
            _ => CLOCK_GAP + 2.0 * ICON_SIZE + ICON_GAP,
        });
        self.enabled = enabled;
        true
    }
}

impl Service for RailLocks {
    fn new() -> Self {
        let mut locks = Self::default();
        locks.update();
        locks
    }

    fn interval() -> Duration {
        Duration::from_millis(80)
    }

    fn update(&mut self) -> bool {
        let mut enabled = [false; 2];
        if let Ok(entries) = fs::read_dir("/sys/class/leds") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else { continue };
                let key = if name.ends_with("::capslock") {
                    KeyLock::Caps
                } else if name.ends_with("::numlock") {
                    KeyLock::Num
                } else {
                    continue;
                };
                enabled[key as usize] |= fs::read_to_string(entry.path().join("brightness"))
                    .ok()
                    .and_then(|value| value.trim().parse::<u16>().ok())
                    .is_some_and(|value| value > 0);
            }
        }
        self.reconcile(enabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reactivated_lock_goes_after_the_lock_that_is_still_active() {
        let mut locks = RailLocks::default();
        locks.reconcile([false, true]);
        locks.reconcile([true, true]);
        assert_eq!(locks.order, [KeyLock::Num, KeyLock::Caps]);

        locks.reconcile([true, false]);
        locks.reconcile([true, true]);
        assert_eq!(locks.order, [KeyLock::Caps, KeyLock::Num]);
    }

    #[test]
    fn removing_the_lower_lock_keeps_the_surviving_icon_and_tray_at_their_initial_positions() {
        let mut locks = RailLocks::default();
        locks.reconcile([true, false]);
        locks.reconcile([true, true]);
        let upper_center = BOTTOM_CENTER + ICON_SIZE + ICON_GAP;
        let occupied_height = CLOCK_GAP + 2.0 * ICON_SIZE + ICON_GAP;
        let duration = Duration::from_secs(60);
        locks.centers[KeyLock::Caps as usize] = slide(upper_center).duration(duration);
        locks.occupied_height = slide(occupied_height).duration(duration);
        locks.opacity = std::array::from_fn(|_| Animation::new(1.0));

        locks.reconcile([true, false]);
        let ([caps, _], height) = locks.layout();
        assert_eq!(caps.key, KeyLock::Caps);
        assert!((caps.center_above_clock - upper_center).abs() < 1.0);
        assert!((height - occupied_height).abs() < 1.0);
    }
}
