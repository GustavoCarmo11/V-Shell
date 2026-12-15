use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::ops::Range;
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
const CPU_CONTROLS_WIDTH: f32 = 132.0;
const TRAFFIC_SAMPLES: usize = 45;
const TRAFFIC_INTERVAL: Duration = Duration::from_secs(1);
const TEMPERATURE_INTERVAL: Duration = Duration::from_secs(3);
const DISK_INTERVAL: Duration = Duration::from_secs(15);
const TRAFFIC_STROKE: f32 = 2.0;
const GRAPH_HEIGHT: f32 = 88.0;
const GRAPH_TOP: f32 = HERO_HEIGHT
    + ROW_GAP
    + material_space::LG
    + 2.0 * (material::component::ICON + material_space::SM);
const CONTENT_WIDTH: f32 = MAIN_WIDTH + COLUMN_GAP + BATTERY_WIDTH;
const CONTENT_HEIGHT: f32 = HERO_HEIGHT + ROW_GAP + METRIC_HEIGHT;
const PREFERRED_SCALE: f32 = 1.10;

thread_local! {
    static TEMPERATURE_MORPH: RefCell<Option<ShapeMorph>> = const { RefCell::new(None) };
}

#[derive(Default, Clone, PartialEq, Eq)]
struct HardwareStats {
    enabled: bool,
    settled: bool,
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
        let mut next_temperature = Instant::now();
        let mut next_disk = Instant::now();
        loop {
            if !Self::read().enabled {
                previous = None;
                next_temperature = Instant::now();
                thread::sleep(Duration::from_millis(250));
                continue;
            }

            let now = Instant::now();
            let counters = network_counters();
            let rates = previous.as_ref().map(|(before, sampled_at)| {
                traffic_rates(before, &counters, now.duration_since(*sampled_at))
            });
            previous = Some((counters, now));
            if let Some(rates) = rates.filter(|rates| Self::read().traffic_needs_sample(*rates)) {
                let mut current = Self::write();
                if current.enabled {
                    // Keep one sample beyond the left edge for the scrolling line.
                    if current.traffic.len() > TRAFFIC_SAMPLES {
                        current.traffic.pop_front();
                    }
                    current.traffic.push_back(rates);
                    current.traffic_updated_at = current.settled.then(Instant::now);
                }
            }
            if now >= next_temperature {
                next_temperature = now + TEMPERATURE_INTERVAL;
                let temperature = read_temperature();
                let update = Self::read().temperature != temperature;
                if update {
                    Self::write().temperature = temperature;
                }
            }
            if now >= next_disk && Self::read().settled {
                next_disk = now + DISK_INTERVAL;
                let disk_usage = read_disk_usage();
                let update = {
                    let current = Self::read();
                    !current.sampled || current.disk_usage != disk_usage
                };
                if update {
                    let mut current = Self::write();
                    current.sampled = true;
                    current.disk_usage = disk_usage;
                }
            }
            thread::sleep(TRAFFIC_INTERVAL.saturating_sub(now.elapsed()));
        }
    }
}

impl HardwareStats {
    fn traffic_needs_sample(&self, rates: [u64; 2]) -> bool {
        // A full, flat history would redraw the same line on every animation frame.
        self.enabled
            && (self.traffic.len() <= TRAFFIC_SAMPLES
                || self.traffic.iter().any(|&sample| sample != rates))
    }
}

pub(super) fn set_visibility(enabled: bool, settled: bool) {
    let changed = {
        let current = HardwareStats::read();
        current.enabled != enabled || current.settled != settled
    };
    if changed {
        let mut state = HardwareStats::write();
        state.enabled = enabled;
        state.settled = settled;
        if !settled {
            state.traffic_updated_at = None;
        }
        if !enabled {
            state.traffic.clear();
        }
    }
}

fn layout_scale(available_width: f32) -> f32 {
    (available_width / CONTENT_WIDTH).clamp(1.0, PREFERRED_SCALE)
}

pub(super) fn content_size(available_width: f32) -> (f32, f32) {
    let scale = layout_scale(available_width);
    (CONTENT_WIDTH * scale, CONTENT_HEIGHT * scale)
}

