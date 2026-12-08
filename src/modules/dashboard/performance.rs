use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use amane::{
    Battery, Canvas, Center, Color, Column, Cpu, Memory, Network, Parent, Path as ShapePath,
    Rectangle, Row, Service, Shape, Stack, Start, Text, Widget,
};
use serde_json::Value;

use crate::game_mode::GameMode;
use crate::material::{
    self, icon as material_icon, interaction, shape as material_shape, space as material_space,
};
use crate::material_shapes::{ExpressiveShape, ShapeMorph};
use crate::theme::{SurfaceLayer, ThemeColors};

const MAIN_WIDTH: f32 = 628.0;
const BATTERY_WIDTH: f32 = 176.0;
const COLUMN_GAP: f32 = material_space::LG;
const ROW_GAP: f32 = material_space::MD;
const HERO_HEIGHT: f32 = 200.0;
const METRIC_HEIGHT: f32 = 188.0;
const DISK_WIDTH: f32 = (MAIN_WIDTH - 2.0 * ROW_GAP) / 3.0;
const NETWORK_WIDTH: f32 = MAIN_WIDTH - DISK_WIDTH - ROW_GAP;
const TEMPERATURE_BADGE: f32 = 96.0;
const TRAFFIC_SAMPLES: usize = 45;
const TRAFFIC_INTERVAL: Duration = Duration::from_secs(1);
const CONTENT_WIDTH: f32 = MAIN_WIDTH + COLUMN_GAP + BATTERY_WIDTH;
const CONTENT_HEIGHT: f32 = HERO_HEIGHT + ROW_GAP + METRIC_HEIGHT;
const ACTION_HEIGHT: f32 = material::component::BUTTON_HEIGHT;
const PAGE_HEIGHT: f32 = CONTENT_HEIGHT + ROW_GAP + ACTION_HEIGHT;
const PREFERRED_SCALE: f32 = 1.10;

thread_local! {
    static TEMPERATURE_MORPH: RefCell<Option<ShapeMorph>> = const { RefCell::new(None) };
}

#[derive(Default, Clone, PartialEq, Eq)]
struct HardwareStats {
    enabled: bool,
    sampled: bool,
    traffic: VecDeque<[u64; 2]>,
    traffic_updated_at: Option<Instant>,
    temperature: Option<i32>,
    disk_usage: Option<DiskUsage>,
}

impl Service for HardwareStats {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let mut previous = None;
        let mut next_hardware = Instant::now();
        loop {
            if !Self::read().enabled {
                previous = None;
                next_hardware = Instant::now();
                thread::sleep(Duration::from_millis(250));
                continue;
            }

            let now = Instant::now();
            let counters = network_counters();
            let rates = previous.as_ref().map(|(before, sampled_at)| {
                traffic_rates(before, &counters, now.duration_since(*sampled_at))
            });
            previous = Some((counters, now));
            if let Some(rates) = rates {
                let mut current = Self::write();
                if current.enabled {
                    // Keep one sample beyond the left edge for the scrolling line.
                    if current.traffic.len() > TRAFFIC_SAMPLES {
                        current.traffic.pop_front();
                    }
                    current.traffic.push_back(rates);
                    current.traffic_updated_at = Some(Instant::now());
                }
            }
            if now >= next_hardware {
                next_hardware = now + Duration::from_secs(3);
                let temperature = read_temperature();
                let disk_usage = read_disk_usage();
                let mut current = Self::write();
                if current.enabled {
                    current.sampled = true;
                    current.temperature = temperature;
                    current.disk_usage = disk_usage;
                }
            }
            thread::sleep(TRAFFIC_INTERVAL.saturating_sub(now.elapsed()));
        }
    }
}

pub(super) fn set_enabled(enabled: bool) {
    let current = HardwareStats::read().enabled;
    if current != enabled {
        let mut state = HardwareStats::write();
        state.enabled = enabled;
        if !enabled {
            state.traffic.clear();
            state.traffic_updated_at = None;
        }
    }
}

fn layout_scale(available_width: f32) -> f32 {
    (available_width / CONTENT_WIDTH).clamp(1.0, PREFERRED_SCALE)
}

pub(super) fn content_size(available_width: f32) -> (f32, f32) {
    let scale = layout_scale(available_width);
    (CONTENT_WIDTH * scale, PAGE_HEIGHT * scale)
}

