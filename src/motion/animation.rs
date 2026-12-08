use std::time::Duration;

use amane::{Blend, Easing};

use super::MotionEpoch;

/// Shares Amane's easing and frame scheduling while respecting shell motion preferences.
pub struct Animation<T: Blend = f32> {
    inner: amane::Animation<T>,
    target: T,
    duration: Duration,
    easing: Easing,
    epoch: MotionEpoch,
}

impl<T: Blend> Animation<T> {
    pub fn new(value: T) -> Self {
        Self {
            inner: amane::Animation::new(value),
            target: value,
            duration: Duration::from_millis(200),
            easing: Easing::default(),
            epoch: MotionEpoch::current(),
        }
    }

    pub fn duration(mut self, duration: Duration) -> Self {
        self.inner = self.inner.duration(duration);
        self.duration = duration;
        self
    }

    pub fn easing(mut self, easing: Easing) -> Self {
        self.inner = self.inner.easing(easing);
        self.easing = easing;
        self
    }

    pub fn to(&mut self, target: T) {
        if target == self.target {
            return;
        }
        let epoch = MotionEpoch::current();
        if self.epoch != epoch {
            self.inner = amane::Animation::new(self.target)
                .duration(self.duration)
                .easing(self.easing);
            self.epoch = epoch;
        }
        self.target = target;
        self.inner.to(target);
    }

    pub fn value(&self) -> T {
        if self.epoch.is_current_and_enabled() {
            self.inner.value()
        } else {
            self.target
        }
    }
}
