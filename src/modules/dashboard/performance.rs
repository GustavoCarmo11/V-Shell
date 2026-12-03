use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use amane::{
    Battery, Center, Color, Column, Cpu, Memory, Network, Parent, Rectangle, Row, Service, Stack,
    Start, Text,
};
use serde_json::Value;

use crate::material::{
    self, icon as material_icon, shape as material_shape, space as material_space,
};
use crate::theme::ThemeColors;

const MAIN_WIDTH: f32 = 628.0;
const BATTERY_WIDTH: f32 = 176.0;
const COLUMN_GAP: f32 = material_space::LG;
const ROW_GAP: f32 = material_space::MD;
const HERO_HEIGHT: f32 = 200.0;
const METRIC_HEIGHT: f32 = 188.0;
const CONTENT_WIDTH: f32 = MAIN_WIDTH + COLUMN_GAP + BATTERY_WIDTH;
const CONTENT_HEIGHT: f32 = HERO_HEIGHT + ROW_GAP + METRIC_HEIGHT;

#[derive(Default, Clone, PartialEq, Eq)]
struct HardwareStats {
    enabled: bool,
    sampled: bool,
    download_bps: u64,
    upload_bps: u64,
    temperature: Option<i32>,
    temperature_source: String,
    disk_usage: Option<DiskUsage>,
}

impl Service for HardwareStats {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let (mut previous_rx, mut previous_tx) = network_counters();
        let mut previous_at = Instant::now();

        loop {
            if !Self::read().enabled {
                // Keep the network baseline fresh while this page is hidden.
                (previous_rx, previous_tx) = network_counters();
                previous_at = Instant::now();
                thread::sleep(Duration::from_millis(800));
                continue;
            }

            let (current_rx, current_tx) = network_counters();
            let elapsed = previous_at.elapsed().as_secs_f64().max(0.1);
            let mut fresh = collect_hardware();
            fresh.download_bps = ((current_rx.saturating_sub(previous_rx)) as f64 / elapsed) as u64;
            fresh.upload_bps = ((current_tx.saturating_sub(previous_tx)) as f64 / elapsed) as u64;
            previous_rx = current_rx;
            previous_tx = current_tx;
            previous_at = Instant::now();

            // The tab may have been closed while sysfs/df were being read.
            if !Self::read().enabled {
                thread::sleep(Duration::from_millis(800));
                continue;
            }

            fresh.enabled = true;
            let changed = {
                let current = Self::read();
                !current.sampled
                    || current.temperature != fresh.temperature
                    || current.temperature_source != fresh.temperature_source
                    || current.disk_usage != fresh.disk_usage
                    || current.download_bps != fresh.download_bps
                    || current.upload_bps != fresh.upload_bps
            };
            if changed {
                let mut current = Self::write();
                if current.enabled {
                    *current = fresh;
                }
            }

            thread::sleep(Duration::from_secs(3));
        }
    }
}

pub(super) fn set_enabled(enabled: bool) {
    let current = HardwareStats::read().enabled;
    if current != enabled {
        HardwareStats::write().enabled = enabled;
    }
}

pub(super) fn content_size() -> (f32, f32) {
    (CONTENT_WIDTH, CONTENT_HEIGHT)
}

