use std::collections::HashMap;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use amane::{
    Animation, Audio, Blend, Bluetooth, Center, Color, Column, Easing, Network, Parent, Rectangle,
    Service, Stack, Text, TextInput, Widget, request_frame,
};

use crate::material::component;
use crate::material::interaction::{self, StateLayer};
use crate::material::{self, shape as material_shape, space as material_space};
use crate::motion::{Motion, PanelId, Spring, SpringConfig};
use crate::rail_battery::RailBattery;
use crate::theme::ThemeColors;

const POPOUT_WIDTH: f32 = 320.0;
const WIFI_PASSWORD_ID: &str = "rail-wifi-password";
const BLUETOOTH_DEVICE_LIMIT: usize = 7;
const BLUETOOTH_OFF_HEIGHT: f32 = 196.0;
const CONTENT_FADE_DURATION: Duration = material::motion::EFFECTS_DEFAULT;
const STATUS_TRIGGER_LEAVE_GRACE: Duration = Duration::from_millis(350);
const SECTION_RESIZE: SpringConfig = SpringConfig {
    damping: 23.5,
    ..SpringConfig::panel_resize()
};
const SLIDER_WIDTH: f32 = POPOUT_WIDTH - 2.0 * material_space::LG;
const SLIDER_TRAVEL: f32 = SLIDER_WIDTH - component::SLIDER_HANDLE_WIDTH;
const VOLUME_CONTROL: &str = "output-volume";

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
static STATUS_TRIGGER_HOVERED: AtomicBool = AtomicBool::new(false);
static AUDIO_DEVICES: OnceLock<Mutex<AudioDevices>> = OnceLock::new();
static AUDIO_DEVICES_WORKER: AtomicBool = AtomicBool::new(false);
static CONTROL_MOTIONS: OnceLock<Mutex<HashMap<&'static str, ControlMotion>>> = OnceLock::new();
static CONTROL_SPRINGS: OnceLock<Mutex<HashMap<&'static str, Spring>>> = OnceLock::new();

