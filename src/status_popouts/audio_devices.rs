use std::process::Command;
use std::sync::{Mutex, OnceLock, mpsc};
use std::thread;
use std::time::Duration;

use amane::Service;
use serde_json::Value;

use super::{StatusSection, active_section};
use crate::motion::{Motion, PanelId};

static AUDIO_REQUEST: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct AudioDevice {
    pub(super) name: String,
    pub(super) description: String,
    bluetooth: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Direction {
    Output,
    Input,
}

impl Direction {
    pub(super) fn kind(self) -> &'static str {
        match self {
            Self::Output => "sink",
            Self::Input => "source",
        }
    }
}

#[derive(Default, Eq, PartialEq)]
pub(super) struct AudioDevices {
    pub(super) outputs: Vec<AudioDevice>,
    pub(super) inputs: Vec<AudioDevice>,
    pub(super) default_output: String,
    pub(super) default_input: String,
}

impl Service for AudioDevices {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        // Populate the initial list before the first opening sets the panel height.
        let mut first = true;
        loop {
            if first
                || (active_section() == StatusSection::Audio
                    && Motion::is_open(PanelId::QuickSettings))
            {
                first = false;
                {
                    let _request = AUDIO_REQUEST
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    Self::refresh();
                }
                thread::sleep(Duration::from_millis(750));
            } else {
                thread::sleep(Duration::from_millis(250));
            }
        }
    }
}

impl AudioDevices {
    fn refresh() {
        let Some(next) = Self::fetch() else {
            return;
        };
        if *Self::read() != next {
            *Self::write() = next;
        }
    }

    fn fetch() -> Option<Self> {
        let sinks = pactl(&["-f", "json", "list", "sinks"])?;
        let sources = pactl(&["-f", "json", "list", "sources"])?;
        let default_output = default_device(Direction::Output);
        let default_input = default_device(Direction::Input);
        let previous = Self::read();
        let default_output = default_output.unwrap_or_else(|| previous.default_output.clone());
        let default_input = default_input.unwrap_or_else(|| previous.default_input.clone());
        let mut outputs = parse_devices(&sinks, Direction::Output, &default_output)?;
        let mut inputs = parse_devices(&sources, Direction::Input, &default_input)?;
        keep_order(&mut outputs, &previous.outputs);
        keep_order(&mut inputs, &previous.inputs);
        Some(Self {
            outputs,
            inputs,
            default_output,
            default_input,
        })
    }

    pub(super) fn select(direction: Direction, name: String) {
        static REQUESTS: OnceLock<mpsc::Sender<(Direction, String)>> = OnceLock::new();
        let sender = REQUESTS.get_or_init(|| {
            let (sender, receiver) = mpsc::channel::<(Direction, String)>();
            thread::spawn(move || {
                for (direction, name) in receiver {
                    let _request = AUDIO_REQUEST
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    let command = format!("set-default-{}", direction.kind());
                    if pactl(&[&command, &name]).is_some() {
                        let mut devices = Self::write();
                        match direction {
                            Direction::Output => devices.default_output = name,
                            Direction::Input => devices.default_input = name,
                        }
                    }
                }
            });
            sender
        });
        let _ = sender.send((direction, name));
    }
}

fn pactl(args: &[&str]) -> Option<Vec<u8>> {
    let output = Command::new("timeout")
        .args(["2s", "pactl"])
        .args(args)
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

fn default_device(direction: Direction) -> Option<String> {
    let command = format!("get-default-{}", direction.kind());
    let output = pactl(&[&command])?;
    Some(String::from_utf8_lossy(&output).trim().to_owned())
}

fn parse_devices(json: &[u8], direction: Direction, default: &str) -> Option<Vec<AudioDevice>> {
    let entries: Vec<Value> = serde_json::from_slice(json).ok()?;
    let mut devices: Vec<_> = entries
        .into_iter()
        .filter_map(|entry| {
            let name = entry.get("name")?.as_str()?;
            if matches!(direction, Direction::Input) && name.ends_with(".monitor") {
                return None;
            }
            let bluetooth = name.starts_with("bluez_")
                || name.starts_with("bluez.")
                || entry
                    .pointer("/properties/device.bus")
                    .and_then(Value::as_str)
                    == Some("bluetooth");
            let description = entry
                .get("description")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .unwrap_or(name);
            Some(AudioDevice {
                name: name.to_owned(),
                description: description.to_owned(),
                bluetooth,
            })
        })
        .collect();
    devices.sort_by_key(|device| (device.name != default, !device.bluetooth));
    Some(devices)
}

fn keep_order(devices: &mut [AudioDevice], previous: &[AudioDevice]) {
    // Refreshes can change the default without changing the set of devices.
    // Keep those rows in place so the selection cannot move under the cursor.
    let position = |device: &AudioDevice| previous.iter().position(|old| old.name == device.name);
    if devices.len() == previous.len() && devices.iter().all(|device| position(device).is_some()) {
        devices.sort_by_cached_key(position);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bluetooth_output_is_visible_after_four_internal_outputs() {
        let json = br#"[
            {"name":"hdmi3"}, {"name":"hdmi2"}, {"name":"hdmi1"}, {"name":"speakers"},
            {"name":"bluez_output.headset", "description":"Headset"},
            {"name":"wireless", "properties":{"device.bus":"bluetooth"}}
        ]"#;
        let devices = parse_devices(json, Direction::Output, "speakers").unwrap();
        assert_eq!(devices.len(), 6);
        assert_eq!(devices[0].name, "speakers");
        assert_eq!(devices[1].description, "Headset");
        assert_eq!(devices[2].name, "wireless");
        let selected = parse_devices(json, Direction::Output, "bluez_output.headset").unwrap();
        assert_eq!(selected[0].name, "bluez_output.headset");
    }

    #[test]
    fn bluetooth_microphones_exclude_output_monitors() {
        let json = br#"[{"name":"bluez_output.headset.monitor"},{"name":"bluez_input.headset"}]"#;
        let devices = parse_devices(json, Direction::Input, "").unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, "bluez_input.headset");
    }

    #[test]
    fn changing_the_default_keeps_rows_in_place_until_devices_change() {
        let json = br#"[{"name":"speakers"},{"name":"bluez_output.headset"},{"name":"hdmi"}]"#;
        let before = parse_devices(json, Direction::Output, "speakers").unwrap();
        let mut after = parse_devices(json, Direction::Output, "hdmi").unwrap();
        assert_eq!(after[0].name, "hdmi");
        keep_order(&mut after, &before);
        assert_eq!(after, before);

        let json = br#"[{"name":"speakers"},{"name":"bluez_output.new"},{"name":"hdmi"}]"#;
        let mut changed = parse_devices(json, Direction::Output, "hdmi").unwrap();
        keep_order(&mut changed, &before);
        assert_eq!(changed[0].name, "hdmi");
        assert_eq!(changed[1].name, "bluez_output.new");
    }
}