pub(super) fn view(theme: ThemeColors) -> Rectangle {
    set_enabled(true);

    let cpu = Cpu::read().percent();
    let memory = {
        let memory = Memory::read();
        (memory.percent(), memory.used_kib(), memory.total_kib())
    };
    let network = {
        let network = Network::read();
        let name = if !network.connected() {
            "Desconectado".to_owned()
        } else if network.ssid().is_empty() {
            "Conectado".to_owned()
        } else {
            network.ssid().to_owned()
        };
        (network.connected(), name)
    };
    let battery = {
        let battery = Battery::read();
        (
            battery.present(),
            battery.percent(),
            battery.charging(),
            battery.full(),
        )
    };
    let hardware = HardwareStats::read().clone();

    let cpu_value = format!("{}%", cpu);
    let cpu_detail = "Utilização total do processador".to_owned();
    let temp_value = hardware
        .temperature
        .map(|temperature| format!("{temperature} °C"))
        .unwrap_or_else(|| "N/D".to_owned());
    let temp_detail = if hardware.temperature_source.is_empty() {
        "Sensor indisponível".to_owned()
    } else {
        hardware.temperature_source.clone()
    };
    let ram_value = format!("{}%", memory.0);
    let ram_detail = format!(
        "{} / {} GiB",
        format_gib(memory.1.saturating_mul(1024)),
        format_gib(memory.2.saturating_mul(1024))
    );
    let network_value = if network.0 {
        format!("↓ {}", format_rate(hardware.download_bps))
    } else {
        "Offline".to_owned()
    };
    let network_detail = if network.0 {
        format!("↑ {} · {}", format_rate(hardware.upload_bps), network.1)
    } else {
        network.1
    };
    let (disk_label, disk_value, disk_detail) = hardware.disk_usage.map_or_else(
        || {
            (
                "Disco do sistema",
                "Indisponível".to_owned(),
                "Sem dados de armazenamento".to_owned(),
            )
        },
        |usage| {
            (
                if usage.whole_disk {
                    "Disco do sistema"
                } else {
                    "Partição do sistema"
                },
                format!("Total {}", format_storage(usage.capacity)),
                format!(
                    "{} ocupados · {}%",
                    format_storage(usage.used),
                    usage.percent
                ),
            )
        },
    );

    let cpu_card = hero_card(
        material::icon::CPU,
        "CPU",
        &cpu_value,
        &cpu_detail,
        (cpu as f32 / 100.0).clamp(0.0, 1.0),
        theme.accent,
        theme,
    );
    let memory_card = hero_card(
        material::icon::MEMORY,
        "Memória",
        &ram_value,
        &ram_detail,
        (memory.0 as f32 / 100.0).clamp(0.0, 1.0),
        theme.accent,
        theme,
    );

    let main_top = Row::new(vec![Box::new(cpu_card), Box::new(memory_card)])
        .width(MAIN_WIDTH)
        .height(HERO_HEIGHT)
        .gap(material_space::MD)
        .align(Start)
        .justify(Start);

    let main_bottom = Rectangle::new().width(MAIN_WIDTH).height(METRIC_HEIGHT);
    let main_bottom = if hardware.sampled {
        main_bottom.child(
            Row::new(vec![
                Box::new(small_metric_card(
                    material::icon::DEVICE_THERMOSTAT,
                    "Temperatura",
                    &temp_value,
                    &temp_detail,
                    theme,
                )),
                Box::new(small_metric_card(
                    material::icon::NETWORK,
                    "Rede",
                    &network_value,
                    &network_detail,
                    theme,
                )),
                Box::new(small_metric_card(
                    material::icon::STORAGE,
                    disk_label,
                    &disk_value,
                    &disk_detail,
                    theme,
                )),
            ])
            .width(MAIN_WIDTH)
            .height(METRIC_HEIGHT)
            .gap(material_space::MD)
            .align(Start)
            .justify(Start),
        )
    } else {
        main_bottom
            .radius(material_shape::CARD)
            .fill(super::card_surface(theme))
            .child(super::loading_state(
                "Lendo os sensores do sistema…",
                METRIC_HEIGHT,
                theme,
            ))
    };

    let main_column = Column::new(vec![Box::new(main_top), Box::new(main_bottom)])
        .width(MAIN_WIDTH)
        .height(CONTENT_HEIGHT)
        .gap(ROW_GAP)
        .align(Start)
        .justify(Start);

    let battery_card = battery_tank_card(battery.0, battery.1 as f32, battery.2, battery.3, theme);

    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(CONTENT_HEIGHT)
        .fill(Color::TRANSPARENT)
        .child(
            Row::new(vec![Box::new(main_column), Box::new(battery_card)])
                .width(CONTENT_WIDTH)
                .height(CONTENT_HEIGHT)
                .gap(COLUMN_GAP)
                .align(Start)
                .justify(Start),
        )
}