pub(super) fn view(theme: ThemeColors, available_width: f32) -> Rectangle {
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
        name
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
    let ram_value = format!("{}%", memory.0);
    let ram_detail = format!(
        "{} / {} GiB",
        format_gib(memory.1.saturating_mul(1024)),
        format_gib(memory.2.saturating_mul(1024))
    );
    let cpu_card = hero_card(
        material::icon::CPU,
        "CPU",
        &cpu_value,
        &cpu_detail,
        (cpu as f32 / 100.0).clamp(0.0, 1.0),
        Some(temperature_badge(hardware.temperature, theme)),
        theme,
    );
    let memory_card = hero_card(
        material::icon::MEMORY,
        "Memória",
        &ram_value,
        &ram_detail,
        (memory.0 as f32 / 100.0).clamp(0.0, 1.0),
        None,
        theme,
    );

    let main_top = Row::new(vec![Box::new(cpu_card), Box::new(memory_card)])
        .width(MAIN_WIDTH)
        .height(HERO_HEIGHT)
        .gap(material_space::MD)
        .align(Start)
        .justify(Start);

    let main_bottom = Row::new(vec![
        Box::new(network_card(&network, &hardware, theme)),
        Box::new(disk_card(&hardware, theme)),
    ])
    .width(MAIN_WIDTH)
    .height(METRIC_HEIGHT)
    .gap(material_space::MD)
    .align(Start)
    .justify(Start);

    let main_column = Column::new(vec![Box::new(main_top), Box::new(main_bottom)])
        .width(MAIN_WIDTH)
        .height(CONTENT_HEIGHT)
        .gap(ROW_GAP)
        .align(Start)
        .justify(Start);

    let battery_card = battery_tank_card(battery.0, battery.1 as f32, battery.2, battery.3, theme);

    let cards = Rectangle::new()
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
        );
    let (width, height) = content_size(available_width);
    Rectangle::new()
        .width(width)
        .height(height)
        .align_child(Center, Center)
        .child(
            Rectangle::new()
                .width(CONTENT_WIDTH)
                .height(PAGE_HEIGHT)
                .child(
                    Column::new(vec![Box::new(cards), Box::new(game_mode_action(theme))])
                        .width(Parent)
                        .height(Parent)
                        .gap(ROW_GAP),
                )
                .scale(layout_scale(available_width)),
        )
}

fn game_mode_action(theme: ThemeColors) -> Rectangle {
    let status = GameMode::status();
    let control = Rectangle::new()
        .width(176.0)
        .height(ACTION_HEIGHT)
        .align_child(Center, Center);
    let control = if status.busy {
        control.child(
            amane::Row::new(vec![
                Box::new(crate::material_shapes::compact_loading_indicator(
                    theme.accent,
                )),
                Box::new(
                    Text::new("Aplicando…")
                        .size(material::type_size::LABEL_LARGE)
                        .color(theme.text),
                ),
            ])
            .gap(material_space::SM)
            .align(Center),
        )
    } else {
        control.child(interaction::filled_toggle_button(
            "performance-game-mode",
            "Modo gamer",
            if status.enabled {
                material::icon::CHECK
            } else {
                material::icon::BOLT
            },
            status.enabled,
            theme,
            GameMode::toggle,
        ))
    };
    let mut actions: Vec<Box<dyn Widget>> = Vec::new();
    if status.failed {
        actions.push(Box::new(
            Text::new("Não foi possível alterar os efeitos")
                .size(material::type_size::BODY_MEDIUM)
                .color(theme.error),
        ));
    }
    actions.push(Box::new(control));
    Rectangle::new()
        .width(Parent)
        .height(ACTION_HEIGHT)
        .align_child(amane::End, Center)
        .child(
            Row::new(actions)
                .height(Parent)
                .gap(material_space::MD)
                .align(Center),
        )
}

