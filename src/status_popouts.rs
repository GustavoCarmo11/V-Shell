use std::cell::Cell;
use std::collections::HashMap;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use amane::{
    Animation, Audio, Blend, Bluetooth, BluetoothDevice, Center, Color, Column, Easing, Network,
    Parent, Rectangle, ScrollArea, Service, Size, Stack, TextInput, Widget, request_frame,
};

use crate::material::interaction::{self, StateLayer};
use crate::material::{self, shape as material_shape, space as material_space};
use crate::material::{component, type_size};
use crate::motion::{Motion, PANEL_HOVER_LEAVE_GRACE, PanelId, Spring, SpringConfig};
use crate::rail_battery::RailBattery;
use crate::rail_popout::{self, CONTENT_FADE, Geometry, SECTION_RESIZE, label, smoothstep};
use crate::theme::ThemeColors;

mod audio_devices;
mod connections;
mod wifi_scan;

use audio_devices::{AudioDevice, AudioDevices, Direction};
use connections::{Connections, Feedback};

const POPOUT_WIDTH: f32 = 336.0;
const WIFI_PASSWORD_ID: &str = "rail-wifi-password";
const BLUETOOTH_DEVICE_LIMIT: usize = 7;
const BLUETOOTH_OFF_HEIGHT: f32 = 148.0;
const AUDIO_DEVICE_ROWS: usize = 4;
const SLIDER_WIDTH: f32 = POPOUT_WIDTH - 2.0 * material_space::LG;
const SLIDER_TRAVEL: f32 = SLIDER_WIDTH - component::SLIDER_HANDLE_WIDTH;
const VOLUME_CONTROL: &str = "output-volume";
const VOLUME_SLIDER_SPRING: SpringConfig = SpringConfig {
    stiffness: 280.0,
    damping: 34.0,
    rest_delta: 0.0015,
    rest_speed: 0.035,
    max_duration: material::motion::EFFECTS_SLOW,
    ..SpringConfig::component()
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatusSection {
    Battery,
    Wifi,
    Bluetooth,
    Audio,
}

struct SelectionState {
    current: StatusSection,
    previous: StatusSection,
    changed_at: Instant,
    target_height: f32,
    size_motion: Spring,
}

impl Default for SelectionState {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            current: StatusSection::Battery,
            previous: StatusSection::Battery,
            changed_at: now,
            target_height: 0.0,
            size_motion: Spring::new(0.0, SpringConfig::panel_resize()),
        }
    }
}

static SELECTION: OnceLock<Mutex<SelectionState>> = OnceLock::new();
static WIFI_SELECTION: OnceLock<Mutex<String>> = OnceLock::new();
static CONTROL_MOTIONS: OnceLock<Mutex<HashMap<&'static str, ControlMotion>>> = OnceLock::new();
static CONTROL_SPRINGS: OnceLock<Mutex<HashMap<&'static str, Spring>>> = OnceLock::new();

thread_local! {
    static HOVERED_TRIGGER: Cell<Option<StatusSection>> = const { Cell::new(None) };
}

struct ControlMotion {
    animation: Animation<f32>,
    target: f32,
    pending_since: Option<Instant>,
}

fn selection() -> &'static Mutex<SelectionState> {
    SELECTION.get_or_init(|| Mutex::new(SelectionState::default()))
}

pub fn active_section() -> StatusSection {
    selection()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .current
}

pub fn preload_audio_devices() {
    drop(AudioDevices::read());
}

pub fn clear_wifi_focus() {
    TextInput::clear_focus(WIFI_PASSWORD_ID);
}

fn clear_wifi_password_prompt() {
    if let Some(selection) = WIFI_SELECTION.get() {
        selection
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
    }
    clear_wifi_focus();
}

fn control_motion_value(key: &'static str, actual: f32) -> f32 {
    let mut motions = CONTROL_MOTIONS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let motion = motions.entry(key).or_insert_with(|| ControlMotion {
        animation: Animation::new(actual)
            .duration(material::motion::EFFECTS_FAST)
            .easing(Easing::Out),
        target: actual,
        pending_since: None,
    });

    if motion.pending_since.is_some() {
        request_frame();
        if (actual - motion.target).abs() < 0.015 {
            motion.pending_since = None;
        } else if motion
            .pending_since
            .is_some_and(|since| since.elapsed() >= Duration::from_secs(2))
        {
            motion.pending_since = None;
            motion.target = actual;
            motion.animation.to(actual);
        }
    } else if (actual - motion.target).abs() > 0.005 {
        motion.target = actual;
        motion.animation.to(actual);
    }

    if key == VOLUME_CONTROL {
        drop(motions);
        control_motion_position(key, actual)
    } else {
        motion.animation.value()
    }
}

fn control_spring_config(key: &'static str) -> SpringConfig {
    if key == VOLUME_CONTROL {
        VOLUME_SLIDER_SPRING
    } else {
        SpringConfig::component()
    }
}

fn control_motion_position(key: &'static str, actual: f32) -> f32 {
    let (target, pending) = CONTROL_MOTIONS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(key)
        .map(|motion| (motion.target, motion.pending_since.is_some()))
        .unwrap_or((actual, false));
    let requested = if pending { target } else { actual };
    let mut springs = CONTROL_SPRINGS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let config = control_spring_config(key);
    let spring = springs
        .entry(key)
        .or_insert_with(|| Spring::new(actual, config));
    if (requested - spring.target()).abs() > 0.005 {
        spring.set_target_with_config(requested, config);
    }
    let sample = spring.sample();
    if !sample.settled {
        request_frame();
    }
    sample.position
}

