use std::collections::HashMap;
use std::process::Command;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use amane::{
    Animation, Audio, Center, Column, InputArea, Monitor, Parent, Pointer, Rectangle, Service,
    Stack, Start, Text, Widget, request_frame,
};

use crate::material::{self, component, icon, shape, space, type_size};
use crate::motion::{Motion, PanelId};
use crate::theme::ThemeColors;

const POWER_WIDTH: f32 = 248.0;
const POWER_HEIGHT: f32 = 200.0;
const SLIDER_WIDTH: f32 = 44.0;
const SLIDER_HEIGHT: f32 = 136.0;
const SLIDER_TRAVEL: f32 = SLIDER_HEIGHT - SLIDER_WIDTH;
const CONTROLS_WIDTH: f32 = SLIDER_WIDTH + 2.0 * space::LG;
const CONTROLS_HEIGHT: f32 = 2.0 * (SLIDER_HEIGHT + space::LG) + space::MD;
const HIDE_DELAY: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq)]
struct Levels {
    volume: u8,
    muted: bool,
    brightness: Option<u8>,
}

struct ControlState {
    levels: Levels,
    volume: Animation<f32>,
    brightness: Animation<f32>,
    last_change: [Option<Instant>; 2],
    hide_at: Instant,
    hovered: bool,
    reveal: Animation<f32>,
}

impl ControlState {
    fn new(levels: Levels, now: Instant) -> Self {
        Self {
            levels,
            volume: Animation::new(levels.volume.into()).duration(material::motion::EFFECTS_FAST),
            brightness: Animation::new(levels.brightness.unwrap_or_default().into())
                .duration(material::motion::EFFECTS_FAST),
            last_change: [None; 2],
            hide_at: now,
            hovered: false,
            reveal: Animation::new(0.0).duration(material::motion::SPATIAL_FAST),
        }
    }

    fn update(&mut self, levels: Levels, now: Instant, power_visible: bool) {
        if levels != self.levels {
            if levels.volume != self.levels.volume || levels.muted != self.levels.muted {
                self.last_change[0] = Some(now);
                self.volume.to(levels.volume.into());
                self.hide_at = now + HIDE_DELAY;
            }
            if let Some(level) = levels
                .brightness
                .filter(|_| levels.brightness != self.levels.brightness)
            {
                self.last_change[1] = Some(now);
                self.brightness.to(level.into());
                if self.levels.brightness.is_some() {
                    self.hide_at = now + HIDE_DELAY;
                }
            }
            self.levels = levels;
        }

        let visible = !power_visible && (self.hovered || now < self.hide_at);
        self.reveal.to(if visible { 1.0 } else { 0.0 });
        if visible && !self.hovered {
            request_frame();
        }
    }
}

#[derive(Default)]
struct Controls(Mutex<HashMap<String, ControlState>>);