fn hero_card(
    icon: &'static str,
    label: &str,
    value: &str,
    detail: &str,
    progress: f32,
    trailing: Option<Rectangle>,
    theme: ThemeColors,
) -> Rectangle {
    const CARD_WIDTH: f32 = (MAIN_WIDTH - material_space::MD) / 2.0;
    const INNER_WIDTH: f32 = CARD_WIDTH - 2.0 * material_space::LG;

    let accent = theme.accent;
    let content_width = if trailing.is_some() {
        INNER_WIDTH - TEMPERATURE_BADGE - material_space::MD
    } else {
        INNER_WIDTH
    };
    let progress_bar = progress_bar(progress, content_width, accent, theme.divider);

    let content = Column::new(vec![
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
    .justify(Center);
    let mut items: Vec<Box<dyn Widget>> = vec![Box::new(content)];
    if let Some(trailing) = trailing {
        items.push(Box::new(trailing));
    }
    Rectangle::new()
        .width(CARD_WIDTH)
        .height(HERO_HEIGHT)
        .radius(material_shape::CARD)
        .fill(super::card_surface(theme))
        .padding(material_space::LG)
        .child(
            Row::new(items)
                .width(Parent)
                .height(Parent)
                .gap(material_space::MD)
                .align(Center),
        )
}

fn temperature_shape(temperature: i32) -> ExpressiveShape {
    match temperature {
        ..=54 => ExpressiveShape::Cookie4Sided,
        55..=69 => ExpressiveShape::Cookie7Sided,
        70..=84 => ExpressiveShape::VerySunny,
        _ => ExpressiveShape::SoftBurst,
    }
}

fn temperature_badge(temperature: Option<i32>, theme: ThemeColors) -> Rectangle {
    let (shape, label, foreground) = match temperature {
        Some(value) => (
            temperature_shape(value),
            format!("{value} °C"),
            theme.on_secondary_container,
        ),
        None => (ExpressiveShape::Cookie4Sided, "N/D".to_owned(), theme.muted),
    };
    let background = theme.surface(SurfaceLayer::CpuTemperature {
        available: temperature.is_some(),
    });
    let shape = TEMPERATURE_MORPH.with_borrow_mut(|morph| {
        morph.get_or_insert_with(|| ShapeMorph::new(shape)).canvas(
            TEMPERATURE_BADGE,
            shape,
            background,
        )
    });
    let reading = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .align_child(Center, Center)
        .child(
            Column::new(vec![
                Box::new(material_icon(
                    material::icon::DEVICE_THERMOSTAT,
                    material::component::ICON_COMPACT,
                    foreground,
                )),
                Box::new(
                    Text::new(label)
                        .size(material::type_size::TITLE_MEDIUM)
                        .color(foreground),
                ),
            ])
            .gap(material_space::XS)
            .align(Center),
        );
    Rectangle::new()
        .width(TEMPERATURE_BADGE)
        .height(TEMPERATURE_BADGE)
        .child(
            Stack::new(vec![Box::new(shape), Box::new(reading)])
                .width(Parent)
                .height(Parent),
        )
}

fn network_card(connection: &str, hardware: &HardwareStats, theme: ThemeColors) -> Rectangle {
    const INNER_WIDTH: f32 = NETWORK_WIDTH - 2.0 * material_space::LG;
    const GRAPH_HEIGHT: f32 = 88.0;
    let [download, upload] = hardware.traffic.back().copied().unwrap_or_default();
    let rate = |label, value, color| {
        Text::new(format!("{label} {}", format_rate(value)))
            .size(material::type_size::BODY_MEDIUM)
            .color(color)
    };
    let header = Row::new(vec![
        Box::new(material_icon(
            material::icon::NETWORK,
            material::component::ICON_COMPACT,
            theme.accent,
        )),
        Box::new(
            Text::new("Rede")
                .size(material::type_size::TITLE_MEDIUM)
                .color(theme.text),
        ),
        Box::new(
            Text::new(connection)
                .size(material::type_size::BODY_SMALL)
                .color(theme.muted)
                .elide(),
        ),
    ])
    .width(Parent)
    .height(material::component::ICON)
    .gap(material_space::SM)
    .align(Center);
    let rates = Row::new(vec![
        Box::new(rate("Download", download, theme.accent)),
        Box::new(rate("Upload", upload, theme.muted)),
    ])
    .width(Parent)
    .height(material::component::ICON)
    .gap(material_space::SM)
    .align(Center)
    .justify(amane::SpaceBetween);
    let graph = Rectangle::new()
        .width(INNER_WIDTH)
        .height(GRAPH_HEIGHT)
        .clip()
        .child(traffic_graph(hardware, INNER_WIDTH, GRAPH_HEIGHT, theme));
    Rectangle::new()
        .width(NETWORK_WIDTH)
        .height(METRIC_HEIGHT)
        .radius(material_shape::CARD)
        .fill(super::card_surface(theme))
        .padding(material_space::LG)
        .child(
            Column::new(vec![Box::new(header), Box::new(rates), Box::new(graph)])
                .width(Parent)
                .gap(material_space::SM),
        )
}

fn traffic_graph(hardware: &HardwareStats, width: f32, height: f32, theme: ThemeColors) -> Canvas {
    let history = &hardware.traffic;
    let progress = hardware
        .traffic_updated_at
        .filter(|_| history.len() > 1 && crate::motion::animations_enabled())
        .map_or(1.0, |updated| {
            let fraction = (updated.elapsed().as_secs_f32()
                / material::motion::SPATIAL_DEFAULT.as_secs_f32())
            .min(1.0);
            if fraction < 1.0 {
                amane::request_frame();
            }
            fraction * fraction * (3.0 - 2.0 * fraction)
        });
    let ceiling = traffic_ceiling(history, progress);
    let baseline = height - material_space::XS;
    let step = width / (TRAFFIC_SAMPLES - 1) as f32;
    let right = width + step * (1.0 - progress);
    let mut shapes: Vec<Box<dyn Shape>> = Vec::new();
    for (channel, color) in [(1, theme.muted), (0, theme.accent)] {
        let mut points = history.iter().enumerate().map(|(index, rates)| {
            let x = right - (history.len() - 1 - index) as f32 * step;
            let y = baseline * (1.0 - 0.9 * (rates[channel] as f32 / ceiling).min(1.0));
            (x, y)
        });
        if let Some((x, y)) = points.next() {
            let mut line = ShapePath::new().move_to(x, y);
            let mut area = ShapePath::new().move_to(x, baseline).line_to(x, y);
            for (x, y) in points {
                line = line.line_to(x, y);
                area = area.line_to(x, y);
            }
            let fill = Color::rgba(color.red(), color.green(), color.blue(), 64);
            shapes.push(Box::new(area.line_to(right, baseline).close().fill(fill)));
            shapes.push(Box::new(line.stroke(2.0, color)));
        }
    }
    Canvas::new().width(width).height(height).shapes(shapes)
}

fn traffic_ceiling(history: &VecDeque<[u64; 2]>, progress: f32) -> f32 {
    let peak = |start, end| {
        history
            .range(start..end)
            .flatten()
            .copied()
            .max()
            .unwrap_or_default()
            .max(1024) as f32
    };
    let previous = peak(0, history.len().saturating_sub(1));
    let next = peak(history.len().saturating_sub(TRAFFIC_SAMPLES), history.len());
    previous + (next - previous) * progress
}

fn disk_card(hardware: &HardwareStats, theme: ThemeColors) -> Rectangle {
    let usage = hardware.disk_usage.as_ref();
    let label = if usage.is_some_and(|usage| !usage.whole_disk) {
        "Partição do sistema"
    } else {
        "Disco do sistema"
    };
    let mut elements: Vec<Box<dyn Widget>> = vec![Box::new(
        Row::new(vec![
            Box::new(material_icon(
                material::icon::STORAGE,
                material::component::ICON_COMPACT,
                theme.accent,
            )),
            Box::new(
                Text::new(label)
                    .size(material::type_size::TITLE_SMALL)
                    .color(theme.muted),
            ),
        ])
        .width(Parent)
        .height(material::component::ICON)
        .gap(material_space::SM)
        .align(Center)
        .justify(Start),
    )];
    if let Some(kind) = usage.and_then(|usage| usage.kind.as_deref()) {
        elements.push(Box::new(
            Text::new(kind)
                .size(material::type_size::LABEL_LARGE)
                .color(theme.accent)
                .elide(),
        ));
    }
    let (total, detail) = usage.map_or_else(
        || {
            if hardware.sampled {
                (
                    "Indisponível".to_owned(),
                    "Sem dados de armazenamento".to_owned(),
                )
            } else {
                (
                    "Carregando…".to_owned(),
                    "Lendo dados de armazenamento".to_owned(),
                )
            }
        },
        |usage| {
            (
                format!("Total {}", format_storage(usage.capacity)),
                format!(
                    "{} ocupados · {}%",
                    format_storage(usage.used),
                    usage.percent
                ),
            )
        },
    );
    elements.push(Box::new(
        Text::new(total)
            .size(material::type_size::HEADLINE_SMALL)
            .color(theme.text)
            .elide(),
    ));
    elements.push(Box::new(
        Text::new(detail)
            .size(material::type_size::BODY_SMALL)
            .color(theme.muted)
            .wrap()
            .max_lines(2),
    ));
    Rectangle::new()
        .width(DISK_WIDTH)
        .height(METRIC_HEIGHT)
        .radius(material_shape::CARD)
        .fill(super::card_surface(theme))
        .padding(material_space::LG)
        .child(
            Column::new(elements)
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

fn read_temperature() -> Option<i32> {
    fn read_sensor(path: impl AsRef<Path>) -> Option<i32> {
        let millidegrees: i32 = read_trimmed(path).parse().ok()?;
        (-40_000..=150_000)
            .contains(&millidegrees)
            .then_some(millidegrees / 1000)
    }

    let cpu_temperature = fs::read_dir("/sys/class/hwmon")
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let driver = read_trimmed(entry.path().join("name"));
            matches!(
                driver.as_str(),
                "coretemp" | "k10temp" | "zenpower" | "cpu_thermal"
            )
        })
        .flat_map(|entry| {
            fs::read_dir(entry.path())
                .ok()
                .into_iter()
                .flatten()
                .flatten()
        })
        .filter(|file| {
            let name = file.file_name();
            name.to_str()
                .is_some_and(|name| name.starts_with("temp") && name.ends_with("_input"))
        })
        .filter_map(|file| read_sensor(file.path()))
        .max();

    cpu_temperature.or_else(|| {
        fs::read_dir("/sys/class/thermal")
            .ok()?
            .flatten()
            .filter(|entry| {
                let kind = read_trimmed(entry.path().join("type")).to_ascii_lowercase();
                kind.contains("cpu") || kind == "x86_pkg_temp" || kind == "soc_thermal"
            })
            .filter_map(|entry| read_sensor(entry.path().join("temp")))
            .max()
    })
}

#[derive(Clone, PartialEq, Eq)]
struct DiskUsage {
    used: u64,
    capacity: u64,
    percent: u16,
    whole_disk: bool,
    kind: Option<String>,
}

fn read_disk_usage() -> Option<DiskUsage> {
    let layout = read_disk_layout();
    if let Some(usage) = layout.as_ref().and_then(system_disk_usage) {
        return Some(usage);
    }
    let kind = layout.as_ref().and_then(system_disk).and_then(disk_kind);
    read_root_usage(kind)
}

fn read_disk_layout() -> Option<Value> {
    let output = Command::new("timeout")
        .args([
            "2s",
            "lsblk",
            "--json",
            "--bytes",
            "--output",
            "NAME,TYPE,SIZE,FSUSED,UUID,MAJ:MIN,MOUNTPOINTS,ROTA,TRAN",
        ])
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

fn disks(layout: &Value) -> impl Iterator<Item = &Value> {
    layout["blockdevices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|device| device["type"] == "disk")
}

fn system_disk(layout: &Value) -> Option<&Value> {
    let mut system_disks = disks(layout).filter(|disk| disk_devices(disk).any(is_root_mount));
    let disk = system_disks.next()?;
    system_disks.next().is_none().then_some(disk)
}

fn system_disk_usage(layout: &Value) -> Option<DiskUsage> {
    let disk = system_disk(layout)?;
    let capacity = device_bytes(&disk["size"])?;
    let root = disk_devices(disk).find(|device| is_root_mount(device))?;
    device_bytes(&root["fsused"])?;

    let shared_filesystems: HashSet<_> = disks(layout)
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
        kind: disk_kind(disk),
    })
}

fn disk_kind(disk: &Value) -> Option<String> {
    let name = disk["name"].as_str().unwrap_or_default();
    let transport = match disk["tran"].as_str().unwrap_or_default() {
        "nvme" => Some("NVMe"),
        "sata" => Some("SATA"),
        "ata" => Some("ATA"),
        "sas" => Some("SAS"),
        "usb" => Some("USB"),
        "scsi" => Some("SCSI"),
        "iscsi" => Some("iSCSI"),
        "fc" => Some("FC"),
        "mmc" => Some("MMC/SD"),
        "ufs" => Some("UFS"),
        "virtio" => Some("VirtIO"),
        _ if name.starts_with("nvme") => Some("NVMe"),
        _ if name.starts_with("mmcblk") => Some("MMC/SD"),
        _ => None,
    };
    let medium = match transport {
        Some("NVMe") => Some("SSD"),
        Some("MMC/SD" | "UFS" | "VirtIO") => None,
        _ => disk["rota"]
            .as_bool()
            .map(|rotational| if rotational { "HDD" } else { "SSD" }),
    };
    match (medium, transport) {
        (Some(medium), Some(transport)) => Some(format!("{medium} {transport}")),
        (medium, transport) => medium.or(transport).map(str::to_owned),
    }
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

fn read_root_usage(kind: Option<String>) -> Option<DiskUsage> {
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
        kind,
    })
}

type NetworkCounters = HashMap<String, [u64; 2]>;

fn network_counters() -> NetworkCounters {
    let text = fs::read_to_string("/proc/net/dev").unwrap_or_default();
    text.lines()
        .skip(2)
        .filter_map(|line| {
            let (name, counters) = line.split_once(':')?;
            let name = name.trim();
            if name == "lo" {
                return None;
            }
            let mut fields = counters.split_whitespace();
            let received = fields.next()?.parse().ok()?;
            let transmitted = fields.nth(7)?.parse().ok()?;
            Some((name.to_owned(), [received, transmitted]))
        })
        .collect()
}

fn traffic_rates(before: &NetworkCounters, after: &NetworkCounters, elapsed: Duration) -> [u64; 2] {
    let mut totals = [0_u64; 2];
    for (name, now) in after {
        if let Some(previous) = before.get(name) {
            for channel in 0..totals.len() {
                totals[channel] =
                    totals[channel].saturating_add(now[channel].saturating_sub(previous[channel]));
            }
        }
    }
    let seconds = elapsed.as_secs_f64().max(0.1);
    totals.map(|bytes| (bytes as f64 / seconds) as u64)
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
    fn traffic_uses_elapsed_time_without_counting_new_or_reset_interfaces() {
        let before = NetworkCounters::from([
            ("wifi".to_owned(), [4_000, 1_000]),
            ("vpn".to_owned(), [200, 700]),
        ]);
        let after = NetworkCounters::from([
            ("wifi".to_owned(), [6_000, 1_500]),
            ("vpn".to_owned(), [10, 10]),
            ("ethernet".to_owned(), [50_000, 50_000]),
        ]);
        assert_eq!(
            traffic_rates(&before, &after, Duration::from_secs(2)),
            [1_000, 250]
        );
    }

    #[test]
    fn traffic_ceiling_eases_out_a_peak_leaving_the_visible_history() {
        let mut history = VecDeque::from(vec![[4_000, 2_000]; TRAFFIC_SAMPLES + 1]);
        history[0][1] = 10_000;
        assert_eq!(traffic_ceiling(&history, 0.0), 10_000.0);
        assert_eq!(traffic_ceiling(&history, 0.5), 7_000.0);
        assert_eq!(traffic_ceiling(&history, 1.0), 4_000.0);
    }

    #[test]
    fn temperature_shapes_change_at_the_documented_thresholds() {
        assert_eq!(temperature_shape(54), ExpressiveShape::Cookie4Sided);
        assert_eq!(temperature_shape(55), ExpressiveShape::Cookie7Sided);
        assert_eq!(temperature_shape(70), ExpressiveShape::VerySunny);
        assert_eq!(temperature_shape(85), ExpressiveShape::SoftBurst);
    }

    #[test]
    fn disk_usage_counts_mounted_filesystems_once_on_the_system_drive() {
        let devices = json!({
            "blockdevices": [
                { "name": "nvme0n1", "type": "disk", "size": 512_000_000_000_u64, "tran": "nvme", "rota": false, "children": [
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
        assert_eq!(usage.kind.as_deref(), Some("SSD NVMe"));
    }

    #[test]
    fn disk_type_uses_transport_and_rotation_when_available() {
        for (disk, expected) in [
            (json!({"tran": "sata", "rota": false}), Some("SSD SATA")),
            (json!({"tran": "sata", "rota": true}), Some("HDD SATA")),
            (json!({"tran": "sas", "rota": true}), Some("HDD SAS")),
            (json!({"name": "nvme0n1"}), Some("SSD NVMe")),
            (json!({"name": "mmcblk0", "rota": false}), Some("MMC/SD")),
            (json!({"tran": "usb"}), Some("USB")),
            (json!({"rota": true}), Some("HDD")),
            (json!({"name": "sda"}), None),
        ] {
            assert_eq!(disk_kind(&disk).as_deref(), expected);
        }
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
        assert!(system_disk(&devices).is_none());
        assert!(system_disk_usage(&devices).is_none());
    }
}