fn hero_card(
    icon: &'static str,
    label: &str,
    value: &str,
    detail: &str,
    progress: f32,
    accent: Color,
    theme: ThemeColors,
) -> Rectangle {
    const CARD_WIDTH: f32 = (MAIN_WIDTH - material_space::MD) / 2.0;
    const INNER_WIDTH: f32 = CARD_WIDTH - 2.0 * material_space::LG;

    let progress_bar = progress_bar(progress, INNER_WIDTH, accent, theme.divider);

    Rectangle::new()
        .width(CARD_WIDTH)
        .height(HERO_HEIGHT)
        .radius(material_shape::CARD)
        .fill(super::card_surface(theme))
        .padding(material_space::LG)
        .child(
            Column::new(vec![
                Box::new(
                    Row::new(vec![
                        Box::new(material_icon(
                            icon,
                            material::component::ICON_COMPACT,
                            accent,
                        )),
                        Box::new(
                            Text::new(label.to_owned())
                                .size(material::type_size::TITLE_MEDIUM)
                                .color(accent),
                        ),
                    ])
                    .width(Parent)
                    .height(material::component::ICON)
                    .gap(material_space::SM)
                    .align(Center)
                    .justify(Start),
                ),
                Box::new(
                    Text::new(value.to_owned())
                        .size(material::type_size::DISPLAY_MEDIUM)
                        .color(theme.text)
                        .elide(),
                ),
                Box::new(progress_bar),
                Box::new(
                    Text::new(detail.to_owned())
                        .size(material::type_size::BODY_SMALL)
                        .color(theme.muted)
                        .wrap()
                        .max_lines(2),
                ),
            ])
            .width(Parent)
            .height(Parent)
            .gap(material_space::SM)
            .align(Start)
            .justify(Center),
        )
}

fn small_metric_card(
    icon: &'static str,
    label: &str,
    value: &str,
    detail: &str,
    theme: ThemeColors,
) -> Rectangle {
    const CARD_WIDTH: f32 = (MAIN_WIDTH - 2.0 * material_space::MD) / 3.0;

    Rectangle::new()
        .width(CARD_WIDTH)
        .height(METRIC_HEIGHT)
        .radius(material_shape::CARD)
        .fill(super::card_surface(theme))
        .padding(material_space::LG)
        .child(
            Column::new(vec![
                Box::new(
                    Row::new(vec![
                        Box::new(material_icon(
                            icon,
                            material::component::ICON_COMPACT,
                            theme.accent,
                        )),
                        Box::new(
                            Text::new(label.to_owned())
                                .size(material::type_size::TITLE_SMALL)
                                .color(theme.muted),
                        ),
                    ])
                    .width(Parent)
                    .height(material::component::ICON)
                    .gap(material_space::SM)
                    .align(Center)
                    .justify(Start),
                ),
                Box::new(
                    Text::new(value.to_owned())
                        .size(material::type_size::HEADLINE_SMALL)
                        .color(theme.text)
                        .elide(),
                ),
                Box::new(
                    Text::new(detail.to_owned())
                        .size(material::type_size::BODY_SMALL)
                        .color(theme.muted)
                        .wrap()
                        .max_lines(2),
                ),
            ])
            .width(Parent)
            .height(Parent)
            .gap(material_space::SM)
            .align(Start)
            .justify(Center),
        )
}

fn progress_bar(progress: f32, width: f32, foreground: Color, background: Color) -> Stack {
    Stack::new(vec![
        Box::new(
            Rectangle::new()
                .width(Parent)
                .height(material_space::SM)
                .radius(material_shape::EXTRA_SMALL)
                .fill(background),
        ),
        Box::new(
            Rectangle::new()
                .width(width * progress.clamp(0.0, 1.0))
                .height(material_space::SM)
                .radius(material_shape::EXTRA_SMALL)
                .fill(foreground),
        ),
    ])
    .width(width)
    .height(material_space::SM)
}

