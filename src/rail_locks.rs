use std::fs;
use std::time::Duration;

use amane::Service;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct RailLocks {
    pub caps: bool,
    pub num: bool,
}

impl Service for RailLocks {
    fn new() -> Self {
        let mut locks = Self::default();
        locks.update();
        locks
    }

    fn interval() -> Duration {
        Duration::from_millis(250)
    }

    fn update(&mut self) -> bool {
        let mut next = Self::default();
        if let Ok(entries) = fs::read_dir("/sys/class/leds") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else { continue };
                let enabled = if name.ends_with("::capslock") {
                    &mut next.caps
                } else if name.ends_with("::numlock") {
                    &mut next.num
                } else {
                    continue;
                };
                *enabled |= fs::read_to_string(entry.path().join("brightness"))
                    .ok()
                    .and_then(|value| value.trim().parse::<u16>().ok())
                    .is_some_and(|value| value > 0);
            }
        }
        let changed = *self != next;
        *self = next;
        changed
    }
}