fn request_control_value(key: &'static str, actual: f32, target: f32) {
    let mut motions = CONTROL_MOTIONS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let motion = motions.entry(key).or_insert_with(|| ControlMotion {
        animation: Animation::new(actual)
            .duration(material::motion::EFFECTS_FAST)
            .easing(Easing::Out),
        target: actual,
        pending_since: None,
    });
    motion.target = target;
    motion.pending_since = Some(Instant::now());
    motion.animation.to(target);
    drop(motions);
    let mut springs = CONTROL_SPRINGS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let config = control_spring_config(key);
    let spring = springs
        .entry(key)
        .or_insert_with(|| Spring::new(actual, config));
    spring.set_target_with_config(target, config);
    request_frame();
}

fn requested_control_value(key: &'static str, actual: f32) -> f32 {
    CONTROL_MOTIONS
        .get()
        .and_then(|motions| {
            motions
                .lock()
                .ok()?
                .get(key)
                .filter(|motion| motion.pending_since.is_some())
                .map(|motion| motion.target)
        })
        .unwrap_or(actual)
}

fn flip_control_value(key: &'static str, actual: f32) -> bool {
    let current_target = CONTROL_MOTIONS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(key)
        .map(|motion| motion.target)
        .unwrap_or(actual);
    let enabled = current_target < 0.5;
    request_control_value(key, actual, if enabled { 1.0 } else { 0.0 });
    enabled
}

pub fn status_trigger(section: StatusSection, widget: Rectangle) -> Rectangle {
    widget.on_move(move |_| {
        crate::tray::clear_pointer();
        if !crate::right_panels::power_is_open() {
            let entered = HOVERED_TRIGGER.replace(Some(section)) != Some(section);
            if Motion::is_open(PanelId::QuickSettings) && active_section() == section {
                Motion::cancel_scheduled_close(PanelId::QuickSettings);
            } else if entered {
                open_section(section);
            }
        }
    })
}

pub fn update_pointer(inside_panel: bool) {
    HOVERED_TRIGGER.set(None);
    if Motion::is_open(PanelId::QuickSettings) {
        if inside_panel {
            Motion::cancel_scheduled_close(PanelId::QuickSettings);
        } else {
            Motion::schedule_close(PanelId::QuickSettings, PANEL_HOVER_LEAVE_GRACE);
        }
    }
}

fn open_section(section: StatusSection) {
    let mut state = selection()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if state.current != section {
        interaction::clear_hover();
        state.previous = state.current;
        state.current = section;
        state.changed_at = Instant::now();
        request_frame();
    }
    drop(state);
    if section != StatusSection::Wifi {
        clear_wifi_focus();
    }
    Motion::open(PanelId::QuickSettings);
}

pub struct StatusPopout {
    pub widget: Rectangle,
    /// Animated bounds and deformation shared by drawing and hit testing.
    pub geometry: Option<Geometry>,
}

pub fn status_popout(
    theme: ThemeColors,
    width: f32,
    height: f32,
    bottom_frame: f32,
) -> StatusPopout {
    let motion = rail_popout::sample(PanelId::QuickSettings);
    if motion.settled && !motion.is_open {
        return StatusPopout {
            widget: Rectangle::new().width(width).height(height),
            geometry: None,
        };
    }

    let network = Network::read();
    let bluetooth = Bluetooth::read();
    let battery = RailBattery::snapshot();
    let audio = Audio::read();
    let audio_devices = AudioDevices::read();

    let (current, previous, fade, panel_height) = {
        let mut state = selection()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let current = state.current;
        let previous = state.previous;

        let desired_height = section_height(current, &network, &bluetooth, &audio_devices);
        if state.target_height == 0.0 {
            state.size_motion = Spring::new(desired_height, SpringConfig::panel_resize());
            state.target_height = desired_height;
        } else if (desired_height - state.target_height).abs() > 1.0 {
            let spring = if previous != current && motion.is_open && motion.progress >= 0.9 {
                SECTION_RESIZE
            } else {
                SpringConfig::panel_resize()
            };
            state
                .size_motion
                .set_target_with_config(desired_height, spring);
            state.target_height = desired_height;
        }
        let size_sample = state.size_motion.sample();

        let fade =
            smoothstep(state.changed_at.elapsed().as_secs_f32() / CONTENT_FADE.as_secs_f32());
        if fade < 1.0 || !size_sample.settled {
            request_frame();
        }
        if fade >= 1.0 {
            state.previous = state.current;
        }

        let max_height = (height - bottom_frame - 16.0).max(1.0);
        (
            current,
            previous,
            fade,
            size_sample.position.clamp(1.0, max_height),
        )
    };

    let mut content_layers: Vec<Box<dyn Widget>> = Vec::new();
    if previous != current && fade < 1.0 {
        let outgoing = section_content(
            previous,
            false,
            theme,
            &network,
            &bluetooth,
            &battery,
            &audio,
            &audio_devices,
        );
        content_layers.push(Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .opacity(1.0 - fade)
                .child(outgoing),
        ));
    }
    let incoming = section_content(
        current,
        true,
        theme,
        &network,
        &bluetooth,
        &battery,
        &audio,
        &audio_devices,
    );
    content_layers.push(Box::new(
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .opacity(fade)
            .on_click(|_| {})
            .child(incoming),
    ));

    let content = Stack::new(content_layers).width(Parent).height(Parent);
    let panel = Rectangle::new()
        .width(POPOUT_WIDTH)
        .height(panel_height)
        .opacity(motion.content_opacity)
        .align_child(Center, Center)
        .child(content);
    let surface_y = (height - panel_height - bottom_frame).max(16.0);
    let geometry = Geometry::new(motion, POPOUT_WIDTH, panel_height, surface_y);
    let panel_viewport = geometry.viewport(panel);
    StatusPopout {
        widget: Geometry::clip_to_rail(panel_viewport),
        geometry: Some(geometry),
    }
}

