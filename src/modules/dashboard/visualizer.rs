use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use amane::Service;

const SAMPLE_COUNT: usize = 96;
const FRAME_TIMEOUT: Duration = Duration::from_secs(2);
pub(super) type Waveform = [i8; SAMPLE_COUNT];

#[derive(Default)]
struct WaveformState {
    enabled: bool,
    frame: Option<Waveform>,
}

impl Service for WaveformState {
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
        while WaveformState::read().enabled && last_frame.elapsed() < FRAME_TIMEOUT {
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
bars = {SAMPLE_COUNT}
sleep_timer = 0

[output]
method = raw
waveform = 1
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
    let current = WaveformState::read().enabled;
    if current != enabled {
        let mut state = WaveformState::write();
        state.enabled = enabled;
        if !enabled {
            state.frame = None;
        }
    }
}

pub(super) fn snapshot() -> Option<Waveform> {
    WaveformState::read().frame
}

fn publish(frame: Option<Waveform>) {
    let state = WaveformState::read();
    if !state.enabled || state.frame == frame {
        return;
    }
    drop(state);
    let mut state = WaveformState::write();
    if state.enabled {
        state.frame = frame;
    }
}

fn parse_frame(line: &str) -> Option<Waveform> {
    let mut values = [0i8; SAMPLE_COUNT * 2];
    let mut len = 0;
    for (index, value) in line.trim().split_terminator(';').enumerate() {
        let raw = value.trim().parse::<u8>().ok()?;
        *values.get_mut(index)? = raw.min(100) as i8 - 50;
        len += 1;
    }

    let mut frame = [0; SAMPLE_COUNT];
    if len == SAMPLE_COUNT {
        // Cava 1.0 emits the most recent sample first.
        for (sample, value) in frame.iter_mut().zip(values[..len].iter().rev()) {
            *sample = *value;
        }
    } else if len == values.len() {
        // Newer Cava sends a minimum and maximum per interval. Keep the
        // signed peak so excursions on either side of zero stay visible.
        for (sample, pair) in frame.iter_mut().zip(values.chunks_exact(2)) {
            *sample = if pair[0].abs() > pair[1].abs() {
                pair[0]
            } else {
                pair[1]
            };
        }
    } else {
        return None;
    }
    Some(frame)
}