pub(super) fn view(
    theme: ThemeColors,
    available_width: f32,
    visible_rows: Range<f32>,
) -> Rectangle {
    let scale = layout_scale(available_width);
    let hardware = HardwareStats::read().clone();
    let top_visible = visible_rows.start < HERO_HEIGHT * scale;
    let bottom_visible = visible_rows.end > (HERO_HEIGHT + ROW_GAP) * scale;
    let main_top = if top_visible {
        hero_cards(hardware.temperature, theme, scale)
    } else {
        Rectangle::new()
            .width(MAIN_WIDTH * scale)
            .height(HERO_HEIGHT * scale)
    };
    let main_bottom = if bottom_visible {
        let graph_visible = visible_rows.start < (GRAPH_TOP + GRAPH_HEIGHT) * scale
            && visible_rows.end > GRAPH_TOP * scale;
        metric_cards(&hardware, theme, scale, graph_visible)
    } else {
        Rectangle::new()
            .width(MAIN_WIDTH * scale)
            .height(METRIC_HEIGHT * scale)
    };
    let main_column = Column::new(vec![Box::new(main_top), Box::new(main_bottom)])
        .width(MAIN_WIDTH * scale)
        .height(CONTENT_HEIGHT * scale)
        .gap(ROW_GAP * scale)
        .align(Start)
        .justify(Start);

    let battery = {
        let battery = Battery::read();
        (
            battery.present(),
            battery.percent(),
            battery.charging(),
            battery.full(),
        )
    };
    let battery_card = battery_tank_card(
        battery.0,
        battery.1 as f32,
        battery.2,
        battery.3,
        theme,
        scale,
    );
    // Scale the layout and fonts directly to keep glyphs on the fast path.
    Rectangle::new()
        .width(CONTENT_WIDTH * scale)
        .height(CONTENT_HEIGHT * scale)
        .child(
            Row::new(vec![Box::new(main_column), Box::new(battery_card)])
                .width(Parent)
                .height(Parent)
                .gap(COLUMN_GAP * scale)
                .align(Start)
                .justify(Start),
        )
}

fn hero_cards(temperature: Option<i32>, theme: ThemeColors, scale: f32) -> Rectangle {
    let cpu = Cpu::read().percent();
    let memory = {
        let memory = Memory::read();
        (memory.percent(), memory.used_kib(), memory.total_kib())
    };
    let ram_detail = format!(
        "{} / {} GiB",
        format_gib(memory.1.saturating_mul(1024)),
        format_gib(memory.2.saturating_mul(1024))
    );
    let cpu_card = hero_card(
        material::icon::CPU,
        "CPU",
        cpu,
        "Utilização total do processador",
        Some(cpu_controls(temperature, theme, scale)),
        theme,
        scale,
    );
    let memory_card = hero_card(
        material::icon::MEMORY,
        "Memória",
        memory.0,
        &ram_detail,
        None,
        theme,
        scale,
    );

    Rectangle::new()
        .width(MAIN_WIDTH * scale)
        .height(HERO_HEIGHT * scale)
        .child(
            Row::new(vec![Box::new(cpu_card), Box::new(memory_card)])
                .width(Parent)
                .height(Parent)
                .gap(material_space::MD * scale)
                .align(Start)
                .justify(Start),
        )
}

fn metric_cards(
    hardware: &HardwareStats,
    theme: ThemeColors,
    scale: f32,
    graph_visible: bool,
) -> Rectangle {
    let network = Network::read();
    let connection = if !network.connected() {
        "Desconectado"
    } else if network.ssid().is_empty() {
        "Conectado"
    } else {
        network.ssid()
    };
    Rectangle::new()
        .width(MAIN_WIDTH * scale)
        .height(METRIC_HEIGHT * scale)
        .child(
            Row::new(vec![
                Box::new(network_card(
                    connection,
                    hardware,
                    theme,
                    scale,
                    graph_visible,
                )),
                Box::new(disk_card(hardware, theme, scale)),
            ])
            .width(Parent)
            .height(Parent)
            .gap(material_space::MD * scale)
            .align(Start)
            .justify(Start),
        )
}

fn cpu_controls(temperature: Option<i32>, theme: ThemeColors, scale: f32) -> Rectangle {
    let status = GameMode::status();
    let button = Rectangle::new()
        .width(Parent)
        .height(material::component::BUTTON_HEIGHT * scale)
        .align_child(Center, Center);
    let button = if status.busy {
        button.child(
            Row::new(vec![
                Box::new(crate::material_shapes::loading_indicator_at(
                    material::component::ICON * scale,
                    theme.accent,
                )),
                Box::new(
                    Text::new("Aplicando…")
                        .size(material::type_size::LABEL_LARGE * scale)
                        .color(theme.text),
                ),
            ])
            .gap(material_space::SM * scale)
            .align(Center),
        )
    } else {
        button.child(interaction::filled_toggle_button(
            "performance-game-mode",
            "Modo gamer",
            if status.enabled {
                material::icon::CHECK
            } else {
                material::icon::BOLT
            },
            status.enabled,
            theme,
            scale,
            GameMode::toggle,
        ))
    };
    let mut controls: Vec<Box<dyn Widget>> = vec![
        Box::new(temperature_badge(temperature, theme, scale)),
        Box::new(button),
    ];
    if status.failed {
        controls.push(Box::new(
            Text::new("Falha ao alternar")
                .size(material::type_size::BODY_SMALL * scale)
                .color(theme.error),
        ));
    }
    Rectangle::new()
        .width(CPU_CONTROLS_WIDTH * scale)
        .height(Parent)
        .child(
            Column::new(controls)
                .width(Parent)
                .height(Parent)
                .gap(material_space::XS * scale)
                .align(Center)
                .justify(Center),
        )
}