fn battery_tank_card(
    present: bool,
    percentage: f32,
    charging: bool,
    full: bool,
    theme: ThemeColors,
) -> Rectangle {
    use amane::{Canvas, Cap, Path, Shape};

    const DIAMETER: f32 = 128.0;
    const CENTER: f32 = DIAMETER / 2.0;
    const RADIUS: f32 = CENTER - material_space::SM;
    const START: f32 = 215.0;
    const SWEEP: f32 = 290.0;
    let level = percentage.clamp(0.0, 100.0) / 100.0;
    let (glyph, status) = if !present {
        (material::icon::BATTERY_FRAME_ALERT, "Sem bateria")
    } else if full {
        (material::icon::BATTERY_VERTICAL_FULL, "Carga completa")
    } else if charging {
        (material::icon::BATTERY_FRAME_BOLT, "Carregando")
    } else {
        (material::icon::BATTERY_FULL, "Na bateria")
    };
    let arc = |sweep, color| {
        Path::new()
            .arc(CENTER, CENTER, RADIUS, START, sweep)
            .stroke(material_space::SM, color)
            .cap(Cap::Round)
    };
    let mut arcs: Vec<Box<dyn Shape>> = vec![Box::new(arc(SWEEP, theme.divider))];
    if present && level > 0.0 {
        arcs.push(Box::new(arc(level * SWEEP, theme.accent)));
    }
    let value = if present {
        format!("{percentage:.0}%")
    } else {
        "—".into()
    };
    let dial = Stack::new(vec![
        Box::new(Canvas::new().width(DIAMETER).height(DIAMETER).shapes(arcs)),
        Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .align_child(Center, Center)
                .child(
                    Column::new(vec![
                        Box::new(material_icon(
                            glyph,
                            material::component::ICON,
                            theme.accent,
                        )),
                        Box::new(
                            Text::new(value)
                                .size(material::type_size::HEADLINE_MEDIUM)
                                .color(theme.text),
                        ),
                    ])
                    .align(Center)
                    .gap(material_space::XS),
                ),
        ),
    ])
    .width(DIAMETER)
    .height(DIAMETER);
    Rectangle::new()
        .width(BATTERY_WIDTH)
        .height(CONTENT_HEIGHT)
        .radius(material_shape::CARD)
        .fill(super::card_surface(theme))
        .padding(material_space::LG)
        .align_child(Center, Center)
        .child(
            Column::new(vec![
                Box::new(
                    Text::new("Bateria")
                        .size(material::type_size::TITLE_MEDIUM)
                        .color(theme.text),
                ),
                Box::new(dial),
                Box::new(
                    Text::new(status)
                        .size(material::type_size::BODY_MEDIUM)
                        .color(theme.muted),
                ),
            ])
            .align(Center)
            .gap(material_space::LG),
        )
}

fn collect_hardware() -> HardwareStats {
    let (temperature, temperature_source) = read_temperature();
    let disk_usage = read_system_disk_usage().or_else(read_root_usage);

    HardwareStats {
        sampled: true,
        temperature,
        temperature_source,
        disk_usage,
        ..HardwareStats::default()
    }
}

