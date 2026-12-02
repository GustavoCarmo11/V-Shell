use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use amane::Service;

const BAND_COUNT: usize = 32;
const FRAME_TIMEOUT: Duration = Duration::from_secs(2);
type RawFrame = [u8; BAND_COUNT];
pub(super) type BandLevels = [f32; BAND_COUNT];

struct Envelope {
    from: BandLevels,
    target: RawFrame,
    started: Instant,
}

impl Envelope {
    fn sample(&self, now: Instant) -> BandLevels {
        let seconds = now.duration_since(self.started).as_secs_f32();
        std::array::from_fn(|i| {
            let target = f32::from(self.target[i]) / 100.0;
            let tau = if target > self.from[i] { 0.035 } else { 0.115 };
            let difference = (self.from[i] - target) * (-seconds / tau).exp();
            if difference.abs() < 0.001 {
                target
            } else {
                target + difference
            }
        })
    }
}

#[derive(Default)]
struct SpectrumState {
    enabled: bool,
    frame: Option<Envelope>,
}

impl Service for SpectrumState {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        loop {
            if !Self::read().enabled {
                thread::sleep(Duration::from_millis(400));
                continue;
            }

            if let Ok(mut child) = Command::new("cava")
                .args(["-p", "/dev/stdin"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                capture(&mut child);
                let _ = child.kill();
                let _ = child.wait();
            }
            publish(None);
            if Self::read().enabled {
                thread::sleep(FRAME_TIMEOUT);
            }
        }
    }
}

fn capture(child: &mut Child) {
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return;
    };
    if stdin.write_all(cava_config().as_bytes()).is_err() {
        return;
    }
    drop(stdin);

    // Keep the process owner responsive to pause/close even if stdout stalls.
    thread::scope(|scope| {
        let (send, receive) = sync_channel(1);
        scope.spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(frame) = parse_frame(&line)
                    && send.send(frame).is_err()
                {
                    break;
                }
            }
        });

        let mut last_frame = Instant::now();
        while SpectrumState::read().enabled && last_frame.elapsed() < FRAME_TIMEOUT {
            match receive.recv_timeout(Duration::from_millis(200)) {
                Ok(frame) => {
                    last_frame = Instant::now();
                    publish(Some(frame));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        drop(receive);
        let _ = child.kill();
    });
}

fn cava_config() -> String {
    format!(
        r#"[general]
framerate = 30
bars = {BAND_COUNT}
lower_cutoff_freq = 50
higher_cutoff_freq = 12000
sleep_timer = 0

[output]
method = raw
raw_target = /dev/stdout
channels = mono
data_format = ascii
ascii_max_range = 100
bar_delimiter = 59
frame_delimiter = 10

[smoothing]
noise_reduction = 55
"#
    )
}

pub(super) fn set_enabled(enabled: bool) {
    let current = SpectrumState::read().enabled;
    if current != enabled {
        let mut state = SpectrumState::write();
        state.enabled = enabled;
        if !enabled {
            state.frame = None;
        }
    }
}

pub(super) fn snapshot() -> Option<BandLevels> {
    let state = SpectrumState::read();
    let envelope = state.frame.as_ref()?;
    let bands = envelope.sample(Instant::now());
    if bands
        .iter()
        .zip(envelope.target)
        .any(|(value, target)| *value != f32::from(target) / 100.0)
    {
        amane::request_frame();
    }
    Some(bands)
}

fn publish(frame: Option<RawFrame>) {
    let state = SpectrumState::read();
    if !state.enabled || state.frame.as_ref().map(|frame| frame.target) == frame {
        return;
    }
    drop(state);
    let mut state = SpectrumState::write();
    if state.enabled {
        let now = Instant::now();
        state.frame = frame.map(|target| Envelope {
            from: state
                .frame
                .as_ref()
                .map(|old| old.sample(now))
                .unwrap_or([0.0; BAND_COUNT]),
            target,
            started: now,
        });
    }
}

fn parse_frame(line: &str) -> Option<RawFrame> {
    let mut fields = line.trim().split_terminator(';');
    let mut frame = [0; BAND_COUNT];
    for band in &mut frame {
        *band = fields.next()?.trim().parse::<u8>().ok()?.min(100);
    }
    fields.next().is_none().then_some(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_band_retargets_continuously_and_decays_to_silence() {
        let now = Instant::now();
        let peak = Envelope {
            from: [0.0; BAND_COUNT],
            target: [100; BAND_COUNT],
            started: now,
        };
        let change = now + Duration::from_millis(33);
        let level = peak.sample(change);
        assert!(level[0] > 0.0 && level[0] < 1.0);
        let decay = Envelope {
            from: level,
            target: [0; BAND_COUNT],
            started: change,
        };
        assert_eq!(decay.sample(change), level);
        assert!(decay.sample(change + Duration::from_millis(33))[0] < level[0]);
        assert_eq!(
            decay.sample(change + Duration::from_secs(1)),
            [0.0; BAND_COUNT]
        );
    }
}