fn hero_card(
    icon: &'static str,
    label: &str,
    percent: u8,
    detail: &str,
    trailing: Option<Rectangle>,
    theme: ThemeColors,
    scale: f32,
) -> Rectangle {
    const CARD_WIDTH: f32 = (MAIN_WIDTH - material_space::MD) / 2.0;
    const INNER_WIDTH: f32 = CARD_WIDTH - 2.0 * material_space::LG;

    let accent = theme.accent;
    let content_width = match trailing.as_ref().map(Widget::width) {
        Some(amane::Size::Fixed(width)) => (INNER_WIDTH - material_space::MD) * scale - width,
        _ => INNER_WIDTH * scale,
    };
    let progress_bar = progress_bar(
        percent as f32 / 100.0,
        content_width,
        accent,
        theme.divider,
        scale,
    );

    let content = Column::new(vec![
        Box::new(
            Row::new(vec![
                Box::new(material_icon(
                    icon,
                    material::component::ICON_COMPACT * scale,
                    accent,
                )),
                Box::new(
                    Text::new(label.to_owned())
                        .size(material::type_size::TITLE_MEDIUM * scale)
                        .color(accent),
                ),
            ])
            .width(Parent)
            .height(material::component::ICON * scale)
            .gap(material_space::SM * scale)
            .align(Center)
            .justify(Start),
        ),
        Box::new(
            Text::new(format!("{percent}%"))
                .size(material::type_size::DISPLAY_MEDIUM * scale)
                .color(theme.text)
                .elide(),
        ),
        Box::new(progress_bar),
        Box::new(
            Text::new(detail.to_owned())
                .size(material::type_size::BODY_SMALL * scale)
                .color(theme.muted)
                .wrap()
                .max_lines(2),
        ),
    ])
    .width(Parent)
    .height(Parent)
    .gap(material_space::SM * scale)
    .align(Start)
    .justify(Center);
    let mut items: Vec<Box<dyn Widget>> = vec![Box::new(content)];
    if let Some(trailing) = trailing {
        items.push(Box::new(trailing));
    }
    Rectangle::new()
        .width(CARD_WIDTH * scale)
        .height(HERO_HEIGHT * scale)
        .radius(material_shape::CARD * scale)
        .fill(super::card_surface(theme))
        .padding(material_space::LG * scale)
        .child(
            Row::new(items)
                .width(Parent)
                .height(Parent)
                .gap(material_space::MD * scale)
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

fn temperature_badge(temperature: Option<i32>, theme: ThemeColors, scale: f32) -> Rectangle {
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
            TEMPERATURE_BADGE * scale,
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
                    material::component::ICON_COMPACT * scale,
                    foreground,
                )),
                Box::new(
                    Text::new(label)
                        .size(material::type_size::TITLE_MEDIUM * scale)
                        .color(foreground),
                ),
            ])
            .gap(material_space::XS * scale)
            .align(Center),
        );
    Rectangle::new()
        .width(TEMPERATURE_BADGE * scale)
        .height(TEMPERATURE_BADGE * scale)
        .child(
            Stack::new(vec![Box::new(shape), Box::new(reading)])
                .width(Parent)
                .height(Parent),
        )
}

