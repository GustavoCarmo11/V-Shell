use std::thread;
use std::time::{Duration, Instant};

use amane::{Bus, Center, Network, Parent, Rectangle, Row, Service, Text, Value, Widget};

use super::{StatusSection, active_section};
use crate::material::{self, component, interaction, shape, space, type_size};
use crate::motion::{Motion, PanelId};
use crate::theme::ThemeColors;

const MANAGER: &str = "org.freedesktop.NetworkManager";
const MANAGER_PATH: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const SCAN_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Default, Copy, Clone, PartialEq, Eq)]
enum Scan {
    #[default]
    Idle,
    Scanning,
    Done,
    Unconfirmed,
}

impl Service for Scan {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

fn scan() {
    if active_section() != StatusSection::Wifi
        || !Motion::is_open(PanelId::QuickSettings)
        || !Network::read().wifi_enabled()
    {
        return;
    }
    let mut state = Scan::write();
    if matches!(*state, Scan::Scanning | Scan::Done) {
        return;
    }
    *state = Scan::Scanning;
    drop(state);

    thread::spawn(|| {
        if wait_for_scan() {
            *Scan::write() = Scan::Done;
            thread::sleep(Duration::from_millis(1500));
            *Scan::write() = Scan::Idle;
        } else {
            *Scan::write() = Scan::Unconfirmed;
        }
    });
}

fn wait_for_scan() -> bool {
    let bus = Bus::system();
    let devices = bus.call(MANAGER, MANAGER_PATH, MANAGER, "GetDevices", &[]);
    let Some(path) = devices
        .list()
        .iter()
        .map(Value::text)
        .find(|path| bus.property(MANAGER, path, DEVICE, "DeviceType").number() == 2.0)
    else {
        return false;
    };
    let last_scan = || bus.property(MANAGER, path, WIRELESS, "LastScan");
    let baseline = last_scan();
    Network::scan();
    let Value::Number(baseline) = baseline else {
        return false;
    };
    let deadline = Instant::now() + SCAN_TIMEOUT;
    while Instant::now() < deadline && Network::read().wifi_enabled() {
        thread::sleep(Duration::from_millis(350));
        if matches!(last_scan(), Value::Number(timestamp) if timestamp > baseline) {
            return true;
        }
    }
    false
}

pub(super) fn button(theme: ThemeColors, wifi_enabled: bool) -> Rectangle {
    const TEXT_SIZE: f32 = type_size::LABEL_LARGE + type_size::POPOUT_INCREMENT;
    let status = *Scan::read();
    let (message, feedback): (&str, Box<dyn Widget>) = if !wifi_enabled {
        (
            "Wi-Fi desativado",
            Box::new(material::icon(
                material::icon::WIFI_OFF,
                component::ICON,
                theme.muted,
            )),
        )
    } else {
        match status {
            Scan::Idle => {
                return interaction::filled_button(
                    "wifi-scan",
                    "Buscar redes",
                    material::icon::SEARCH,
                    TEXT_SIZE,
                    theme,
                    scan,
                );
            }
            Scan::Unconfirmed => {
                return interaction::filled_button(
                    "wifi-scan",
                    "Busca sem resposta · Tentar de novo",
                    material::icon::REFRESH,
                    TEXT_SIZE,
                    theme,
                    scan,
                );
            }
            Scan::Done => (
                "Busca concluída",
                Box::new(material::icon(
                    material::icon::CHECK,
                    component::ICON,
                    theme.active_text,
                )),
            ),
            Scan::Scanning => (
                "Buscando redes…",
                Box::new(crate::material_shapes::compact_loading_indicator(
                    theme.active_text,
                )),
            ),
        }
    };
    Rectangle::new()
        .width(Parent)
        .height(component::BUTTON_HEIGHT)
        .radius(shape::FULL)
        .fill(if wifi_enabled {
            theme.active_surface
        } else {
            theme.button_surface
        })
        .align_child(Center, Center)
        .child(
            Row::new(vec![
                feedback,
                Box::new(
                    Text::new(message.to_owned())
                        .size(TEXT_SIZE)
                        .color(if wifi_enabled {
                            theme.active_text
                        } else {
                            theme.muted
                        }),
                ),
            ])
            .height(Parent)
            .align(Center)
            .gap(space::SM),
        )
}