fn section_height(
    section: StatusSection,
    network: &Network,
    bluetooth: &Bluetooth,
    audio: &AudioDevices,
) -> f32 {
    match section {
        StatusSection::Battery => 180.0,
        StatusSection::Wifi => {
            let networks = network.access_points().len().min(8);
            let empty_message = usize::from(networks == 0 && network.wifi_enabled());
            let password_prompt = usize::from(WIFI_SELECTION.get().is_some_and(|selection| {
                !selection
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .is_empty()
            }));
            let children = 4 + networks + empty_message + password_prompt;
            let rows_height = networks as f32 * material::component::LIST_ITEM_COMPACT;
            let empty_height = empty_message as f32 * 19.0;
            let password_height = password_prompt as f32 * 44.0;
            (32.0
                + 28.0
                + 42.0
                + 18.0
                + rows_height
                + empty_height
                + password_height
                + 42.0
                + children.saturating_sub(1) as f32 * material_space::SM)
                .max(180.0)
        }
        StatusSection::Bluetooth if !bluetooth.powered() => BLUETOOTH_OFF_HEIGHT,
        StatusSection::Bluetooth => {
            let devices = bluetooth.devices().len().min(BLUETOOTH_DEVICE_LIMIT) as f32;
            BLUETOOTH_OFF_HEIGHT
                + material::component::BUTTON_HEIGHT
                + material_space::SM
                + devices * (material::component::LIST_ITEM_COMPACT + material_space::SM)
        }
        StatusSection::Audio => {
            let list_height = |count: usize| {
                audio_device_list_height(count.min(AUDIO_DEVICE_ROWS)).max(component::ICON_COMPACT)
            };
            (2.0 * material_space::LG
                + 3.0 * component::ICON
                + 5.0 * material_space::SM
                + component::SLIDER_CONTROL_HEIGHT
                + list_height(audio.outputs.len())
                + list_height(audio.inputs.len()))
            .max(252.0)
        }
    }
}

fn section_content(
    section: StatusSection,
    active: bool,
    theme: ThemeColors,
    network: &Network,
    bluetooth: &Bluetooth,
    battery: &RailBattery,
    audio: &Audio,
    audio_devices: &AudioDevices,
) -> Rectangle {
    match section {
        StatusSection::Battery => battery_content(theme, battery),
        StatusSection::Wifi => wifi_content(theme, network, active),
        StatusSection::Bluetooth => bluetooth_content(theme, bluetooth),
        StatusSection::Audio => audio_content(theme, audio, audio_devices),
    }
}

fn battery_content(theme: ThemeColors, battery: &RailBattery) -> Rectangle {
    if !battery.present {
        return card_content(
            vec![Box::new(label(
                "Bateria indisponível",
                theme.text,
                material::type_size::TITLE_MEDIUM,
            ))],
            theme,
        );
    }
    let charging = battery.charging && battery.percent < 100;
    let battery_detail = if charging {
        battery.charge_minutes.map_or_else(
            || "Carregando! Tempo estimado indisponível".to_owned(),
            |minutes| {
                format!(
                    "Carregando! Tempo estimado: {} h {} min",
                    minutes / 60,
                    minutes % 60
                )
            },
        )
    } else if !battery.plugged_in {
        battery.remaining_minutes.map_or_else(
            || "Autonomia indisponível".to_owned(),
            |minutes| {
                let hours = minutes / 60;
                let remaining = if hours > 0 {
                    format!("{hours} h {} min", minutes % 60)
                } else {
                    format!("{minutes} min")
                };
                format!("Autonomia estimada · {remaining}")
            },
        )
    } else if battery.full || battery.percent == 100 {
        "Carga completa!".to_owned()
    } else {
        "Conectado à energia".to_owned()
    };
    let mut children: Vec<Box<dyn Widget>> = vec![Box::new(label(
        format!("Restante: {}%", battery.percent),
        theme.text,
        18.0,
    ))];
    let detail = label(
        battery_detail,
        theme.text,
        material::type_size::TITLE_MEDIUM,
    );
    children.push(Box::new(if charging {
        detail.wrap().max_lines(2)
    } else {
        detail
    }));
    children.push(Box::new(profile_picker(theme)));
    card_content_with_justify(children, amane::SpaceBetween.into())
}

const PROFILES: [(&str, &str); 3] = [
    ("power-saver", material::icon::ECO),
    ("balanced", material::icon::BALANCE),
    ("performance", material::icon::ROCKET),
];
const PROFILE_POSITION: &str = "power-profile-position";

#[derive(Default)]
struct PowerProfile {
    selected: Option<usize>,
    pending: Option<usize>,
}

impl Service for PowerProfile {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        thread::spawn(|| {
            let selected = Command::new("timeout")
                .args(["3s", "powerprofilesctl", "get"])
                .output()
                .ok()
                .filter(|output| output.status.success())
                .and_then(|output| {
                    let active = String::from_utf8_lossy(&output.stdout);
                    PROFILES.iter().position(|(id, _)| *id == active.trim())
                });
            Self::write().selected = selected;
        });
    }
}