fn network_card(
    connection: &str,
    hardware: &HardwareStats,
    theme: ThemeColors,
    scale: f32,
    graph_visible: bool,
) -> Rectangle {
    const INNER_WIDTH: f32 = NETWORK_WIDTH - 2.0 * material_space::LG;
    let [download, upload] = hardware.traffic.back().copied().unwrap_or_default();
    let rate = |label, value, color| {
        Text::new(format!("{label} {}", format_rate(value)))
            .size(material::type_size::BODY_MEDIUM * scale)
            .color(color)
    };
    let header = Row::new(vec![
        Box::new(material_icon(
            material::icon::NETWORK,
            material::component::ICON_COMPACT * scale,
            theme.accent,
        )),
        Box::new(
            Text::new("Rede")
                .size(material::type_size::TITLE_MEDIUM * scale)
                .color(theme.text),
        ),
        Box::new(
            Text::new(connection)
                .size(material::type_size::BODY_SMALL * scale)
                .color(theme.muted)
                .elide(),
        ),
    ])
    .width(Parent)
    .height(material::component::ICON * scale)
    .gap(material_space::SM * scale)
    .align(Center);
    let rates = Row::new(vec![
        Box::new(rate("Download", download, theme.accent)),
        Box::new(rate("Upload", upload, theme.muted)),
    ])
    .width(Parent)
    .height(material::component::ICON * scale)
    .gap(material_space::SM * scale)
    .align(Center)
    .justify(amane::SpaceBetween);
    let (graph_width, graph_height) = (INNER_WIDTH * scale, GRAPH_HEIGHT * scale);
    let graph = if graph_visible {
        traffic_graph(hardware, graph_width, graph_height, theme, scale)
    } else {
        Canvas::new().width(graph_width).height(graph_height)
    };
    Rectangle::new()
        .width(NETWORK_WIDTH * scale)
        .height(METRIC_HEIGHT * scale)
        .radius(material_shape::CARD * scale)
        .fill(super::card_surface(theme))
        .padding(material_space::LG * scale)
        .child(
            Column::new(vec![Box::new(header), Box::new(rates), Box::new(graph)])
                .width(Parent)
                .gap(material_space::SM * scale),
        )
}

fn traffic_graph(
    hardware: &HardwareStats,
    width: f32,
    height: f32,
    theme: ThemeColors,
    scale: f32,
) -> Canvas {
    let history = &hardware.traffic;
    let progress = hardware
        .traffic_updated_at
        .filter(|_| history.len() > 1)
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
    let baseline = height - material_space::XS * scale;
    let stroke = TRAFFIC_STROKE * scale;
    let step = width / (TRAFFIC_SAMPLES - 1) as f32;
    let right = width + step * (1.0 - progress);
    let mut shapes: Vec<Box<dyn Shape>> = Vec::new();
    for (channel, color) in [(1, theme.muted), (0, theme.accent)] {
        let points = history.iter().enumerate().map(|(index, rates)| {
            let x = right - (history.len() - 1 - index) as f32 * step;
            let y = baseline * (1.0 - 0.9 * (rates[channel] as f32 / ceiling).min(1.0));
            (x, y)
        });
        // Trim the line before rendering so the graph needs no GPU clip layer.
        // Leave half a stroke at either edge for the outline of the line.
        let inset = stroke * 0.5;
        let mut points = clip_traffic_points(points, inset..width - inset).into_iter();
        if let Some((x, y)) = points.next() {
            let mut line = ShapePath::new().move_to(x, y);
            let mut area = ShapePath::new().move_to(x, baseline).line_to(x, y);
            let mut end = x;
            let mut has_fill = y < baseline;
            for (x, y) in points {
                line = line.line_to(x, y);
                area = area.line_to(x, y);
                end = x;
                has_fill |= y < baseline;
            }
            if has_fill {
                let fill = Color::rgba(color.red(), color.green(), color.blue(), 64);
                shapes.push(Box::new(area.line_to(end, baseline).close().fill(fill)));
            }
            shapes.push(Box::new(line.stroke(stroke, color)));
        }
    }
    Canvas::new().width(width).height(height).shapes(shapes)
}

fn clip_traffic_points(
    points: impl IntoIterator<Item = (f32, f32)>,
    bounds: Range<f32>,
) -> Vec<(f32, f32)> {
    let mut visible = Vec::with_capacity(TRAFFIC_SAMPLES + 1);
    let mut previous: Option<(f32, f32)> = None;
    for (x, y) in points {
        let interpolate = |edge: f32, (last_x, last_y): (f32, f32)| {
            (edge, last_y + (y - last_y) * (edge - last_x) / (x - last_x))
        };
        if let Some(last) = previous {
            if last.0 < bounds.start && x > bounds.start {
                visible.push(interpolate(bounds.start, last));
            }
            if last.0 < bounds.end && x > bounds.end {
                visible.push(interpolate(bounds.end, last));
            }
        }
        if x > bounds.end {
            break;
        }
        if x >= bounds.start {
            visible.push((x, y));
        }
        previous = Some((x, y));
    }
    visible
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

fn disk_card(hardware: &HardwareStats, theme: ThemeColors, scale: f32) -> Rectangle {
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
                material::component::ICON_COMPACT * scale,
                theme.accent,
            )),
            Box::new(
                Text::new(label)
                    .size(material::type_size::TITLE_SMALL * scale)
                    .color(theme.muted),
            ),
        ])
        .width(Parent)
        .height(material::component::ICON * scale)
        .gap(material_space::SM * scale)
        .align(Center)
        .justify(Start),
    )];
    if let Some(kind) = usage.and_then(|usage| usage.kind.as_deref()) {
        elements.push(Box::new(
            Text::new(kind)
                .size(material::type_size::LABEL_LARGE * scale)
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
            .size(material::type_size::HEADLINE_SMALL * scale)
            .color(theme.text)
            .elide(),
    ));
    elements.push(Box::new(
        Text::new(detail)
            .size(material::type_size::BODY_SMALL * scale)
            .color(theme.muted)
            .wrap()
            .max_lines(2),
    ));
    Rectangle::new()
        .width(DISK_WIDTH * scale)
        .height(METRIC_HEIGHT * scale)
        .radius(material_shape::CARD * scale)
        .fill(super::card_surface(theme))
        .padding(material_space::LG * scale)
        .child(
            Column::new(elements)
                .width(Parent)
                .height(Parent)
                .gap(material_space::SM * scale)
                .align(Start)
                .justify(Center),
        )
}

