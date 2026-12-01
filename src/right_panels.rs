use std::collections::HashMap;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use amane::{
    Animation, Audio, Blend, Center, Color, Column, InputArea, Key, Monitor, Padding, Parent,
    Pointer, Rectangle, Service, Stack, Start, Text, Widget, request_frame,
};

use crate::material::{self, component, icon, interaction, shape, space, type_size};
use crate::motion::{Motion, PanelId};
use crate::theme::ThemeColors;

const POWER_BUTTON_SIZE: f32 = 56.0;
const POWER_WIDTH: f32 = POWER_BUTTON_SIZE + space::LG + space::XS;
const POWER_HEIGHT: f32 = 2.0 * space::LG
    + POWER_ACTIONS.len() as f32 * POWER_BUTTON_SIZE
    + (POWER_ACTIONS.len() - 1) as f32 * space::MD;

const POWER_ACTIONS: [PowerAction; 4] = [
    PowerAction {
        key: "logout",
        glyph: icon::LOGOUT,
        method: None,
    },
    PowerAction {
        key: "shutdown",
        glyph: icon::POWER_SETTINGS,
        method: Some("PowerOff"),
    },
    PowerAction {
        key: "hibernate",
        glyph: icon::BEDTIME,
        method: Some("Hibernate"),
    },
    PowerAction {
        key: "reboot",
        glyph: icon::RESTART,
        method: Some("Reboot"),
    },
];
static POWER_FOCUS: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy)]
struct PowerAction {
    key: &'static str,
    glyph: &'static str,
    method: Option<&'static str>,
}

impl PowerAction {
    fn run(self) {
        if !power_is_open() {
            return;
        }
        close_power();
        thread::spawn(move || {
            let result = if let Some(method) = self.method {
                Command::new("busctl")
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
                    .status()
            } else {
                let result = Command::new("timeout")
                    .args(["30s", "hyprshutdown"])
                    .status();
                if result
                    .as_ref()
                    .is_ok_and(|status| status.code() == Some(127))
                {
                    Command::new("timeout")
                        .args(["5s", "hyprctl", "dispatch", "hl.dsp.exit()"])
                        .status()
                } else {
                    result
                }
            };
            if !result.is_ok_and(|status| status.success()) {
                eprintln!("V-Shell: ação de energia indisponível: {}", self.key);
            }
        });
    }
}
const SLIDER_WIDTH: f32 = 36.0;
const SLIDER_HEIGHT: f32 = 112.0;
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

struct SliderState {
    target: u8,
    pending_until: Option<Instant>,
    position: Animation<f32>,
    percentage: Animation<f32>,
    show_until: Instant,
    glyph: &'static str,
    previous_glyph: &'static str,
    glyph_slide: Animation<f32>,
}

impl SliderState {
    fn new(value: u8, glyph: &'static str, now: Instant) -> Self {
        Self {
            target: value,
            pending_until: None,
            position: Animation::new(value.into()).duration(material::motion::SPATIAL_FAST),
            percentage: Animation::new(0.0).duration(material::motion::EFFECTS_SHORT),
            show_until: now,
            glyph,
            previous_glyph: glyph,
            glyph_slide: Animation::new(1.0).duration(material::motion::EFFECTS_SHORT),
        }
    }

    fn sync(&mut self, actual: u8, now: Instant) -> bool {
        if let Some(deadline) = self.pending_until {
            if self.target == actual {
                self.pending_until = None;
                return false;
            }
            if now < deadline {
                request_frame();
                return false;
            }
            self.pending_until = None;
        }
        self.retarget(actual, now)
    }

    fn retarget(&mut self, target: u8, now: Instant) -> bool {
        if target == self.target {
            return false;
        }
        self.target = target;
        self.position.to(target.into());
        self.show_until = now + Duration::from_millis(500);
        true
    }

    fn set_glyph(&mut self, glyph: &'static str) {
        if self.glyph != glyph {
            self.previous_glyph = self.glyph;
            self.glyph = glyph;
            self.glyph_slide = Animation::new(0.0).duration(material::motion::EFFECTS_SHORT);
            self.glyph_slide.to(1.0);
        }
    }

    fn sample(&mut self, now: Instant) -> SliderView {
        let show = now < self.show_until;
        self.percentage.to(if show { 1.0 } else { 0.0 });
        if show {
            request_frame();
        }
        SliderView {
            value: self.target,
            position: self.position.value(),
            percentage: self.percentage.value(),
            glyph: self.glyph,
            previous_glyph: self.previous_glyph,
            glyph_slide: self.glyph_slide.value(),
        }
    }
}

struct SliderView {
    value: u8,
    position: f32,
    percentage: f32,
    glyph: &'static str,
    previous_glyph: &'static str,
    glyph_slide: f32,
}