fn select_power_profile(index: usize) {
    let mut state = PowerProfile::write();
    if state.selected.is_none() || state.selected == Some(index) || state.pending.is_some() {
        return;
    }
    state.pending = Some(index);
    drop(state);

    thread::spawn(move || {
        let applied = Command::new("timeout")
            .args(["3s", "powerprofilesctl", "set", PROFILES[index].0])
            .status()
            .is_ok_and(|status| status.success());
        let mut state = PowerProfile::write();
        state.pending = None;
        if applied {
            state.selected = Some(index);
        }
    });
}

fn profile_picker(theme: ThemeColors) -> Rectangle {
    const SIZE: f32 = material::component::BUTTON_HEIGHT;
    const WIDTH: f32 = (POPOUT_WIDTH - 2.0 * (material_space::LG + material_space::XS)) / 3.0;
    let profile = PowerProfile::read();
    let selected = profile.pending.or(profile.selected);
    let selectable = selected.is_some();
    let position = selected.map(|index| control_motion_position(PROFILE_POSITION, index as f32));
    let indicator = Rectangle::new()
        .width(WIDTH)
        .height(SIZE)
        .radius(material_shape::FULL)
        .fill(theme.active_surface)
        .opacity(if position.is_some() { 1.0 } else { 0.0 })
        .translate(position.unwrap_or_default() * WIDTH, 0.0);
    let choices = PROFILES
        .into_iter()
        .enumerate()
        .map(|(index, (id, icon))| {
            let selected = position.map_or(0.0, |position| {
                (1.0 - (position - index as f32).abs()).clamp(0.0, 1.0)
            });
            let content = Rectangle::new()
                .width(Parent)
                .height(SIZE)
                .align_child(Center, Center)
                .child(material::icon(
                    icon,
                    material::component::ICON,
                    Color::blend(theme.muted, theme.active_text, selected),
                ));
            let button = if selectable {
                interaction::action(
                    content,
                    SIZE,
                    id.to_owned(),
                    StateLayer {
                        color: theme.text,
                        radius: material_shape::FULL.into(),
                    },
                    move || select_power_profile(index),
                )
            } else {
                content
            };
            Box::new(Rectangle::new().width(WIDTH).height(SIZE).child(button)) as Box<dyn Widget>
        })
        .collect();

    Rectangle::new()
        .width(Parent)
        .height(SIZE + material_space::SM)
        .radius(material_shape::FULL)
        .fill(theme.workspace_group_surface)
        .padding(material_space::XS)
        .opacity(if selectable { 1.0 } else { 0.62 })
        .child(
            Stack::new(vec![
                Box::new(indicator),
                Box::new(amane::Row::new(choices).width(Parent).height(Parent)),
            ])
            .width(Parent)
            .height(Parent),
        )
}

fn wifi_content(theme: ThemeColors, network: &Network, active: bool) -> Rectangle {
    let mut children: Vec<Box<dyn Widget>> = vec![Box::new(label(
        "Wireless",
        theme.text,
        material::type_size::TITLE_LARGE,
    ))];
    let wifi_enabled = network.wifi_enabled();
    let connections = Connections::read();
    let attempt = connections.wifi().filter(|_| wifi_enabled);
    let busy = attempt.is_some_and(|(_, feedback)| feedback.pending());
    children.push(Box::new(toggle_row(
        "wifi-enabled",
        "Ativado",
        wifi_enabled,
        theme,
        |enabled| {
            if !enabled {
                clear_wifi_password_prompt();
            }
            Network::set_wifi(enabled);
        },
    )));
    let (availability, color) = match attempt {
        Some((ssid, Feedback::Connecting)) => (format!("Conectando a {ssid}…"), theme.accent),
        Some((ssid, Feedback::Unconfirmed)) => {
            (format!("Conexão não confirmada · {ssid}"), theme.error)
        }
        _ => (
            format!("{} rede(s) disponível(is)", network.access_points().len()),
            theme.muted,
        ),
    };
    children.push(Box::new(
        label(availability, color, type_size::BODY_MEDIUM).elide(),
    ));
    if network.access_points().is_empty() && wifi_enabled {
        children.push(Box::new(label(
            "Nenhuma rede encontrada. Atualize a busca.",
            theme.muted,
            type_size::BODY_MEDIUM,
        )));
    }
    for point in network.access_points().iter().take(8) {
        let ssid = point.ssid().to_owned();
        let saved = point.saved();
        let secured = point.secured();
        let connected = point.active();
        let feedback = attempt
            .filter(|(target, _)| *target == ssid)
            .map_or(Feedback::Idle, |(_, feedback)| feedback);
        let selected_ssid = ssid.clone();
        children.push(Box::new(wifi_network_row(
            &ssid,
            point.strength(),
            secured,
            connected,
            feedback,
            theme,
            move || {
                if !active || !wifi_enabled || connected || busy {
                    return;
                }
                if saved || !secured {
                    if connections::connect_wifi(&selected_ssid, None) {
                        clear_wifi_password_prompt();
                    }
                } else {
                    *WIFI_SELECTION
                        .get_or_init(|| Mutex::new(String::new()))
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()) = selected_ssid.clone();
                    TextInput::set_text(WIFI_PASSWORD_ID, "");
                }
            },
        )));
    }
    if active
        && WIFI_SELECTION.get().is_some_and(|selection| {
            !selection
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .is_empty()
        })
    {
        let password_input = TextInput::new(WIFI_PASSWORD_ID)
            .width(Parent)
            .size(type_size::BODY_LARGE + type_size::POPOUT_INCREMENT)
            .color(theme.text)
            .placeholder("Digite a senha e pressione Enter")
            .password()
            .on_submit(|password| {
                let ssid = WIFI_SELECTION
                    .get_or_init(|| Mutex::new(String::new()))
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clone();
                if !ssid.is_empty() && connections::connect_wifi(&ssid, Some(&password)) {
                    clear_wifi_password_prompt();
                }
            });
        children.push(Box::new(
            Rectangle::new()
                .width(Parent)
                .height(44.0)
                .radius(material_shape::CONTROL)
                .fill(theme.button_surface)
                .padding(material_space::SM)
                .align_child(amane::Start, Center)
                .child(if Motion::is_open(PanelId::QuickSettings) {
                    password_input.focused()
                } else {
                    password_input
                }),
        ));
    }
    children.push(Box::new(wifi_scan::button(theme, wifi_enabled)));
    card_content(children, theme)
}

