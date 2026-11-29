use std::collections::HashMap;
use std::fs;
use std::process::Command;
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::Duration;

use amane::{Brightness, Service};

#[derive(Default)]
struct DdcMonitors(Mutex<HashMap<String, Option<DdcMonitor>>>);

struct DdcMonitor {
    level: Option<u8>,
    sender: mpsc::Sender<u8>,
}

impl Service for DdcMonitors {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

pub fn level(output: &str) -> Option<u8> {
    if is_internal(output) {
        let brightness = Brightness::read();
        return brightness.present().then(|| brightness.percent());
    }

    let state = DdcMonitors::read();
    let mut monitors = state.0.lock().unwrap_or_else(|error| error.into_inner());
    monitors
        .entry(output.to_owned())
        .or_insert_with(|| ddc_bus(output).map(|bus| start_monitor(output.to_owned(), bus)))
        .as_ref()
        .and_then(|monitor| monitor.level)
}

pub fn set(output: &str, value: u8) {
    if is_internal(output) {
        Brightness::set(value.clamp(1, 100));
    } else if let Some(Some(monitor)) = DdcMonitors::read()
        .0
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(output)
    {
        let _ = monitor.sender.send(value.clamp(1, 100));
    }
}

fn is_internal(output: &str) -> bool {
    ["eDP-", "LVDS-", "DSI-"]
        .iter()
        .any(|prefix| output.starts_with(prefix))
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

fn start_monitor(output: String, bus: u32) -> DdcMonitor {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let bus = bus.to_string();
        let read = || {
            let result = ddc(&bus).args(["--brief", "getvcp", "10"]).output().ok()?;
            result
                .status
                .success()
                .then(|| parse_level(&String::from_utf8_lossy(&result.stdout)))
                .flatten()
        };

        let mut current = read();
        publish(&output, current);
        loop {
            match receiver.recv_timeout(Duration::from_secs(10)) {
                Ok(first) => {
                    // DDC transactions are slow. Apply only the most recent drag step.
                    thread::sleep(Duration::from_millis(80));
                    let value = receiver.try_iter().last().unwrap_or(first);
                    if let Some((previous, max)) = current {
                        let raw = (u64::from(value) * u64::from(max)).div_ceil(100);
                        if value != previous
                            && ddc(&bus)
                                .args(["setvcp", "10", &raw.to_string()])
                                .status()
                                .is_ok_and(|status| status.success())
                        {
                            current = Some((value, max));
                            publish(&output, current);
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let next = read();
                    if next != current {
                        current = next;
                        publish(&output, current);
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    DdcMonitor {
        level: None,
        sender,
    }
}

fn ddc(bus: &str) -> Command {
    let mut command = Command::new("timeout");
    command.args(["3s", "ddcutil", "--bus", bus]);
    command
}

fn parse_level(output: &str) -> Option<(u8, u32)> {
    let mut fields = output.split_whitespace();
    if (fields.next()?, fields.next()?, fields.next()?) != ("VCP", "10", "C") {
        return None;
    }
    let current = u64::from(fields.next()?.parse::<u32>().ok()?);
    let max = fields.next()?.parse::<u32>().ok()?;
    (max != 0).then(|| (((current * 100) / u64::from(max)).min(100) as u8, max))
}

fn publish(output: &str, result: Option<(u8, u32)>) {
    if let Some(Some(monitor)) = DdcMonitors::write()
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
}
