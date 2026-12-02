use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::Duration;

use amane::Service;

#[derive(Default)]
struct Monitors(Mutex<HashMap<String, Option<MonitorBrightness>>>);

struct MonitorBrightness {
    level: Option<u8>,
    sender: mpsc::Sender<BrightnessRequest>,
}

impl Service for Monitors {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

pub fn level(output: &str) -> Option<u8> {
    let state = Monitors::read();
    let mut monitors = state.0.lock().unwrap_or_else(|error| error.into_inner());
    monitors
        .entry(output.to_owned())
        .or_insert_with(|| {
            Device::find(output).map(|device| start_monitor(output.to_owned(), device))
        })
        .as_ref()
        .and_then(|monitor| monitor.level)
}

enum BrightnessRequest {
    Set(u8),
    Refresh,
}

pub fn refresh(output: &str) {
    send_request(output, BrightnessRequest::Refresh);
}

pub fn set(output: &str, value: u8) {
    send_request(output, BrightnessRequest::Set(value.clamp(1, 100)));
}

fn send_request(output: &str, request: BrightnessRequest) {
    if let Some(Some(monitor)) = Monitors::read()
        .0
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(output)
    {
        let _ = monitor.sender.send(request);
    }
}

enum Device {
    Backlight(PathBuf),
    Ddc(u32),
}

impl Device {
    fn find(output: &str) -> Option<Self> {
        if is_internal(output) {
            find_backlight(output).map(Self::Backlight)
        } else {
            ddc_bus(output).map(Self::Ddc)
        }
    }

    fn poll_interval(&self) -> Duration {
        match self {
            Self::Backlight(_) => Duration::from_millis(500),
            Self::Ddc(_) => Duration::from_secs(10),
        }
    }

    fn read(&self) -> Option<(u8, u32)> {
        match self {
            Self::Backlight(path) => {
                let current = read_number(&path.join("brightness"))?;
                let max = read_number(&path.join("max_brightness"))?;
                level_for_raw(current, max)
            }
            Self::Ddc(bus) => {
                let output = ddc(*bus).args(["--brief", "getvcp", "10"]).output().ok()?;
                output
                    .status
                    .success()
                    .then(|| parse_level(&String::from_utf8_lossy(&output.stdout)))
                    .flatten()
            }
        }
    }

