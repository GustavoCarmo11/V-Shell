use std::fs;
use std::time::Duration;

use amane::Service;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyLock {
    Caps,
    Num,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct RailLocks([Option<KeyLock>; 2]);

impl RailLocks {
    pub fn active(self) -> impl Iterator<Item = KeyLock> {
        self.0.into_iter().flatten()
    }

    fn reconcile(&mut self, enabled: [bool; 2]) -> bool {
        let is_enabled = |key: &KeyLock| enabled[*key as usize];
        let newly_enabled = [KeyLock::Caps, KeyLock::Num]
            .into_iter()
            .filter(|key| is_enabled(key) && !self.0.contains(&Some(*key)));
        let mut next = Self::default();
        for (slot, key) in next
            .0
            .iter_mut()
            .zip(self.active().filter(is_enabled).chain(newly_enabled))
        {
            *slot = Some(key);
        }
        let changed = *self != next;
        *self = next;
        changed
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
        assert_eq!(
            locks.active().collect::<Vec<_>>(),
            [KeyLock::Num, KeyLock::Caps]
        );

        locks.reconcile([true, false]);
        locks.reconcile([true, true]);
        assert_eq!(
            locks.active().collect::<Vec<_>>(),
            [KeyLock::Caps, KeyLock::Num]
        );
    }
}