struct ControlMotion {
    animation: Animation<f32>,
    target: f32,
    pending_since: Option<Instant>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct AudioDevice {
    name: String,
    description: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct AudioDevices {
    outputs: Vec<AudioDevice>,
    inputs: Vec<AudioDevice>,
    default_output: String,
    default_input: String,
}

fn audio_devices() -> AudioDevices {
    if !AUDIO_DEVICES_WORKER.swap(true, Ordering::AcqRel) {
        thread::spawn(|| {
            loop {
                let popup_visible = Motion::progress(PanelId::QuickSettings) > 0.001;
                if active_section() != StatusSection::Audio
                    || (!STATUS_TRIGGER_HOVERED.load(Ordering::Relaxed) && !popup_visible)
                {
                    thread::sleep(Duration::from_millis(500));
                    continue;
                }
                let next = read_audio_devices();
                let devices = AUDIO_DEVICES.get_or_init(|| Mutex::new(AudioDevices::default()));
                let changed = {
                    let mut current = devices.lock().unwrap_or_else(|error| error.into_inner());
                    if *current == next {
                        false
                    } else {
                        *current = next;
                        true
                    }
                };
                if changed {
                    request_frame();
                }
                thread::sleep(Duration::from_secs(2));
            }
        });
    }

    AUDIO_DEVICES
        .get_or_init(|| Mutex::new(AudioDevices::default()))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

fn read_audio_devices() -> AudioDevices {
    fn list(kind: &str) -> Vec<AudioDevice> {
        let Ok(output) = Command::new("pactl")
            .args(["-f", "json", "list", kind])
            .output()
        else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        serde_json::from_slice::<serde_json::Value>(&output.stdout)
            .ok()
            .and_then(|value| value.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|device| {
                let name = device.get("name")?.as_str()?.to_owned();
                if kind == "sources" && name.ends_with(".monitor") {
                    return None;
                }
                let description = device
                    .get("description")
                    .and_then(serde_json::Value::as_str)
                    .filter(|value| !value.is_empty())
                    .unwrap_or(&name)
                    .to_owned();
                Some(AudioDevice { name, description })
            })
            .collect()
    }

    fn default(kind: &str) -> String {
        Command::new("pactl")
            .arg(format!("get-default-{kind}"))
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .unwrap_or_default()
    }

    AudioDevices {
        outputs: list("sinks"),
        inputs: list("sources"),
        default_output: default("sink"),
        default_input: default("source"),
    }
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

pub fn clear_wifi_focus() {
    TextInput::clear_focus(WIFI_PASSWORD_ID);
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

    motion.animation.value()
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
    let spring = springs
        .entry(key)
        .or_insert_with(|| Spring::new(actual, SpringConfig::component()));
    if (requested - spring.target()).abs() > 0.005 {
        spring.set_target_with_config(requested, SpringConfig::component());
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
    let spring = springs
        .entry(key)
        .or_insert_with(|| Spring::new(actual, SpringConfig::component()));
    spring.set_target_with_config(target, SpringConfig::component());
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
    widget.on_hover(move |inside| {
        if inside && !crate::right_panels::power_is_open() {
            STATUS_TRIGGER_HOVERED.store(true, Ordering::Relaxed);
            open_section(section);
        } else {
            STATUS_TRIGGER_HOVERED.store(false, Ordering::Relaxed);
            Motion::schedule_close(PanelId::QuickSettings, STATUS_TRIGGER_LEAVE_GRACE);
        }
    })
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
    pub progress: f32,
    /// Extra shader uniforms: bounds, shape parameters and deformation matrix.
    pub shader_values: [[f32; 4]; 3],
}

pub fn status_popout(
    theme: ThemeColors,
    width: f32,
    height: f32,
    bottom_frame: f32,
) -> StatusPopout {
    let motion = Motion::sample(PanelId::QuickSettings, (182.0, 0.0));
    if motion.progress <= 0.001 && !motion.is_open {
        return StatusPopout {
            widget: Rectangle::new().width(width).height(height),
            progress: 0.0,
            shader_values: [[0.0; 4]; 3],
        };
    }

    let network = Network::read();
    let bluetooth = Bluetooth::read();
    let battery = RailBattery::snapshot();
    let audio = Audio::read();
    let audio_devices = if active_section() == StatusSection::Audio
        || AUDIO_DEVICES_WORKER.load(Ordering::Acquire)
    {
        audio_devices()
    } else {
        AudioDevices::default()
    };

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

        let fade = smoothstep(
            (state.changed_at.elapsed().as_secs_f32() / CONTENT_FADE_DURATION.as_secs_f32())
                .clamp(0.0, 1.0),
        );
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
    let content_opacity = smoothstep((motion.progress - 0.45) / 0.55);
    let panel = Rectangle::new()
        .width(POPOUT_WIDTH)
        .height(panel_height.max(1.0))
        .fill(Color::TRANSPARENT)
        .align_child(Center, Center)
        .child(content)
        .opacity(content_opacity);

    let progress = motion.progress.clamp(0.0, 1.0);
    let visible_width = 40.0 + (POPOUT_WIDTH - 40.0) * progress;
    let visible_height = panel_height.max(1.0);
    let surface_x = 52.0 - 52.0 * (1.0 - progress);
    let surface_y = (height - visible_height - bottom_frame).max(16.0);
    let shader_values = [
        [surface_x, surface_y, visible_width, visible_height],
        [material_shape::PANEL, progress, 24.0, 0.0],
        [
            motion.deformation.sx,
            motion.deformation.kx,
            motion.deformation.ky,
            motion.deformation.sy,
        ],
    ];

    let panel_viewport = Rectangle::new()
        .width(visible_width)
        .height(visible_height)
        .clip()
        .child(panel)
        .transform_matrix(motion.deformation)
        .translate(surface_x, surface_y);
    let panel_viewport = if motion.progress <= 0.001 || crate::right_panels::power_is_open() {
        panel_viewport
    } else {
        Motion::panel_hover_with_exit(PanelId::QuickSettings, panel_viewport, || {
            // The expanding panel can move its hit bounds away from a pointer
            // that is still on the rail icon. Keep it open until both regions
            // have actually been left.
            if STATUS_TRIGGER_HOVERED.load(Ordering::Relaxed) {
                Motion::open(PanelId::QuickSettings);
            } else {
                interaction::clear_hover();
            }
        })
    };
    let viewport = Rectangle::new()
        .width(width)
        .height(height)
        .child(panel_viewport);

    StatusPopout {
        widget: viewport,
        progress: motion.progress,
        shader_values,
    }
}

fn smoothstep(value: f32) -> f32 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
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
            let empty_height = empty_message as f32 * 16.0;
            let password_height = password_prompt as f32 * 44.0;
            (32.0
                + 22.0
                + 42.0
                + 14.0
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
            let devices = audio.outputs.len().min(4) + audio.inputs.len().min(4);
            (270.0 + devices as f32 * material::component::LIST_ITEM_COMPACT).clamp(300.0, 600.0)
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
    let battery_state = amane::Battery::read();
    let battery_detail = if battery.charging {
        "Carregando".to_owned()
    } else if battery_state.full() || battery.percent == 100 {
        "Carga completa!".to_owned()
    } else {
        "Em uso".to_owned()
    };
    let mut children: Vec<Box<dyn Widget>> = vec![Box::new(label(
        format!("Restante: {}%", battery.percent),
        theme.text,
        18.0,
    ))];
    children.push(Box::new(label(
        battery_detail,
        theme.text,
        material::type_size::TITLE_MEDIUM,
    )));
    children.push(Box::new(profile_picker(
        theme,
        !battery.plugged_in && !battery.charging,
    )));
    card_content(children, theme)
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
    let battery = RailBattery::snapshot();
    if battery.plugged_in || battery.charging {
        return;
    }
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

fn profile_picker(theme: ThemeColors, selectable: bool) -> Rectangle {
    const SIZE: f32 = material::component::BUTTON_HEIGHT;
    const WIDTH: f32 = (POPOUT_WIDTH - 2.0 * (material_space::LG + material_space::XS)) / 3.0;
    let profile = PowerProfile::read();
    let selected = profile.pending.or(profile.selected);
    let selectable = selectable && selected.is_some();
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
    children.push(Box::new(toggle_row(
        "wifi-enabled",
        "Ativado",
        wifi_enabled,
        theme,
        Network::set_wifi,
    )));
    children.push(Box::new(label(
        format!("{} rede(s) disponível(is)", network.access_points().len()),
        theme.muted,
        12.0,
    )));
    if network.access_points().is_empty() && wifi_enabled {
        children.push(Box::new(label(
            "Nenhuma rede encontrada. Atualize a busca.",
            theme.muted,
            13.0,
        )));
    }
    for point in network.access_points().iter().take(8) {
        let ssid = point.ssid().to_owned();
        let saved = point.saved();
        let secured = point.secured();
        let connected = point.active();
        let selected_ssid = ssid.clone();
        children.push(Box::new(wifi_network_row(
            &ssid,
            point.strength(),
            secured,
            connected,
            theme,
            move || {
                if saved || !secured {
                    Network::connect(&selected_ssid, None);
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
            .size(material::type_size::BODY_MEDIUM)
            .color(theme.text)
            .placeholder("Digite a senha e pressione Enter")
            .password()
            .on_submit(|password| {
                let ssid = WIFI_SELECTION
                    .get_or_init(|| Mutex::new(String::new()))
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clone();
                if !ssid.is_empty() {
                    Network::connect(&ssid, Some(&password));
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
    children.push(Box::new(interaction::filled_button(
        "wifi-scan",
        "Buscar redes",
        material::icon::SEARCH,
        theme,
        Network::scan,
    )));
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
        material::type_size::BODY_SMALL,
    )));
    for device in devices
        .iter()
        .take(if powered { BLUETOOTH_DEVICE_LIMIT } else { 0 })
    {
        let path = device.path().to_owned();
        let connected = device.connected();
        let paired = device.paired();
        let name = device.name().to_owned();
        let description = if connected {
            "Conectado"
        } else if paired {
            "Emparelhado"
        } else {
            "Disponível"
        };
        children.push(Box::new(device_row(
            format!("bluetooth:{path}"),
            material::icon::BLUETOOTH,
            &name,
            description,
            connected,
            theme,
            move || {
                if connected {
                    Bluetooth::disconnect(&path);
                } else if paired {
                    Bluetooth::connect(&path);
                } else {
                    Bluetooth::pair(&path);
                }
            },
        )));
    }
    children.push(Box::new(interaction::filled_button(
        "bluetooth-settings",
        "Abrir configurações",
        material::icon::SETTINGS,
        theme,
        || {
            let _ = Command::new("blueman-manager").spawn();
        },
    )));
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
    }
    for device in devices.outputs.iter().take(4) {
        let selected = device.name == devices.default_output;
        let name = device.name.clone();
        children.push(Box::new(audio_device_row(
            format!("sink:{}", device.name),
            &device.description,
            selected,
            theme,
            move || set_audio_device("sink", &name),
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
    }
    for device in devices.inputs.iter().take(4) {
        let selected = device.name == devices.default_input;
        let name = device.name.clone();
        children.push(Box::new(audio_device_row(
            format!("source:{}", device.name),
            &device.description,
            selected,
            theme,
            move || set_audio_device("source", &name),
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
    children.push(Box::new(interaction::filled_button(
        "audio-settings",
        "Abrir configurações",
        material::icon::SETTINGS,
        theme,
        || {
            let _ = Command::new("pavucontrol").spawn();
        },
    )));
    card_content(children, theme)
}

fn set_audio_device(kind: &'static str, name: &str) {
    let device = name.to_owned();
    thread::spawn(move || {
        let succeeded = Command::new("pactl")
            .arg(format!("set-default-{kind}"))
            .arg(&device)
            .status()
            .is_ok_and(|status| status.success());
        if succeeded {
            if let Some(devices) = AUDIO_DEVICES.get() {
                let mut devices = devices.lock().unwrap_or_else(|error| error.into_inner());
                if kind == "sink" {
                    devices.default_output = device;
                } else {
                    devices.default_input = device;
                }
            }
            request_frame();
        }
    });
}

fn audio_device_row(
    key: String,
    title: &str,
    selected: bool,
    theme: ThemeColors,
    on_select: impl Fn() + 'static,
) -> Rectangle {
    let selection = interaction::selection(&key, selected);
    let radio = Stack::new(vec![
        Box::new(material::icon(
            material::icon::RADIO_UNCHECKED,
            22.0,
            theme.muted,
        )),
        Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .opacity(selection)
                .align_child(Center, Center)
                .child(material::icon(
                    material::icon::RADIO_CHECKED,
                    22.0,
                    theme.accent,
                )),
        ),
    ])
    .width(22.0)
    .height(22.0);
    let row = Rectangle::new()
        .width(Parent)
        .height(material::component::LIST_ITEM_COMPACT)
        .fill(Color::TRANSPARENT)
        .child(
            amane::Row::new(vec![
                Box::new(radio),
                Box::new(
                    Text::new(title.to_owned())
                        .size(material::type_size::BODY_MEDIUM)
                        .color(Color::blend(theme.text, theme.accent, selection))
                        .elide(),
                ),
            ])
            .width(Parent)
            .height(Parent)
            .gap(material_space::SM)
            .align(Center)
            .justify(amane::Start),
        );
    interaction::action(
        row,
        material::component::LIST_ITEM_COMPACT,
        key,
        row_layer(theme),
        on_select,
    )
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
        .opacity(if inactive_width > outer { 1.0 } else { 0.0 })
        .translate(
            SLIDER_WIDTH - outer,
            (component::SLIDER_CONTROL_HEIGHT - component::SLIDER_STOP_SIZE) * 0.5,
        );
    let handle = Rectangle::new()
        .width(component::SLIDER_HANDLE_WIDTH)
        .height(component::SLIDER_MEDIUM_HANDLE_HEIGHT)
        .radius(material_shape::FULL)
        .fill(Color::blend(
            theme.accent,
            theme.on_accent,
            interaction::opacity(VOLUME_CONTROL),
        ))
        .translate(handle_left, handle_y);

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
        .on_hover(|inside| interaction::hover(VOLUME_CONTROL, inside))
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
    theme: ThemeColors,
    on_select: impl Fn() + 'static,
) -> Rectangle {
    let key = format!("wifi:{ssid}");
    let progress = interaction::selection(&key, connected);
    let foreground = Color::blend(theme.text, theme.accent, progress);
    let mut row: Vec<Box<dyn Widget>> = vec![Box::new(crate::material::icon(
        material::icon::SIGNAL_WIFI,
        20.0,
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
        Text::new(ssid.to_owned())
            .size(material::type_size::BODY_MEDIUM)
            .color(foreground)
            .elide(),
    ));
    row.push(Box::new(selection_icons(
        material::icon::LINK,
        material::icon::CHECK,
        progress,
        theme,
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
    interaction::action(
        row,
        material::component::LIST_ITEM_COMPACT,
        key,
        row_layer(theme),
        on_select,
    )
}

fn device_row(
    key: String,
    icon: &'static str,
    title: &str,
    detail: &str,
    connected: bool,
    theme: ThemeColors,
    on_select: impl Fn() + 'static,
) -> Rectangle {
    let progress = interaction::selection(&key, connected);
    let row = Rectangle::new()
        .width(Parent)
        .height(material::component::LIST_ITEM_COMPACT)
        .fill(Color::TRANSPARENT)
        .child(
            amane::Row::new(vec![
                Box::new(crate::material::icon(icon, 18.0, theme.muted)),
                Box::new(
                    Column::new(vec![
                        Box::new(
                            Text::new(title.to_owned())
                                .size(material::type_size::BODY_MEDIUM)
                                .color(Color::blend(theme.text, theme.accent, progress))
                                .elide(),
                        ),
                        Box::new(
                            Text::new(detail.to_owned())
                                .size(material::type_size::LABEL_SMALL)
                                .color(theme.muted),
                        ),
                    ])
                    .width(Parent)
                    .height(Parent)
                    .gap(material_space::XS)
                    .align(amane::Start)
                    .justify(Center),
                ),
                Box::new(selection_icons(
                    material::icon::ADD,
                    material::icon::LINK,
                    progress,
                    theme,
                )),
            ])
            .width(Parent)
            .height(Parent)
            .gap(material_space::SM)
            .align(Center)
            .justify(amane::SpaceBetween),
        );
    interaction::action(
        row,
        material::component::LIST_ITEM_COMPACT,
        key,
        row_layer(theme),
        on_select,
    )
}

fn row_layer(theme: ThemeColors) -> StateLayer {
    StateLayer {
        color: theme.text,
        radius: material_shape::SMALL.into(),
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
    on_toggle: impl Fn(bool) + 'static,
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
    let row = Rectangle::new()
        .width(Parent)
        .height(material::component::BUTTON_HEIGHT)
        .fill(Color::TRANSPARENT)
        .align_child(amane::Start, Center)
        .child(
            amane::Row::new(vec![
                Box::new(
                    Text::new(title.to_owned())
                        .size(material::type_size::BODY_MEDIUM)
                        .color(theme.text),
                ),
                Box::new(track),
            ])
            .width(Parent)
            .height(Parent)
            .align(Center)
            .justify(amane::SpaceBetween),
        );
    interaction::action(
        row,
        material::component::BUTTON_HEIGHT,
        key.to_owned(),
        row_layer(theme),
        move || {
            on_toggle(flip_control_value(key, actual));
        },
    )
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

fn label(title: impl Into<String>, color: Color, size: f32) -> Text {
    Text::new(title).size(size).color(color)
}