    fn write(&self, value: u8, max: u32) -> bool {
        let raw = (u64::from(value) * u64::from(max))
            .div_ceil(100)
            .to_string();
        match self {
            Self::Ddc(bus) => succeeds(ddc(*bus).args(["setvcp", "10", &raw])),
            Self::Backlight(path) => {
                let Some(name) = path.file_name() else {
                    return false;
                };
                succeeds(
                    Command::new("timeout")
                        .args([
                            "2s",
                            "brightnessctl",
                            "--quiet",
                            "--class=backlight",
                            "--device",
                        ])
                        .arg(name)
                        .args(["set", &raw]),
                ) || succeeds(
                    Command::new("busctl")
                        .args([
                            "--system",
                            "--timeout=2s",
                            "call",
                            "org.freedesktop.login1",
                            "/org/freedesktop/login1/session/auto",
                            "org.freedesktop.login1.Session",
                            "SetBrightness",
                            "ssu",
                            "backlight",
                        ])
                        .arg(name)
                        .arg(&raw),
                )
            }
        }
    }
}

pub fn is_internal(output: &str) -> bool {
    ["eDP-", "LVDS-", "DSI-"]
        .iter()
        .any(|prefix| output.starts_with(prefix))
}

fn succeeds(command: &mut Command) -> bool {
    command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn read_number(path: &Path) -> Option<u32> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn find_backlight(output: &str) -> Option<PathBuf> {
    fs::read_dir("/sys/class/backlight")
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| read_number(&path.join("max_brightness")).is_some_and(|max| max > 0))
        .max_by_key(|path| {
            let matches_output = fs::canonicalize(path).is_ok_and(|path| {
                path.ancestors().filter_map(Path::file_name).any(|name| {
                    name.to_str()
                        .and_then(|name| name.split_once('-'))
                        .is_some_and(|(card, connector)| {
                            card.starts_with("card") && connector == output
                        })
                })
            });
            let native =
                fs::read_to_string(path.join("type")).is_ok_and(|kind| kind.trim() == "raw");
            (matches_output, native)
        })
}

fn ddc_bus(output: &str) -> Option<u32> {
    fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .find_map(|entry| {
            let name = entry.file_name();
            let (card, connector) = name.to_str()?.split_once('-')?;
            if !card.starts_with("card") || connector != output {
                return None;
            }
            let link = fs::read_link(entry.path().join("ddc")).ok()?;
            link.file_name()?
                .to_str()?
                .strip_prefix("i2c-")?
                .parse()
                .ok()
        })
}

fn start_monitor(output: String, device: Device) -> MonitorBrightness {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut current = device.read();
        publish(&output, current);
        loop {
            let next = match receiver.recv_timeout(device.poll_interval()) {
                Ok(BrightnessRequest::Refresh) => device.read(),
                Ok(BrightnessRequest::Set(first)) => {
                    let debounce = match device {
                        Device::Backlight(_) => 24,
                        Device::Ddc(_) => 80,
                    };
                    thread::sleep(Duration::from_millis(debounce));
                    let value = receiver
                        .try_iter()
                        .filter_map(|request| match request {
                            BrightnessRequest::Set(value) => Some(value),
                            BrightnessRequest::Refresh => None,
                        })
                        .last()
                        .unwrap_or(first);
                    let Some((previous, max)) = current else {
                        continue;
                    };
                    if value == previous || !device.write(value, max) {
                        continue;
                    }
                    match device {
                        Device::Backlight(_) => device.read(),
                        Device::Ddc(_) => Some((value, max)),
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => device.read(),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            if next != current {
                current = next;
                publish(&output, current);
            }
        }
    });
    MonitorBrightness {
        level: None,
        sender,
    }
}

fn ddc(bus: u32) -> Command {
    let mut command = Command::new("timeout");
    command.args(["3s", "ddcutil", "--bus", &bus.to_string()]);
    command
}

fn parse_level(output: &str) -> Option<(u8, u32)> {
    let mut fields = output.split_whitespace();
    if (fields.next()?, fields.next()?, fields.next()?) != ("VCP", "10", "C") {
        return None;
    }
    level_for_raw(fields.next()?.parse().ok()?, fields.next()?.parse().ok()?)
}

fn level_for_raw(current: u32, max: u32) -> Option<(u8, u32)> {
    (max > 0).then(|| {
        let max_raw = u64::from(max);
        let percent = (u64::from(current) * 100 + max_raw / 2) / max_raw;
        (percent.min(100) as u8, max)
    })
}

fn publish(output: &str, result: Option<(u8, u32)>) {
    if let Some(Some(monitor)) = Monitors::write()
        .0
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get_mut(output)
    {
        monitor.level = result.map(|(level, _)| level);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ddc_brightness_with_monitor_specific_maximum() {
        assert_eq!(parse_level("VCP 10 C 85 255"), Some((33, 255)));
        assert_eq!(parse_level("VCP 10 C 255 255"), Some((100, 255)));
        assert_eq!(parse_level("VCP 10 C 10 0"), None);
        assert_eq!(parse_level("VCP 10 ERR"), None);
    }

    #[test]
    fn reads_backlight_steps_as_the_nearest_percent() {
        assert_eq!(level_for_raw(213, 21333), Some((1, 21333)));
        assert_eq!(level_for_raw(10666, 21333), Some((50, 21333)));
        assert_eq!(level_for_raw(21333, 21333), Some((100, 21333)));
        assert_eq!(level_for_raw(0, 0), None);
    }
}
