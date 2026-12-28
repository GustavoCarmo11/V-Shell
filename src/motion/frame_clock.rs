use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

thread_local! {
    static CLOCKS: RefCell<HashMap<String, FrameClock>> = RefCell::default();
    static FRAME: Cell<Option<Instant>> = const { Cell::new(None) };
}

// All panels on the same surface share one animation timestamp, even when
// building an earlier panel takes longer than usual. Input deadlines use wall time.
pub(crate) fn with_frame<T>(output: &str, render: impl FnOnce() -> T) -> T {
    let now = Instant::now();
    let time = CLOCKS.with_borrow_mut(|clocks| {
        let clock = match clocks.get_mut(output) {
            Some(clock) => clock,
            None => clocks.entry(output.to_owned()).or_default(),
        };
        clock.advance(now)
    });
    let previous = FRAME.replace(Some(time));
    let result = render();
    FRAME.set(previous);
    result
}

pub(super) fn sample_time() -> Instant {
    FRAME.get().unwrap_or_else(Instant::now)
}

#[derive(Default)]
struct FrameClock {
    last: Option<(Instant, Instant)>,
    period: f64,
}

impl FrameClock {
    fn advance(&mut self, now: Instant) -> Instant {
        let time = match self.last {
            Some((wall, visual)) if self.period != 0.0 => {
                let elapsed = now.saturating_duration_since(wall).as_secs_f64();
                if elapsed < self.period * 0.5 || elapsed > self.period * 1.5 {
                    // A skipped refresh, an extra redraw or an idle surface.
                    // Catch up immediately and learn the new cadence afresh.
                    self.period = 0.0;
                    now.max(visual)
                } else {
                    // Phase-lock to callbacks. Correct one fifth of the phase
                    // error per frame and track slower changes in refresh rate.
                    let since = now.saturating_duration_since(visual).as_secs_f64();
                    let error = since - self.period;
                    let bound = (self.period * 0.35).min(0.005);
                    let step = since - (error * 0.8).clamp(-bound, bound);
                    self.period += error * 0.05;
                    visual + Duration::from_secs_f64(step)
                }
            }
            Some((wall, visual)) => {
                let elapsed = now.saturating_duration_since(wall).as_secs_f64();
                if (0.003..=0.035).contains(&elapsed) {
                    self.period = elapsed;
                }
                now.max(visual)
            }
            None => now,
        };
        self.last = Some((now, time));
        time
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callback_jitter_does_not_turn_into_alternating_long_and_short_steps() {
        for hz in [60, 90, 120, 144, 240] {
            let mut clock = FrameClock::default();
            let start = Instant::now();
            let tick = Duration::from_secs_f64(1.0 / hz as f64);
            let mut previous = start;
            for i in 0..100 {
                let expected = start + tick * i;
                let arrival = if i > 2 && i % 2 == 0 {
                    expected + tick / 5
                } else {
                    expected
                };
                let time = clock.advance(arrival);
                if i > 2 {
                    let step = time.duration_since(previous);
                    assert!(step.abs_diff(tick) < tick / 16, "{hz} Hz: {step:?}");
                    assert!(time.max(arrival) - time.min(arrival) < tick / 4);
                }
                previous = time;
            }
            let missed = start + tick * 101;
            assert_eq!(clock.advance(missed), missed);
            let resumed = missed + Duration::from_secs(2);
            assert_eq!(clock.advance(resumed), resumed);
        }
    }
}
