use std::fs;
use std::time::Duration;

use amane::{Animation, Easing, Service};

use crate::material;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyLock {
    Caps,
    Num,
}

pub struct RailLocks {
    enabled: [bool; 2],
    order: [KeyLock; 2],
    opacity: [Animation<f32>; 2],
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
        }
    }
}

impl RailLocks {
    pub fn indicators(&self) -> [(KeyLock, f32); 2] {
        self.order
            .map(|key| (key, self.opacity[key as usize].value()))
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
}