fn progress_bar(
    progress: f32,
    width: f32,
    foreground: Color,
    background: Color,
    scale: f32,
) -> Stack {
    Stack::new(vec![
        Box::new(
            Rectangle::new()
                .width(Parent)
                .height(material_space::SM * scale)
                .radius(material_shape::EXTRA_SMALL * scale)
                .fill(background),
        ),
        Box::new(
            Rectangle::new()
                .width(width * progress.clamp(0.0, 1.0))
                .height(material_space::SM * scale)
                .radius(material_shape::EXTRA_SMALL * scale)
                .fill(foreground),
        ),
    ])
    .width(width)
    .height(material_space::SM * scale)
}

fn battery_tank_card(
    present: bool,
    percentage: f32,
    charging: bool,
    full: bool,
    theme: ThemeColors,
    scale: f32,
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
            .arc(CENTER * scale, CENTER * scale, RADIUS * scale, START, sweep)
            .stroke(material_space::SM * scale, color)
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
        Box::new(
            Canvas::new()
                .width(DIAMETER * scale)
                .height(DIAMETER * scale)
                .shapes(arcs),
        ),
        Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .align_child(Center, Center)
                .child(
                    Column::new(vec![
                        Box::new(material_icon(
                            glyph,
                            material::component::ICON * scale,
                            theme.accent,
                        )),
                        Box::new(
                            Text::new(value)
                                .size(material::type_size::HEADLINE_MEDIUM * scale)
                                .color(theme.text),
                        ),
                    ])
                    .align(Center)
                    .gap(material_space::XS * scale),
                ),
        ),
    ])
    .width(DIAMETER * scale)
    .height(DIAMETER * scale);
    Rectangle::new()
        .width(BATTERY_WIDTH * scale)
        .height(CONTENT_HEIGHT * scale)
        .radius(material_shape::CARD * scale)
        .fill(super::card_surface(theme))
        .padding(material_space::LG * scale)
        .align_child(Center, Center)
        .child(
            Column::new(vec![
                Box::new(
                    Text::new("Bateria")
                        .size(material::type_size::TITLE_MEDIUM * scale)
                        .color(theme.text),
                ),
                Box::new(dial),
                Box::new(
                    Text::new(status)
                        .size(material::type_size::BODY_MEDIUM * scale)
                        .color(theme.muted),
                ),
            ])
            .align(Center)
            .gap(material_space::LG * scale),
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
    fn a_full_flat_traffic_history_waits_for_a_change_before_animating_again() {
        let rates = [500, 30];
        let mut stats = HardwareStats {
            enabled: true,
            traffic: VecDeque::from(vec![rates; TRAFFIC_SAMPLES]),
            ..HardwareStats::default()
        };
        assert!(stats.traffic_needs_sample(rates));
        stats.traffic.push_back(rates);
        assert!(!stats.traffic_needs_sample(rates));
        assert!(stats.traffic_needs_sample([750, 30]));
        stats.traffic[0] = [750, 30];
        assert!(stats.traffic_needs_sample(rates));
    }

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
    fn traffic_graph_interpolates_both_edges_during_scroll() {
        let points = [(-10.0, 0.0), (10.0, 20.0), (30.0, 0.0)];
        assert_eq!(
            clip_traffic_points(points, 0.0..20.0),
            [(0.0, 10.0), (10.0, 20.0), (20.0, 10.0)]
        );
        assert!(clip_traffic_points(points, 40.0..50.0).is_empty());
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
