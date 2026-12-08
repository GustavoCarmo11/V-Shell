use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::motion::Animation;
use amane::{Easing, Service};

const BAND_COUNT: usize = 48;
const FRAME_TIMEOUT: Duration = Duration::from_secs(2);
pub(super) type BandLevels = [u8; BAND_COUNT];

struct SpectrumState {
    enabled: bool,
    run: u64,
    frame: Option<BandLevels>,
    gain: Animation<f32>,
}

impl SpectrumState {
    fn set_enabled(&mut self, enabled: bool) {
        if enabled && self.gain.value() <= 0.0 {
            self.frame = None;
        }
        self.enabled = enabled;
        self.run = self.run.wrapping_add(1);
        self.gain.to(if enabled { 1.0 } else { 0.0 });
    }
}

impl Service for SpectrumState {
    fn new() -> Self {
        Self {
            enabled: false,
            run: 0,
            frame: None,
            gain: spectrum_gain(),
        }
    }

    fn listen() {
        loop {
            let Some(run) = active_run() else {
                thread::sleep(Duration::from_millis(400));
                continue;
            };

            if let Ok(mut child) = Command::new("cava")
                .args(["-p", "/dev/stdin"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                capture(&mut child, run);
                let _ = child.kill();
                let _ = child.wait();
            }
            publish(run, None);
            if active_run() == Some(run) {
                thread::sleep(FRAME_TIMEOUT);
            }
        }
    }
}

fn spectrum_gain() -> Animation<f32> {
    Animation::new(0.0)
        .duration(crate::material::motion::SPATIAL_DEFAULT)
        .easing(Easing::InOut)
}

fn active_run() -> Option<u64> {
    let state = SpectrumState::read();
    state.enabled.then_some(state.run)
}

fn capture(child: &mut Child, run: u64) {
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
        while active_run() == Some(run) && last_frame.elapsed() < FRAME_TIMEOUT {
            match receive.recv_timeout(Duration::from_millis(200)) {
                Ok(frame) => {
                    last_frame = Instant::now();
                    publish(run, Some(frame));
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
framerate = 60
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

"#
    )
}

pub(super) fn set_enabled(enabled: bool) {
    if SpectrumState::read().enabled == enabled {
        return;
    }
    SpectrumState::write().set_enabled(enabled);
}

pub(super) fn clear() {
    let state = SpectrumState::read();
    if !state.enabled && state.frame.is_none() {
        return;
    }
    drop(state);
    let mut state = SpectrumState::write();
    state.enabled = false;
    state.run = state.run.wrapping_add(1);
    state.frame = None;
    state.gain = spectrum_gain();
}

pub(super) fn snapshot() -> (BandLevels, f32) {
    let state = SpectrumState::read();
    state
        .frame
        .map_or(([0; BAND_COUNT], 0.0), |frame| (frame, state.gain.value()))
}

fn publish(run: u64, frame: Option<BandLevels>) {
    let state = SpectrumState::read();
    if !state.enabled || state.run != run || state.frame == frame {
        return;
    }
    drop(state);
    let mut state = SpectrumState::write();
    if state.enabled && state.run == run {
        state.frame = frame;
    }
}

fn parse_frame(line: &str) -> Option<BandLevels> {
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
    fn pausing_invalidates_the_capture_but_keeps_its_last_frame_for_the_release() {
        let frame = [24; BAND_COUNT];
        let mut spectrum = SpectrumState {
            enabled: true,
            run: 3,
            frame: Some(frame),
            gain: Animation::new(1.0)
                .duration(crate::material::motion::SPATIAL_DEFAULT)
                .easing(Easing::InOut),
        };

        spectrum.set_enabled(false);
        assert!(!spectrum.enabled);
        assert_ne!(spectrum.run, 3);
        assert_eq!(spectrum.frame, Some(frame));
    }
}