fn bluetooth_content(theme: ThemeColors, bluetooth: &Bluetooth) -> Rectangle {
    let mut children: Vec<Box<dyn Widget>> = vec![Box::new(label(
        "Bluetooth",
        theme.text,
        material::type_size::TITLE_LARGE,
    ))];
    let powered = bluetooth.powered();
    children.push(Box::new(toggle_row(
        "bluetooth-enabled",
        "Ativado",
        powered,
        theme,
        Bluetooth::set_powered,
    )));
    if powered {
        let scanning = bluetooth.scanning();
        children.push(Box::new(toggle_row(
            "bluetooth-discovery",
            "Buscando dispositivos",
            scanning,
            theme,
            |enabled| {
                if enabled {
                    Bluetooth::start_scan();
                } else {
                    Bluetooth::stop_scan();
                }
            },
        )));
    }
    let devices = bluetooth.devices();
    let connections = Connections::read();
    let availability = if !powered {
        "Bluetooth desativado".to_owned()
    } else if devices.is_empty() {
        "Nenhum dispositivo disponível".to_owned()
    } else {
        format!("{} dispositivos disponíveis", devices.len())
    };
    children.push(Box::new(label(
        availability,
        theme.muted,
        type_size::BODY_MEDIUM,
    )));
    for device in devices
        .iter()
        .take(if powered { BLUETOOTH_DEVICE_LIMIT } else { 0 })
    {
        let feedback = connections.bluetooth(device.path());
        let description = match feedback {
            Feedback::Connecting => "Conectando…",
            Feedback::Disconnecting => "Desconectando…",
            Feedback::Unconfirmed => "Operação não confirmada",
            Feedback::Idle if device.connected() => "Conectado",
            Feedback::Idle if device.paired() => "Emparelhado",
            Feedback::Idle => "Disponível",
        };
        children.push(Box::new(bluetooth_device_row(
            device,
            description,
            feedback,
            theme,
        )));
    }
    let justification = if powered {
        amane::Start.into()
    } else {
        amane::SpaceBetween
    };
    card_content_with_justify(children, justification)
}

fn audio_content(theme: ThemeColors, audio: &Audio, devices: &AudioDevices) -> Rectangle {
    let mut children: Vec<Box<dyn Widget>> = vec![Box::new(label(
        "Dispositivo de saída",
        theme.text,
        material::type_size::TITLE_MEDIUM,
    ))];
    if devices.outputs.is_empty() {
        children.push(Box::new(label(
            "Nenhum dispositivo de saída encontrado",
            theme.muted,
            12.0,
        )));
    } else {
        children.push(Box::new(audio_device_list(
            &devices.outputs,
            &devices.default_output,
            Direction::Output,
            theme,
        )));
    }

    children.push(Box::new(label(
        "Dispositivo de entrada",
        theme.text,
        material::type_size::TITLE_MEDIUM,
    )));
    if devices.inputs.is_empty() {
        children.push(Box::new(label(
            "Nenhum dispositivo de entrada encontrado",
            theme.muted,
            12.0,
        )));
    } else {
        children.push(Box::new(audio_device_list(
            &devices.inputs,
            &devices.default_input,
            Direction::Input,
            theme,
        )));
    }

    let actual = f32::from(audio.volume().min(100)) / 100.0;
    let slider_position = control_motion_value(VOLUME_CONTROL, actual).clamp(0.0, 1.0);
    let requested = (requested_control_value(VOLUME_CONTROL, actual) * 100.0).round() as u8;
    let volume_label = if audio.muted() {
        format!("Volume · {requested} % · mudo")
    } else {
        format!("Volume · {requested} %")
    };
    children.push(Box::new(label(
        volume_label,
        theme.text,
        material::type_size::TITLE_MEDIUM,
    )));
    children.push(Box::new(volume_slider(actual, slider_position, theme)));
    card_content(children, theme)
}

fn audio_device_list(
    devices: &[AudioDevice],
    default: &str,
    direction: Direction,
    theme: ThemeColors,
) -> ScrollArea {
    let rows = devices
        .iter()
        .map(|device| {
            let name = device.name.clone();
            Box::new(audio_device_row(
                format!("{}:{name}", direction.kind()),
                &device.description,
                device.name == default,
                theme,
                move || AudioDevices::select(direction, name.clone()),
            )) as Box<dyn Widget>
        })
        .collect();
    let scroll_id = match direction {
        Direction::Output => "rail-audio-output-devices",
        Direction::Input => "rail-audio-input-devices",
    };
    ScrollArea::new(
        scroll_id,
        Column::new(rows)
            .width(Parent)
            .height(audio_device_list_height(devices.len()))
            .gap(material_space::SM),
    )
    .width(Parent)
    .height(audio_device_list_height(
        devices.len().min(AUDIO_DEVICE_ROWS),
    ))
}