fn read_temperature() -> (Option<i32>, String) {
    let mut candidates: Vec<(i32, String, bool)> = Vec::new();

    if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
        for entry in entries.flatten() {
            let directory = entry.path();
            let sensor_name = read_trimmed(directory.join("name"));
            let normalized = sensor_name.to_ascii_lowercase();
            let cpu_sensor = ["coretemp", "k10temp", "zenpower", "cpu_thermal", "acpitz"]
                .iter()
                .any(|name| normalized.contains(name));

            let Ok(files) = fs::read_dir(&directory) else {
                continue;
            };
            for file in files.flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                if !name.starts_with("temp") || !name.ends_with("_input") {
                    continue;
                }
                if let Ok(value) = fs::read_to_string(file.path())
                    && let Ok(milli_celsius) = value.trim().parse::<i32>()
                {
                    candidates.push((milli_celsius / 1000, sensor_name.clone(), cpu_sensor));
                }
            }
        }
    }

    if let Some(candidate) = candidates
        .iter()
        .filter(|candidate| candidate.2)
        .max_by_key(|candidate| candidate.0)
    {
        return (Some(candidate.0), candidate.1.clone());
    }

    if let Some(candidate) = candidates.iter().max_by_key(|candidate| candidate.0) {
        return (Some(candidate.0), candidate.1.clone());
    }

    if let Ok(entries) = fs::read_dir("/sys/class/thermal") {
        for entry in entries.flatten() {
            let path = entry.path().join("temp");
            if let Ok(value) = fs::read_to_string(path)
                && let Ok(milli_celsius) = value.trim().parse::<i32>()
            {
                return (Some(milli_celsius / 1000), "Thermal zone".to_owned());
            }
        }
    }

    (None, String::new())
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DiskUsage {
    used: u64,
    capacity: u64,
    percent: u16,
    whole_disk: bool,
}

fn read_system_disk_usage() -> Option<DiskUsage> {
    let output = Command::new("timeout")
        .args([
            "2s",
            "lsblk",
            "--json",
            "--bytes",
            "--output",
            "NAME,TYPE,SIZE,FSUSED,UUID,MAJ:MIN,MOUNTPOINTS",
        ])
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    system_disk_usage(&serde_json::from_slice(&output.stdout).ok()?)
}

fn system_disk_usage(layout: &Value) -> Option<DiskUsage> {
    let disks = layout["blockdevices"]
        .as_array()?
        .iter()
        .filter(|device| device["type"] == "disk");
    let mut system_disks = disks
        .clone()
        .filter(|disk| disk_devices(disk).any(is_root_mount));
    let disk = system_disks.next()?;
    if system_disks.next().is_some() {
        return None;
    }
    let capacity = device_bytes(&disk["size"])?;
    let root = disk_devices(disk).find(|device| is_root_mount(device))?;
    device_bytes(&root["fsused"])?;

    let shared_filesystems: HashSet<_> = disks
        .filter(|device| device["name"] != disk["name"])
        .flat_map(disk_devices)
        .filter_map(filesystem_id)
        .collect();
    let mut counted = HashSet::new();
    let mut used = 0_u64;
    for device in disk_devices(disk) {
        let Some(bytes) = device_bytes(&device["fsused"]) else {
            continue;
        };
        let id = filesystem_id(device)?;
        if shared_filesystems.contains(id) {
            // Usage of a filesystem spanning drives cannot be attributed to one drive.
            return None;
        }
        if counted.insert(id) {
            used = used.checked_add(bytes)?;
        }
    }
    if capacity == 0 || used > capacity {
        return None;
    }
    Some(DiskUsage {
        used,
        capacity,
        percent: (100.0 * used as f64 / capacity as f64).round() as u16,
        whole_disk: true,
    })
}

fn disk_devices(disk: &Value) -> impl Iterator<Item = &Value> {
    let mut pending = vec![disk];
    std::iter::from_fn(move || {
        let device = pending.pop()?;
        if let Some(children) = device["children"].as_array() {
            pending.extend(children.iter());
        }
        Some(device)
    })
}

fn is_root_mount(device: &Value) -> bool {
    device["mountpoints"]
        .as_array()
        .is_some_and(|mounts| mounts.iter().any(|mount| mount == "/"))
}

fn filesystem_id(device: &Value) -> Option<&str> {
    device["uuid"]
        .as_str()
        .filter(|uuid| !uuid.is_empty())
        .or_else(|| device["maj:min"].as_str())
}

