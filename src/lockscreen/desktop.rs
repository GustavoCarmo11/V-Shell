use std::collections::HashMap;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use amane::{Image, Lock, Service};
use serde_json::Value;

const BLUR_RADIUS: u32 = 12;
const MAX_CAPTURE_BYTES: u64 = 8 * 1024 * 1024;
const CAPTURE_WINDOW: Duration = Duration::from_millis(300);

#[derive(Default)]
struct DesktopCapture {
    pending: bool,
    images: HashMap<String, Image>,
}

impl Service for DesktopCapture {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

pub(super) fn reserve() -> bool {
    if Lock::read().active() {
        return false;
    }
    let mut capture = DesktopCapture::write();
    if capture.pending {
        return false;
    }
    *capture = DesktopCapture {
        pending: true,
        ..DesktopCapture::default()
    };
    true
}

pub(super) fn start() {
    if crate::game_mode::GameMode::status().enabled {
        Lock::start();
        DesktopCapture::write().pending = false;
        return;
    }
    let worker = thread::Builder::new().name("v-shell-lock-capture".into());
    if worker.spawn(capture_and_lock).is_err() {
        DesktopCapture::write().pending = false;
        Lock::start();
    }
}

pub(super) fn snapshot(output: &str) -> (Option<Image>, bool) {
    let capture = DesktopCapture::read();
    (capture.images.get(output).cloned(), capture.pending)
}

pub(crate) fn clear_if_unlocked() {
    let lock = Lock::read();
    if !lock.active() && !DesktopCapture::read().images.is_empty() {
        let mut capture = DesktopCapture::write();
        capture.images.clear();
    }
}

fn capture_and_lock() {
    let (sender, receiver) = mpsc::sync_channel(1);
    let _ = thread::Builder::new().spawn(move || {
        let _ = sender.send(capture_outputs());
    });
    let captures = receiver.recv_timeout(CAPTURE_WINDOW).unwrap_or_default();
    drop(receiver);

    // Decoding and blurring run after the request, so they cannot hold up the
    // compositor. If a capture overruns its deadline, the wallpaper covers it.
    Lock::start();
    let deadline = Instant::now() + Duration::from_millis(400);
    let images: HashMap<_, _> = captures
        .into_iter()
        .filter_map(|(name, png)| {
            Image::cover_blurred_png(&png, BLUR_RADIUS).map(|image| (name, image))
        })
        .collect();

    while !Lock::read().active() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    let lock = Lock::read();
    let mut capture = DesktopCapture::write();
    if lock.active() {
        capture.images = images;
    }
    capture.pending = false;
}

fn capture_outputs() -> Vec<(String, Vec<u8>)> {
    let outputs = bounded_output("0.08s", "hyprctl", &["-j", "monitors"], 64 * 1024)
        .map_or_else(Vec::new, |data| output_names(&data));
    thread::scope(|scope| {
        let jobs: Vec<_> = outputs
            .into_iter()
            .filter_map(|name| {
                thread::Builder::new()
                    .spawn_scoped(scope, move || {
                        let png = bounded_output(
                            "0.20s",
                            "grim",
                            &["-o", &name, "-s", "0.25", "-l", "0", "-"],
                            MAX_CAPTURE_BYTES,
                        )?;
                        Some((name, png))
                    })
                    .ok()
            })
            .collect();
        jobs.into_iter()
            .filter_map(|job| job.join().ok().flatten())
            .collect()
    })
}

fn output_names(json: &[u8]) -> Vec<String> {
    serde_json::from_slice::<Vec<Value>>(json)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|monitor| monitor["name"].as_str().map(str::to_owned))
        .filter(|name| !name.is_empty())
        .collect()
}

fn bounded_output(timeout: &str, command: &str, args: &[&str], limit: u64) -> Option<Vec<u8>> {
    let mut child = Command::new("timeout")
        .args(["--signal=KILL", timeout, command])
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut bytes = Vec::new();
    let read = child.stdout.take()?.take(limit + 1).read_to_end(&mut bytes);
    let status = child.wait().ok()?;
    (read.is_ok() && status.success() && !bytes.is_empty() && bytes.len() as u64 <= limit)
        .then_some(bytes)
}

#[cfg(test)]
#[test]
fn output_names_uses_only_named_outputs_from_hyprland() {
    assert_eq!(
        output_names(br#"[{"name":"eDP-1"},{"name":"DP-2"},{"name":""},{}]"#),
        ["eDP-1", "DP-2"]
    );
    assert!(output_names(b"not JSON").is_empty());
}

#[cfg(test)]
#[test]
fn capture_output_discards_truncated_and_failed_commands() {
    assert_eq!(
        bounded_output("1s", "printf", &["123"], 3).as_deref(),
        Some(b"123".as_slice())
    );
    assert!(bounded_output("1s", "printf", &["1234"], 3).is_none());
    assert!(bounded_output("1s", "false", &[], 3).is_none());
}