fn audio_device_list_height(rows: usize) -> f32 {
    rows as f32 * component::LIST_ITEM_COMPACT + rows.saturating_sub(1) as f32 * material_space::SM
}

fn audio_device_row(
    key: String,
    title: &str,
    selected: bool,
    theme: ThemeColors,
    on_select: impl Fn() + Clone + 'static,
) -> Rectangle {
    let selection = interaction::selection(&key, selected);
    // A stroked border breaks the GPU batch for every row under nonuniform
    // wobble. The Material glyph and filled dot both use the quad renderer.
    let ring = material::icon(
        material::icon::RADIO_UNCHECKED,
        component::ICON,
        Color::blend(theme.muted, theme.accent, selection),
    );
    let mark_size = component::RADIO_MARK_DIAMETER * selection;
    let radio = Stack::new(vec![
        Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .align_child(Center, Center)
                .child(ring),
        ),
        Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .align_child(Center, Center)
                .child(
                    Rectangle::new()
                        .width(mark_size)
                        .height(mark_size)
                        .radius(material_shape::FULL)
                        .fill(theme.accent),
                ),
        ),
    ])
    .width(component::RADIO_DIAMETER)
    .height(component::RADIO_DIAMETER);
    let radio = control_action(
        Rectangle::new()
            .width(component::ICON)
            .height(component::ICON)
            .align_child(Center, Center)
            .child(radio),
        component::ICON,
        key,
        theme,
        on_select.clone(),
    );
    let row = Rectangle::new()
        .width(Parent)
        .height(material::component::LIST_ITEM_COMPACT)
        .fill(Color::TRANSPARENT)
        .child(
            amane::Row::new(vec![
                Box::new(radio),
                Box::new(
                    label(
                        title,
                        Color::blend(theme.text, theme.accent, selection),
                        type_size::BODY_MEDIUM,
                    )
                    .elide(),
                ),
            ])
            .width(Parent)
            .height(Parent)
            .gap(material_space::SM)
            .align(Center)
            .justify(amane::Start),
        );
    clickable_row(row, on_select)
}

fn volume_slider(actual: f32, progress: f32, theme: ThemeColors) -> Rectangle {
    let handle_left = SLIDER_TRAVEL * progress;
    let active_width = (handle_left - component::SLIDER_HANDLE_GAP).max(0.0);
    let inactive_start =
        (handle_left + component::SLIDER_HANDLE_WIDTH + component::SLIDER_HANDLE_GAP)
            .min(SLIDER_WIDTH);
    let inactive_width = SLIDER_WIDTH - inactive_start;
    let track_y = (component::SLIDER_CONTROL_HEIGHT - component::SLIDER_MEDIUM_TRACK) * 0.5;
    let handle_y =
        (component::SLIDER_CONTROL_HEIGHT - component::SLIDER_MEDIUM_HANDLE_HEIGHT) * 0.5;

    let outer = component::SLIDER_MEDIUM_RADIUS;
    let inner = component::SLIDER_INSIDE_RADIUS;
    let active_track = Rectangle::new()
        .width(active_width)
        .height(component::SLIDER_MEDIUM_TRACK)
        .radius_top_left(outer)
        .radius_bottom_left(outer)
        .radius_top_right(inner)
        .radius_bottom_right(inner)
        .fill(theme.accent)
        .translate(0.0, track_y);
    let inactive_track = Rectangle::new()
        .width(inactive_width)
        .height(component::SLIDER_MEDIUM_TRACK)
        .radius_top_left(inner)
        .radius_bottom_left(inner)
        .radius_top_right(outer)
        .radius_bottom_right(outer)
        .fill(theme.secondary_container)
        .translate(inactive_start, track_y);
    let stop = Rectangle::new()
        .width(component::SLIDER_STOP_SIZE)
        .height(component::SLIDER_STOP_SIZE)
        .radius(material_shape::FULL)
        .fill(theme.on_secondary_container)
        .opacity(((inactive_width - outer) / outer).clamp(0.0, 1.0))
        .translate(
            SLIDER_WIDTH - outer,
            (component::SLIDER_CONTROL_HEIGHT - component::SLIDER_STOP_SIZE) * 0.5,
        );
    let handle_hit_width = component::ICON;
    let handle_hit_left = (handle_left + (component::SLIDER_HANDLE_WIDTH - handle_hit_width) * 0.5)
        .clamp(0.0, SLIDER_WIDTH - handle_hit_width);
    let handle = Rectangle::new()
        .width(component::SLIDER_HANDLE_WIDTH)
        .height(component::SLIDER_MEDIUM_HANDLE_HEIGHT)
        .radius(material_shape::FULL)
        .fill(Color::blend(
            theme.accent,
            theme.on_accent,
            interaction::opacity(VOLUME_CONTROL),
        ))
        .translate(handle_left - handle_hit_left, 0.0);
    let handle = Rectangle::new()
        .width(handle_hit_width)
        .height(component::SLIDER_MEDIUM_HANDLE_HEIGHT)
        .translate(handle_hit_left, handle_y)
        .on_hover(|inside| interaction::hover(VOLUME_CONTROL, inside))
        .child(handle);

    let set = move |value: u8| {
        let target = f32::from(value) / 100.0;
        if (requested_control_value(VOLUME_CONTROL, actual) - target).abs() > 0.005 {
            request_control_value(VOLUME_CONTROL, actual, target);
            Audio::set_volume(value);
        }
    };
    Rectangle::new()
        .width(SLIDER_WIDTH)
        .height(component::SLIDER_CONTROL_HEIGHT)
        .child(
            Stack::new(vec![
                Box::new(active_track),
                Box::new(inactive_track),
                Box::new(stop),
                Box::new(handle),
            ])
            .width(Parent)
            .height(Parent),
        )
        .cursor(amane::Pointer)
        .on_drag(move |point| {
            let fraction = (point.x - component::SLIDER_HANDLE_WIDTH * 0.5) / SLIDER_TRAVEL;
            set((fraction.clamp(0.0, 1.0) * 100.0).round() as u8);
        })
        .on_scroll(move |scroll| {
            if scroll.y != 0.0 {
                let step = if scroll.y < 0.0 { 5 } else { -5 };
                let requested =
                    (requested_control_value(VOLUME_CONTROL, actual) * 100.0).round() as i16;
                set((requested + step).clamp(0, 100) as u8);
            }
        })
}