fn device_bytes(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn read_root_usage() -> Option<DiskUsage> {
    let output = Command::new("timeout")
        .args(["2s", "df", "-P", "-B1", "/"])
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut fields = text.lines().nth(1)?.split_whitespace().rev();
    if fields.next()? != "/" {
        return None;
    }
    let percent = fields.next()?.strip_suffix('%')?.parse().ok()?;
    fields.next()?; // available bytes
    let used = fields.next()?.parse().ok()?;
    let capacity = fields.next()?.parse().ok()?;
    Some(DiskUsage {
        used,
        capacity,
        percent,
        whole_disk: false,
    })
}

fn network_counters() -> (u64, u64) {
    let text = fs::read_to_string("/proc/net/dev").unwrap_or_default();
    let mut received = 0_u64;
    let mut transmitted = 0_u64;

    for line in text.lines().skip(2) {
        let Some((interface, counters)) = line.split_once(':') else {
            continue;
        };
        if interface.trim() == "lo" {
            continue;
        }
        let fields: Vec<u64> = counters
            .split_whitespace()
            .filter_map(|value| value.parse().ok())
            .collect();
        if fields.len() >= 9 {
            received = received.saturating_add(fields[0]);
            transmitted = transmitted.saturating_add(fields[8]);
        }
    }

    (received, transmitted)
}

fn read_trimmed(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path)
        .map(|value| value.trim().to_owned())
        .unwrap_or_default()
}

fn format_storage(bytes: u64) -> String {
    const TB: u64 = 1_000_000_000_000;
    const GB: u64 = 1_000_000_000;
    const MB: u64 = 1_000_000;
    if bytes >= TB {
        format!("{:.1} TB", bytes as f64 / TB as f64)
    } else if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else {
        format!("{:.0} MB", bytes as f64 / MB as f64)
    }
}

fn format_gib(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1_073_741_824.0)
}

fn format_rate(bytes_per_second: u64) -> String {
    if bytes_per_second >= 1_000_000 {
        format!("{:.1} MB/s", bytes_per_second as f64 / 1_000_000.0)
    } else if bytes_per_second >= 1_000 {
        format!("{:.0} KB/s", bytes_per_second as f64 / 1_000.0)
    } else {
        format!("{bytes_per_second} B/s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn disk_usage_counts_mounted_filesystems_once_on_the_system_drive() {
        let devices = json!({
            "blockdevices": [
                { "name": "nvme0n1", "type": "disk", "size": 512_000_000_000_u64, "children": [
                    { "name": "root", "uuid": "system", "fsused": 30_000_000_000_u64, "mountpoints": ["/"] },
                    { "name": "home", "uuid": "home", "fsused": 170_000_000_000_u64, "mountpoints": ["/home"] },
                    { "name": "home-alias", "uuid": "home", "fsused": 170_000_000_000_u64, "mountpoints": ["/another-home"] },
                    { "name": "swap", "uuid": "swap", "fsused": null }
                ] },
                { "name": "sda", "type": "disk", "size": 512_000_000_000_u64, "children": [
                    { "name": "other", "uuid": "external", "fsused": 60_000_000_000_u64 }
                ] }
            ]
        });
        let usage = system_disk_usage(&devices).unwrap();
        assert!(usage.whole_disk);
        assert_eq!(format_storage(usage.capacity), "512.0 GB");
        assert_eq!(format_storage(usage.used), "200.0 GB");
        assert_eq!(usage.percent, 39);
    }

    #[test]
    fn root_shared_by_multiple_disks_cannot_be_attributed_to_one_drive() {
        let root = json!({ "uuid": "shared", "fsused": 200, "mountpoints": ["/"] });
        let devices = json!({
            "blockdevices": [
                { "name": "sda", "type": "disk", "size": 512, "children": [root] },
                { "name": "sdb", "type": "disk", "size": 512, "children": [root] }
            ]
        });
        assert!(system_disk_usage(&devices).is_none());
    }
}
