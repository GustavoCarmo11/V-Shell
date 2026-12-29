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
    pub remaining_minutes: Option<u64>,
}

impl RailBattery {
    pub fn snapshot() -> Self {
        *Self::read()
    }

    fn remaining_after_poll(
        self,
        previous: Self,
        estimate: impl FnOnce() -> Option<u64>,
    ) -> Option<u64> {
        if self.plugged_in {
            None
        } else if previous.plugged_in
            || previous.remaining_minutes.is_none()
            || self.percent < previous.percent
        {
            estimate()
        } else {
            previous.remaining_minutes
        }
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
            let previous = Self::snapshot();
            let mut baseline = previous;
            if path.as_ref().is_none_or(|path| !path.exists()) {
                let current_path = find_battery();
                if current_path != path {
                    baseline = Self::default();
                    path = current_path;
                }
            }
            let next = read_battery(path.as_deref(), baseline);
            if previous != next {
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

fn read_battery(path: Option<&Path>, previous: RailBattery) -> RailBattery {
    let Some(path) = path else {
        return RailBattery::default();
    };

    let status = read(path, "status");
    let plugged_in =
        status == "Charging" || external_power_connected().unwrap_or(status == "Charging");

    let mut battery = RailBattery {
        present: true,
        percent: read(path, "capacity")
            .parse::<u8>()
            .unwrap_or(previous.percent)
            .min(100),
        charging: status == "Charging",
        full: matches!(status.as_str(), "Full" | "Not charging"),
        plugged_in,
        remaining_minutes: None,
    };
    battery.remaining_minutes = battery.remaining_after_poll(previous, || {
        estimate_remaining_minutes(|name| read(path, name).parse().ok())
    });
    battery
}

fn estimate_remaining_minutes(read_property: impl Fn(&str) -> Option<i64>) -> Option<u64> {
    if let Some(seconds) = read_property("time_to_empty_now").filter(|&seconds| seconds > 0) {
        return Some((seconds as u64).div_ceil(60));
    }

    // Linux reports energy and power in matching micro-units, as it does
    // for charge and current. Dividing the pairs gives time in hours.
    [("energy_now", "power_now"), ("charge_now", "current_now")]
        .into_iter()
        .find_map(|(amount, rate)| {
            let amount = u64::try_from(read_property(amount)?).ok()?;
            let rate = read_property(rate)?.unsigned_abs();
            (rate > 0).then(|| amount.saturating_mul(60).div_ceil(rate))
        })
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

#[cfg(test)]
mod tests {
    use super::{RailBattery, estimate_remaining_minutes};

    #[test]
    fn discharge_estimate_stays_fixed_until_the_percentage_drops() {
        let sample = RailBattery {
            present: true,
            percent: 85,
            ..RailBattery::default()
        };
        let previous = RailBattery {
            remaining_minutes: Some(240),
            ..sample
        };
        assert_eq!(
            sample.remaining_after_poll(previous, || unreachable!()),
            Some(240)
        );
        let lower = RailBattery {
            percent: 84,
            ..sample
        };
        assert_eq!(
            lower.remaining_after_poll(previous, || Some(222)),
            Some(222)
        );
        let on_ac = RailBattery {
            plugged_in: true,
            ..sample
        };
        assert_eq!(
            on_ac.remaining_after_poll(previous, || unreachable!()),
            None
        );
        assert_eq!(sample.remaining_after_poll(on_ac, || Some(233)), Some(233));
        assert_eq!(sample.remaining_after_poll(sample, || Some(235)), Some(235));
    }

    #[test]
    fn prefers_the_reported_time_and_falls_back_to_energy_and_power() {
        let reported = estimate_remaining_minutes(|key| match key {
            "time_to_empty_now" => Some(3601),
            "energy_now" | "power_now" => Some(20_000_000),
            _ => None,
        });
        assert_eq!(reported, Some(61));

        let derived = estimate_remaining_minutes(|key| match key {
            "time_to_empty_now" => Some(0),
            "energy_now" => Some(37_500_000),
            "power_now" => Some(10_000_000),
            _ => None,
        });
        assert_eq!(derived, Some(225));
    }

    #[test]
    fn uses_charge_and_current_when_power_is_unavailable() {
        let derived = estimate_remaining_minutes(|key| match key {
            "energy_now" => Some(37_500_000),
            "power_now" => Some(0),
            "charge_now" => Some(2_000_000),
            "current_now" => Some(-800_000),
            _ => None,
        });
        assert_eq!(derived, Some(150));
        assert_eq!(estimate_remaining_minutes(|_| Some(0)), None);
    }
}