fn wifi_network_row(
    ssid: &str,
    strength: u8,
    secured: bool,
    connected: bool,
    feedback: Feedback,
    theme: ThemeColors,
    on_select: impl Fn() + Clone + 'static,
) -> Rectangle {
    let key = format!("wifi:{ssid}");
    let progress = interaction::selection(&key, connected);
    let foreground = Color::blend(theme.text, theme.accent, progress);
    let mut row: Vec<Box<dyn Widget>> = vec![Box::new(crate::material::icon(
        material::wifi_strength_icon(strength),
        component::ICON_COMPACT,
        if strength >= 60 {
            theme.accent
        } else {
            theme.muted
        },
    ))];
    if secured {
        row.push(Box::new(crate::material::icon(
            material::icon::LOCK,
            17.0,
            theme.muted,
        )));
    }
    row.push(Box::new(
        label(ssid, foreground, type_size::BODY_LARGE).elide(),
    ));
    let indicator = connection_indicator(
        feedback,
        material::icon::LINK,
        material::icon::CHECK,
        progress,
        theme,
    );
    row.push(Box::new(control_action(
        indicator,
        component::ICON,
        key,
        theme,
        on_select.clone(),
    )));

    let row = Rectangle::new()
        .width(Parent)
        .height(material::component::LIST_ITEM_COMPACT)
        .fill(Color::TRANSPARENT)
        .child(
            amane::Row::new(row)
                .width(Parent)
                .height(Parent)
                .gap(material_space::SM)
                .align(Center)
                .justify(amane::SpaceBetween),
        );
    clickable_row(row, on_select)
}

fn bluetooth_device_row(
    device: &BluetoothDevice,
    detail: &str,
    feedback: Feedback,
    theme: ThemeColors,
) -> Rectangle {
    const DEVICE_ICON_SIZE: f32 = 18.0;
    let path = device.path().to_owned();
    let key = format!("bluetooth:{path}");
    let progress = interaction::selection(&key, device.connected());
    let icon = if device.connected() {
        material::icon::BLUETOOTH_CONNECTED
    } else {
        material::icon::BLUETOOTH
    };
    let title = label(
        device.name(),
        Color::blend(theme.text, theme.accent, progress),
        type_size::BODY_LARGE,
    );
    let battery = device
        .battery()
        .filter(|&percent| percent <= 100)
        .map(|percent| {
            let color = if percent <= 10 {
                theme.error
            } else {
                theme.muted
            };
            amane::Row::new(vec![
                Box::new(
                    material::icon(
                        material::vertical_battery_level_icon(percent),
                        component::ICON_COMPACT,
                        color,
                    )
                    .tight(),
                ),
                Box::new(label(format!("{percent}%"), color, type_size::LABEL_LARGE)),
            ])
            .gap(material_space::XS)
            .align(Center)
        });
    let mut available_title_width = POPOUT_WIDTH
        - 2.0 * (material_space::LG + material_space::SM)
        - DEVICE_ICON_SIZE
        - component::ICON;
    if let Some(Size::Fixed(width)) = battery.as_ref().map(Widget::width) {
        available_title_width -= width + material_space::SM;
    }
    let title = match title.width() {
        Size::Fixed(width) if width <= available_title_width => title,
        _ => title.elide(),
    };
    let mut title_row: Vec<Box<dyn Widget>> = vec![Box::new(title)];
    if let Some(battery) = battery {
        title_row.push(Box::new(battery));
    }
    let connect = move || connections::toggle_bluetooth(&path);
    let indicator = connection_indicator(
        feedback,
        material::icon::ADD,
        material::icon::LINK,
        progress,
        theme,
    );
    let button = control_action(indicator, component::ICON, key, theme, connect.clone());
    let row = Rectangle::new()
        .width(Parent)
        .height(material::component::LIST_ITEM_COMPACT)
        .fill(Color::TRANSPARENT)
        .child(
            amane::Row::new(vec![
                Box::new(
                    Rectangle::new()
                        .width(DEVICE_ICON_SIZE)
                        .height(DEVICE_ICON_SIZE)
                        .align_child(Center, Center)
                        .child(material::icon(icon, DEVICE_ICON_SIZE, theme.muted)),
                ),
                Box::new(
                    Column::new(vec![
                        Box::new(
                            amane::Row::new(title_row)
                                .width(Parent)
                                .gap(material_space::SM)
                                .align(Center),
                        ),
                        Box::new(label(detail, theme.muted, type_size::LABEL_MEDIUM)),
                    ])
                    .width(Parent)
                    .height(Parent)
                    .gap(material_space::XS)
                    .align(amane::Start)
                    .justify(Center),
                ),
                Box::new(button),
            ])
            .width(Parent)
            .height(Parent)
            .gap(material_space::SM)
            .align(Center)
            .justify(amane::SpaceBetween),
        );
    clickable_row(row, connect)
}