struct ControlState {
    muted: bool,
    brightness_available: bool,
    volume: SliderState,
    brightness: SliderState,
    hide_at: Instant,
    hovered: bool,
    reveal: Animation<f32>,
}

impl ControlState {
    fn new(levels: Levels, now: Instant) -> Self {
        let brightness = levels.brightness.unwrap_or_default();
        Self {
            muted: levels.muted,
            brightness_available: levels.brightness.is_some(),
            volume: SliderState::new(levels.volume, volume_icon(levels.volume, levels.muted), now),
            brightness: SliderState::new(brightness, brightness_icon(brightness), now),
            hide_at: now,
            hovered: false,
            reveal: Animation::new(0.0).duration(material::motion::SPATIAL_DEFAULT),
        }
    }

    fn update(&mut self, levels: Levels, now: Instant, power_visible: bool) {
        if self.volume.sync(levels.volume, now) || self.muted != levels.muted {
            self.hide_at = now + HIDE_DELAY;
        }
        self.muted = levels.muted;
        self.volume
            .set_glyph(volume_icon(self.volume.target, self.muted));

        if let Some(level) = levels.brightness {
            if self.brightness.sync(level, now) && self.brightness_available {
                self.hide_at = now + HIDE_DELAY;
            }
            self.brightness
                .set_glyph(brightness_icon(self.brightness.target));
        }
        self.brightness_available = levels.brightness.is_some();

        let visible = !power_visible && (self.hovered || now < self.hide_at);
        self.reveal.to(if visible { 1.0 } else { 0.0 });
        if visible && !self.hovered {
            request_frame();
        }
    }
}

fn volume_icon(value: u8, muted: bool) -> &'static str {
    match (muted, value) {
        (true, _) => icon::VOLUME_OFF,
        (_, 0) => icon::VOLUME_MUTE,
        (_, 1..=49) => icon::VOLUME_DOWN,
        _ => icon::VOLUME_UP,
    }
}

fn brightness_icon(value: u8) -> &'static str {
    let index = (usize::from(value.min(100)) * 6 + 50) / 100;
    icon::BRIGHTNESS_LEVELS[index]
}

#[derive(Clone, Copy)]
enum Controller {
    Volume,
    Brightness,
}

enum SliderInput {
    Set(u8),
    Step(i16),
}

