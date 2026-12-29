use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use amane::Service;

const POWER_SUPPLIES: &str = "/sys/class/power_supply";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RailBattery {
    pub present: bool,
    pub percent: u8,
    pub charging: bool,
    pub full: bool,
    pub plugged_in: bool,
}

impl RailBattery {
    pub fn snapshot() -> Self {
        *Self::read()
    }
}

impl Service for RailBattery {
    fn new() -> Self {
        Self::default()
    }

    fn interval() -> Duration {
        Duration::from_secs(1)
    }

    fn listen() {
        // ACPI can take several frames to refresh sysfs. The default Service
        // loop holds the write lock during update(), blocking every rail read.
        let mut path: Option<PathBuf> = None;
        loop {
            if path.as_ref().is_none_or(|path| !path.exists()) {
                path = find_battery();
            }
            let next = read_battery(path.as_deref());
            if Self::snapshot() != next {
                *Self::write() = next;
            }
            thread::sleep(Self::interval());
        }
    }
}

fn find_battery() -> Option<PathBuf> {
    let entries = fs::read_dir(POWER_SUPPLIES).ok()?;

    entries
        .flatten()
        .map(|entry| entry.path())
        .find(|path| read(path, "type") == "Battery" && read(path, "scope") != "Device")
}

fn read_battery(path: Option<&Path>) -> RailBattery {
    let Some(path) = path else {
        return RailBattery::default();
    };

    let status = read(path, "status");
    let plugged_in =
        status == "Charging" || external_power_connected().unwrap_or(status == "Charging");

    RailBattery {
        present: true,
        percent: read(path, "capacity").parse::<u8>().unwrap_or(0).min(100),
        charging: status == "Charging",
        full: matches!(status.as_str(), "Full" | "Not charging"),
        plugged_in,
    }
}

fn external_power_connected() -> Option<bool> {
    let entries = fs::read_dir(POWER_SUPPLIES).ok()?;
    let mut found_supply = false;

    for entry in entries.flatten() {
        let path = entry.path();
        let kind = read(&path, "type");
        if kind != "Mains" && !kind.starts_with("USB") {
            continue;
        }

        let Ok(online) = fs::read_to_string(path.join("online")) else {
            continue;
        };
        found_supply = true;
        if online.trim() == "1" {
            return Some(true);
        }
    }

    found_supply.then_some(false)
}

fn read(path: &Path, file: &str) -> String {
    fs::read_to_string(path.join(file))
        .unwrap_or_default()
        .trim()
        .to_owned()
}