impl Service for Controls {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

pub fn power_is_open() -> bool {
    Motion::is_open(PanelId::PowerMenu)
}

pub fn close_power() {
    Motion::close(PanelId::PowerMenu);
}

pub fn toggle_power() {
    if power_is_open() {
        close_power();
    } else {
        crate::launcher::LauncherState::close();
        crate::drawer::DrawerState::close();
        crate::status_popouts::clear_wifi_focus();
        Motion::open(PanelId::PowerMenu);
    }
}

pub struct RightPanel {
    pub widget: Rectangle,
    pub bounds: [f32; 4],
    pub progress: f32,
}

impl RightPanel {
    pub fn input_area(&self, monitor: &Monitor) -> Option<InputArea> {
        let [x, y, width, height] = self.bounds;
        let left = x.max(0.0).floor();
        let right = (x + width).min(monitor.width as f32).ceil();
        let top = y.max(0.0).floor();
        let bottom = (y + height).min(monitor.height as f32).ceil();
        (self.progress > 0.001 && left < right && top < bottom).then_some(InputArea {
            x: left as i32,
            y: top as i32,
            width: (right - left) as i32,
            height: (bottom - top) as i32,
        })
    }
}

fn panel(
    monitor: &Monitor,
    width: f32,
    height: f32,
    progress: f32,
    content: Rectangle,
) -> RightPanel {
    let x = monitor.width as f32 - width * progress;
    let y = (monitor.height as f32 - height) / 2.0;
    let widget = Rectangle::new()
        .width(monitor.width as f32)
        .height(monitor.height as f32);
    let widget = if progress > 0.001 {
        widget.child(
            Rectangle::new()
                .width(width)
                .height(height)
                .clip()
                .on_click(|_| {})
                .translate(x, y)
                .child(content),
        )
    } else {
        widget
    };
    RightPanel {
        widget,
        bounds: [x, y, width, height],
        progress,
    }
}

pub fn power_panel(theme: ThemeColors, monitor: &Monitor) -> RightPanel {
    let progress = Motion::progress(PanelId::PowerMenu).max(0.0);
    if progress <= 0.001 {
        return panel(
            monitor,
            POWER_WIDTH,
            POWER_HEIGHT,
            progress,
            Rectangle::new().width(Parent).height(Parent),
        );
    }
    let mut children: Vec<Box<dyn Widget>> = vec![Box::new(
        Text::new("Energia")
            .color(theme.text)
            .size(type_size::TITLE_LARGE),
    )];
    for (title, glyph, method) in [
        ("Suspender", icon::DARK_MODE, "Suspend"),
        ("Reiniciar", icon::RESTART, "Reboot"),
        ("Desligar", icon::POWER_SETTINGS, "PowerOff"),
    ] {
        children.push(Box::new(material::interaction::filled_button(
            method,
            title,
            glyph,
            theme,
            move || {
                if !power_is_open() {
                    return;
                }
                close_power();
                thread::spawn(move || {
                    let result = Command::new("busctl")
                        .args([
                            "--system",
                            "--timeout=30s",
                            "call",
                            "org.freedesktop.login1",
                            "/org/freedesktop/login1",
                            "org.freedesktop.login1.Manager",
                            method,
                            "b",
                            "true",
                        ])
                        .status();
                    if !result.is_ok_and(|status| status.success()) {
                        eprintln!("V-Shell: não foi possível executar a ação de energia: {title}");
                    }
                });
            },
        )));
    }
    let content = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .padding(space::LG)
        .child(
            Column::new(children)
                .width(Parent)
                .height(Parent)
                .gap(space::SM)
                .align(Start)
                .justify(Center),
        );
    panel(monitor, POWER_WIDTH, POWER_HEIGHT, progress, content)
}

pub fn controls_panel(theme: ThemeColors, monitor: &Monitor, power_visible: bool) -> RightPanel {
    let audio = Audio::read();
    let levels = Levels {
        volume: audio.volume().min(100),
        muted: audio.muted(),
        brightness: crate::monitor_brightness::level(&monitor.name),
    };
    drop(audio);
    let now = Instant::now();
    let state = Controls::read();
    let mut states = state.0.lock().unwrap_or_else(|error| error.into_inner());
    let state = states
        .entry(monitor.name.clone())
        .or_insert_with(|| ControlState::new(levels, now));
    state.update(levels, now, power_visible);
    let progress = if power_visible {
        0.0
    } else {
        state.reveal.value()
    };
    let mut controls: Vec<Box<dyn Widget>> = Vec::new();
    if progress > 0.001 {
        let volume_icon = if levels.muted || levels.volume == 0 {
            icon::VOLUME_OFF
        } else if levels.volume < 50 {
            icon::VOLUME_DOWN
        } else {
            icon::VOLUME_UP
        };
        let volume_moved = recent_change(state.last_change[0], now);
        controls.push(Box::new(filled_slider(
            theme,
            levels.volume,
            state.volume.value(),
            volume_icon,
            volume_moved,
            Audio::set_volume,
        )));
        controls.push(Box::new(if let Some(level) = levels.brightness {
            let glyph = match level {
                0..=32 => icon::BRIGHTNESS_LOW,
                33..=66 => icon::BRIGHTNESS_MEDIUM,
                _ => icon::BRIGHTNESS_HIGH,
            };
            let output = monitor.name.clone();
            filled_slider(
                theme,
                level,
                state.brightness.value(),
                glyph,
                recent_change(state.last_change[1], now),
                move |value| {
                    crate::monitor_brightness::set(&output, value);
                },
            )
        } else {
            Rectangle::new()
                .width(SLIDER_WIDTH)
                .height(SLIDER_HEIGHT)
                .radius(shape::FULL)
                .fill(theme.workspace_group_surface)
                .align_child(Center, Center)
                .opacity(0.45)
                .child(material::icon(
                    icon::BRIGHTNESS_MEDIUM,
                    component::ICON_COMPACT,
                    theme.muted,
                ))
        }));
    }
    let content = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .padding(space::LG)
        .child(
            Column::new(controls)
                .width(Parent)
                .height(Parent)
                .gap(space::MD)
                .align(Center)
                .justify(Center),
        );
    panel(monitor, CONTROLS_WIDTH, CONTROLS_HEIGHT, progress, content)
}

fn recent_change(changed: Option<Instant>, now: Instant) -> bool {
    let recent =
        changed.is_some_and(|value| now.duration_since(value) < Duration::from_millis(500));
    if recent {
        request_frame();
    }
    recent
}

pub fn controls_hover_area(
    monitor: &Monitor,
    edge_width: f32,
    panel: &RightPanel,
    blocked: bool,
) -> (Rectangle, InputArea) {
    let width = if !blocked && panel.progress > 0.001 {
        CONTROLS_WIDTH
    } else {
        edge_width
    };
    let left = (monitor.width as f32 - width).max(0.0);
    let top = panel.bounds[1].max(0.0);
    let height = (monitor.height as f32 - top).min(CONTROLS_HEIGHT);
    let output = monitor.name.clone();
    let widget = Rectangle::new()
        .width(width)
        .height(height)
        .translate(left, top)
        .on_hover(move |inside| {
            let controls = Controls::read();
            let mut states = controls.0.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(state) = states.get_mut(&output) {
                state.hovered = inside && !power_is_open();
                if state.hovered {
                    state.hide_at = Instant::now() + HIDE_DELAY;
                }
            }
            request_frame();
        });
    let input = InputArea {
        x: left.floor() as i32,
        y: top.floor() as i32,
        width: monitor.width as i32 - left.floor() as i32,
        height: height.ceil() as i32,
    };
    (widget, input)
}

fn filled_slider(
    theme: ThemeColors,
    value: u8,
    displayed: f32,
    glyph: &'static str,
    show_value: bool,
    update: impl Fn(u8) + Clone + 'static,
) -> Rectangle {
    let handle_y = SLIDER_TRAVEL * (1.0 - displayed.clamp(0.0, 100.0) / 100.0);
    let drag = update.clone();
    let indicator = if show_value {
        Text::new(format!("{value}%"))
            .size(type_size::LABEL_MEDIUM)
            .color(theme.on_accent)
    } else {
        material::icon(glyph, component::ICON, theme.on_accent)
    };
    Rectangle::new()
        .width(SLIDER_WIDTH)
        .height(SLIDER_HEIGHT)
        .radius(shape::FULL)
        .fill(theme.workspace_group_surface)
        .cursor(Pointer)
        .on_drag(move |point| {
            let fraction = (SLIDER_HEIGHT - point.y - SLIDER_WIDTH * 0.5) / SLIDER_TRAVEL;
            drag((fraction.clamp(0.0, 1.0) * 100.0).round() as u8);
        })
        .on_scroll(move |scroll| {
            if scroll.y != 0.0 {
                let step = if scroll.y > 0.0 { 5 } else { -5 };
                update((i16::from(value) + step).clamp(0, 100) as u8);
            }
        })
        .child(
            Stack::new(vec![
                Box::new(
                    Rectangle::new()
                        .width(Parent)
                        .height(SLIDER_HEIGHT - handle_y)
                        .translate(0.0, handle_y)
                        .radius(shape::FULL)
                        .fill(theme.active_surface),
                ),
                Box::new(
                    Rectangle::new()
                        .width(Parent)
                        .height(SLIDER_WIDTH)
                        .translate(0.0, handle_y)
                        .radius(shape::FULL)
                        .fill(theme.accent)
                        .align_child(Center, Center)
                        .child(indicator),
                ),
            ])
            .width(Parent)
            .height(Parent),
        )
}