fn adjust_slider(output: &str, controller: Controller, input: SliderInput) {
    let now = Instant::now();
    let controls = Controls::write();
    let mut states = controls.0.lock().unwrap_or_else(|error| error.into_inner());
    let Some(state) = states.get_mut(output) else {
        return;
    };
    let (slider, min) = match controller {
        Controller::Volume => (&mut state.volume, 0),
        Controller::Brightness if state.brightness_available => (&mut state.brightness, 1),
        Controller::Brightness => return,
    };
    let value = match input {
        SliderInput::Set(value) => value.max(min),
        SliderInput::Step(step) => {
            (i16::from(slider.target) + step).clamp(i16::from(min), 100) as u8
        }
    };
    if !slider.retarget(value, now) {
        return;
    }
    slider.pending_until = Some(now + Duration::from_secs(2));
    state.hide_at = now + HIDE_DELAY;
    drop(states);
    drop(controls);
    match controller {
        Controller::Volume => Audio::set_volume(value),
        Controller::Brightness => crate::monitor_brightness::set(output, value),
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

fn close_power() {
    Motion::close(PanelId::PowerMenu);
}

pub fn toggle_power() {
    if power_is_open() {
        close_power();
    } else {
        POWER_FOCUS.store(0, Ordering::Relaxed);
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

pub fn power_key(key: Key) {
    let focused = POWER_FOCUS.load(Ordering::Relaxed);
    let next = match key {
        Key::Escape => return close_power(),
        Key::Enter | Key::Space => return POWER_ACTIONS[focused].run(),
        Key::Up => (focused + POWER_ACTIONS.len() - 1) % POWER_ACTIONS.len(),
        Key::Down | Key::Tab => (focused + 1) % POWER_ACTIONS.len(),
        _ => return,
    };
    POWER_FOCUS.store(next, Ordering::Relaxed);
    request_frame();
}

pub fn power_panel(theme: ThemeColors, monitor: &Monitor) -> RightPanel {
    let progress = Motion::progress(PanelId::PowerMenu).max(0.0);
    let content = Rectangle::new().width(Parent).height(Parent);
    if progress <= 0.001 {
        return panel(monitor, POWER_WIDTH, POWER_HEIGHT, progress, content);
    }
    let focused = POWER_FOCUS.load(Ordering::Relaxed);
    let buttons = POWER_ACTIONS
        .into_iter()
        .enumerate()
        .map(|(index, action)| {
            let progress = interaction::selection(action.key, index == focused);
            let radius = f32::blend(shape::CARD, shape::PANEL, progress);
            let button = Rectangle::new()
                .width(Parent)
                .height(Parent)
                .radius(radius)
                .fill(Color::blend(
                    theme.workspace_group_surface,
                    theme.active_surface,
                    progress,
                ))
                .align_child(Center, Center)
                .child(material::icon(
                    action.glyph,
                    component::ICON_LARGE,
                    Color::blend(theme.text, theme.active_text, progress),
                ));
            Box::new(interaction::action(
                button,
                POWER_BUTTON_SIZE,
                action.key.to_owned(),
                interaction::StateLayer {
                    color: theme.text,
                    radius: radius.into(),
                },
                move || action.run(),
            )) as Box<dyn Widget>
        })
        .collect();

    let content = content
        .align_child(Start, Center)
        .padding(Padding {
            top: space::LG,
            right: space::XS,
            bottom: space::LG,
            left: space::LG,
        })
        .child(
            Column::new(buttons)
                .width(POWER_BUTTON_SIZE)
                .height(Parent)
                .gap(space::MD)
                .align(Center)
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
        let output = monitor.name.clone();
        controls.push(Box::new(filled_slider(
            theme,
            state.volume.sample(now),
            move |input| adjust_slider(&output, Controller::Volume, input),
        )));
        controls.push(Box::new(if state.brightness_available {
            let output = monitor.name.clone();
            filled_slider(theme, state.brightness.sample(now), move |input| {
                adjust_slider(&output, Controller::Brightness, input);
            })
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
    slider: SliderView,
    update: impl Fn(SliderInput) + Clone + 'static,
) -> Rectangle {
    let handle_y = SLIDER_TRAVEL * (1.0 - slider.position.clamp(0.0, 100.0) / 100.0);
    let drag = update.clone();
    let icon_opacity = 1.0 - slider.percentage;
    let indicator = |label: Text, y, opacity| {
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .align_child(Center, Center)
            .translate(0.0, y)
            .opacity(opacity)
            .child(label)
    };
    let icon = |glyph| material::icon(glyph, component::ICON_COMPACT, theme.bar_surface);
    let contents = Stack::new(vec![
        Box::new(indicator(
            icon(slider.previous_glyph),
            -space::SM * (slider.percentage + slider.glyph_slide),
            icon_opacity * (1.0 - slider.glyph_slide),
        )),
        Box::new(indicator(
            icon(slider.glyph),
            space::SM * (1.0 - slider.glyph_slide - slider.percentage),
            icon_opacity * slider.glyph_slide,
        )),
        Box::new(indicator(
            Text::new(format!("{} %", slider.value))
                .size(type_size::LABEL_SMALL)
                .color(theme.bar_surface),
            space::SM * (1.0 - slider.percentage),
            slider.percentage,
        )),
    ])
    .width(Parent)
    .height(Parent);

    Rectangle::new()
        .width(SLIDER_WIDTH)
        .height(SLIDER_HEIGHT)
        .radius(shape::FULL)
        .fill(theme.workspace_group_surface)
        .cursor(Pointer)
        .on_drag(move |point| {
            let fraction = (SLIDER_HEIGHT - point.y - SLIDER_WIDTH * 0.5) / SLIDER_TRAVEL;
            drag(SliderInput::Set(
                (fraction.clamp(0.0, 1.0) * 100.0).round() as u8
            ));
        })
        .on_scroll(move |scroll| {
            if scroll.y != 0.0 {
                let step = if scroll.y < 0.0 { 5 } else { -5 };
                update(SliderInput::Step(step));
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
                        .fill(Color::blend(theme.active_surface, theme.accent, 0.55)),
                ),
                Box::new(
                    Rectangle::new()
                        .width(Parent)
                        .height(SLIDER_WIDTH)
                        .translate(0.0, handle_y)
                        .radius(shape::FULL)
                        .fill(theme.text)
                        .clip()
                        .child(contents),
                ),
            ])
            .width(Parent)
            .height(Parent),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_keeps_requested_level_until_the_backend_replies() {
        let now = Instant::now();
        let mut slider = SliderState::new(45, volume_icon(45, false), now);
        assert!(slider.retarget(46, now));
        slider.pending_until = Some(now + Duration::from_secs(2));

        assert!(!slider.sync(45, now));
        assert_eq!(slider.target, 46);
        assert!(slider.pending_until.is_some());

        assert!(!slider.sync(46, now));
        assert_eq!(slider.target, 46);
        assert!(slider.pending_until.is_none());
    }

    #[test]
    fn slider_restores_the_device_level_when_the_request_times_out() {
        let now = Instant::now();
        let mut slider = SliderState::new(42, brightness_icon(42), now);
        slider.retarget(60, now);
        slider.pending_until = Some(now + Duration::from_secs(2));

        assert!(slider.sync(42, now + Duration::from_secs(2)));
        assert_eq!(slider.target, 42);
        assert!(slider.pending_until.is_none());
    }
}
