use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use amane::Service;

const BAND_COUNT: usize = 32;
const FRAME_TIMEOUT: Duration = Duration::from_secs(2);
pub(super) type BandLevels = [u8; BAND_COUNT];

#[derive(Default)]
struct SpectrumState {
    enabled: bool,
    frame: Option<BandLevels>,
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
    SpectrumState::read().frame
}

fn publish(frame: Option<BandLevels>) {
    let state = SpectrumState::read();
    if !state.enabled || state.frame == frame {
        return;
    }
    drop(state);
    let mut state = SpectrumState::write();
    if state.enabled {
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