fn clickable_row(row: Rectangle, activate: impl Fn() + 'static) -> Rectangle {
    row.on_click(move |button| {
        if button == amane::Button::Left {
            activate();
        }
    })
}

fn control_action(
    content: Rectangle,
    height: f32,
    key: String,
    theme: ThemeColors,
    activate: impl Fn() + 'static,
) -> Rectangle {
    Rectangle::new()
        .width(content.width())
        .height(height)
        .child(interaction::action(
            content,
            height,
            key,
            StateLayer {
                color: theme.text,
                radius: material_shape::FULL.into(),
            },
            activate,
        ))
}

fn connection_indicator(
    feedback: Feedback,
    off: &'static str,
    on: &'static str,
    progress: f32,
    theme: ThemeColors,
) -> Rectangle {
    let size = component::ICON;
    let slot = Rectangle::new()
        .width(size)
        .height(size)
        .align_child(Center, Center);
    match feedback {
        Feedback::Connecting | Feedback::Disconnecting => slot.child(
            crate::material_shapes::compact_loading_indicator(theme.accent),
        ),
        Feedback::Unconfirmed => slot.child(material::icon(
            material::icon::REFRESH,
            component::ICON_COMPACT,
            theme.error,
        )),
        Feedback::Idle => slot.child(selection_icons(off, on, progress, theme)),
    }
}

fn selection_icons(
    off: &'static str,
    on: &'static str,
    progress: f32,
    theme: ThemeColors,
) -> Stack {
    let size = material::component::ICON_COMPACT;
    let layer = |glyph, color, opacity| {
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .opacity(opacity)
            .align_child(Center, Center)
            .child(material::icon(glyph, size, color))
    };
    Stack::new(vec![
        Box::new(layer(off, theme.muted, 1.0 - progress)),
        Box::new(layer(on, theme.accent, progress)),
    ])
    .width(size)
    .height(size)
}

fn toggle_row(
    key: &'static str,
    title: &str,
    enabled: bool,
    theme: ThemeColors,
    on_toggle: impl Fn(bool) + Clone + 'static,
) -> Rectangle {
    let actual = if enabled { 1.0 } else { 0.0 };
    let progress = control_motion_value(key, actual).clamp(0.0, 1.0);
    let position = control_motion_position(key, actual).clamp(0.0, 1.0);
    let width = material::component::SWITCH_TRACK_WIDTH;
    let height = material::component::SWITCH_TRACK_HEIGHT;
    let off_thumb = material::component::SWITCH_OFF_THUMB;
    let on_thumb = material::component::SWITCH_THUMB;
    let thumb = f32::blend(off_thumb, on_thumb, position);
    let handle_x = f32::blend(height * 0.5, width - height * 0.5, position);
    let track = Rectangle::new().width(width).height(height).child(
        Stack::new(vec![
            Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(Parent)
                    .radius(material_shape::FULL)
                    .fill(theme.workspace_group_surface)
                    .border(material::component::SWITCH_OUTLINE, theme.outline),
            ),
            Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(Parent)
                    .radius(material_shape::FULL)
                    .fill(theme.accent)
                    .opacity(progress),
            ),
            Box::new(
                Rectangle::new()
                    .width(thumb)
                    .height(thumb)
                    .radius(material_shape::FULL)
                    .fill(Color::blend(theme.outline, theme.on_accent, progress))
                    .translate(handle_x - thumb * 0.5, (height - thumb) * 0.5)
                    .align_child(Center, Center)
                    .child(
                        Rectangle::new()
                            .width(Parent)
                            .height(Parent)
                            .opacity(progress)
                            .align_child(Center, Center)
                            .child(material::icon(
                                material::icon::CHECK,
                                material::component::SWITCH_ICON,
                                theme.accent,
                            )),
                    ),
            ),
        ])
        .width(Parent)
        .height(Parent),
    );
    let toggle = move || on_toggle(flip_control_value(key, actual));
    let track = control_action(track, height, key.to_owned(), theme, toggle.clone());
    let row = Rectangle::new()
        .width(Parent)
        .height(material::component::BUTTON_HEIGHT)
        .fill(Color::TRANSPARENT)
        .align_child(amane::Start, Center)
        .child(
            amane::Row::new(vec![
                Box::new(label(title, theme.text, type_size::BODY_LARGE)),
                Box::new(track),
            ])
            .width(Parent)
            .height(Parent)
            .align(Center)
            .justify(amane::SpaceBetween),
        );
    clickable_row(row, toggle)
}

fn card_content(children: Vec<Box<dyn Widget>>, _theme: ThemeColors) -> Rectangle {
    card_content_with_justify(children, amane::Start.into())
}

fn card_content_with_justify(
    children: Vec<Box<dyn Widget>>,
    justification: amane::Justify,
) -> Rectangle {
    Rectangle::new()
        .width(Parent)
        .height(Parent)
        .padding(material_space::LG)
        .child(
            Column::new(children)
                .width(Parent)
                .height(Parent)
                .gap(material_space::SM)
                .align(amane::Start)
                .justify(justification),
        )
}
