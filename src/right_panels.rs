use std::collections::HashMap;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use amane::{
    Animation, Audio, Blend, Center, Color, Column, Easing, InputArea, Key, Monitor, Padding,
    Parent, Pointer, Rectangle, Service, Stack, Text, Transform, Widget, request_frame,
};

use crate::material::{self, component, icon, interaction, shape, space, type_size};
use crate::motion::{Motion, PanelId, icon_gap_elapsed};
use crate::theme::ThemeColors;

const POWER_BUTTON_SIZE: f32 = 57.0;
const POWER_GAP: f32 = space::MD;
const POWER_PADDING: Padding = Padding {
    top: space::LG,
    right: space::LG,
    bottom: space::LG,
    left: space::XL,
};
const POWER_WIDTH: f32 = POWER_BUTTON_SIZE + POWER_PADDING.left + POWER_PADDING.right;
const POWER_HEIGHT: f32 = POWER_ACTIONS.len() as f32 * POWER_BUTTON_SIZE
    + POWER_ACTIONS.len().saturating_sub(1) as f32 * POWER_GAP
    + POWER_PADDING.top
    + POWER_PADDING.bottom;
const POWER_SCALE: f32 = 1.375;
const POWER_ICON_SIZE: f32 = component::ICON + space::XS;
const POWER_SELECTED_RADIUS: f32 = shape::LARGE + space::XS;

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
                logind_power(method, true)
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
                        .is_ok_and(|status| status.success())
                } else {
                    result.is_ok_and(|status| status.success())
                }
            };
            if !result {
                eprintln!("V-Shell: ação de energia indisponível: {}", self.key);
            }
        });
    }
}

pub(crate) fn logind_power(method: &'static str, interactive: bool) -> bool {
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
            if interactive { "true" } else { "false" },
        ])
        .status()
        .is_ok_and(|status| status.success())
}

const SLIDER_WIDTH: f32 = 30.0;
const SLIDER_HEIGHT: f32 = 150.0;
const SLIDER_TRAVEL: f32 = SLIDER_HEIGHT - SLIDER_WIDTH;
const CONTROLS_WIDTH: f32 = SLIDER_WIDTH + 2.0 * space::LG;
const CONTROLS_HEIGHT: f32 = 2.0 * (SLIDER_HEIGHT + space::LG) + space::MD;
const CONTROL_VALUE_HOLD: Duration = Duration::from_millis(1100);
const MEDIA_FEEDBACK_DURATION: Duration = Duration::from_millis(3300);
const CONTROLS_HIDE_DURATION: Duration = Duration::from_millis(370);
const CONTROL_ICON_GAP: Duration = Duration::from_millis(40);
const CONTROL_INDICATOR_FADE: Duration = material::motion::EFFECTS_FAST;
const REVEAL_BEFORE_GLYPH_FADE: f32 = 0.9;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Levels {
    volume: u8,
    muted: bool,
    brightness: Option<u8>,
}

struct SliderState {
    target: u8,
    pending_until: Option<Instant>,
    position: crate::motion::Spring,
    percentage: Animation<f32>,
    value_hold_until: Option<Instant>,
    icon_visibility: Animation<f32>,
    icon_return_pending: bool,
    icon_gap_until: Option<Instant>,
    requested_glyph: &'static str,
    glyph: &'static str,
    previous_glyph: &'static str,
    glyph_fade: Animation<f32>,
}

impl SliderState {
    fn new(value: u8, glyph: &'static str) -> Self {
        Self {
            target: value,
            pending_until: None,
            position: crate::motion::Spring::new(
                value.into(),
                crate::motion::SpringConfig {
                    stiffness: 220.0,
                    damping: 30.0,
                    mass: 1.0,
                    rest_delta: 0.2,
                    rest_speed: 2.0,
                    max_duration: material::motion::EFFECTS_SLOW,
                },
            ),
            percentage: Animation::new(0.0)
                .duration(CONTROL_INDICATOR_FADE)
                .easing(Easing::InOut),
            value_hold_until: None,
            icon_visibility: Animation::new(1.0)
                .duration(CONTROL_INDICATOR_FADE)
                .easing(Easing::InOut),
            icon_return_pending: false,
            icon_gap_until: None,
            requested_glyph: glyph,
            glyph,
            previous_glyph: glyph,
            glyph_fade: Animation::new(1.0).duration(CONTROL_INDICATOR_FADE),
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
        self.retarget(actual)
    }

    fn retarget(&mut self, target: u8) -> bool {
        if target == self.target {
            return false;
        }
        self.target = target;
        self.position.set_target(target.into());
        true
    }

    fn sample(&mut self, now: Instant, ready_for_glyph_fade: bool) -> SliderView {
        let position = self.position.sample();
        if !position.settled {
            self.icon_return_pending = true;
            self.value_hold_until = None;
            self.icon_gap_until = None;
        }
        let show_percentage = !position.settled
            || (self.icon_return_pending
                && now
                    < *self
                        .value_hold_until
                        .get_or_insert(now + CONTROL_VALUE_HOLD));
        self.percentage.to(if show_percentage { 1.0 } else { 0.0 });
        let percentage = self.percentage.value();
        if show_percentage {
            request_frame();
        } else if self.icon_return_pending
            && percentage == 0.0
            && self.icon_visibility.value() == 0.0
            && icon_gap_elapsed(&mut self.icon_gap_until, now, CONTROL_ICON_GAP)
        {
            self.icon_return_pending = false;
            self.value_hold_until = None;
            self.icon_gap_until = None;
        }
        self.icon_visibility
            .to(if self.icon_return_pending { 0.0 } else { 1.0 });
        // A function key can change audio before the IPC feedback opens the panel.
        if ready_for_glyph_fade && !self.icon_return_pending && self.requested_glyph != self.glyph {
            let start = if self.requested_glyph == self.previous_glyph {
                1.0 - self.glyph_fade.value()
            } else {
                0.0
            };
            self.previous_glyph = self.glyph;
            self.glyph = self.requested_glyph;
            self.glyph_fade = Animation::new(start)
                .duration(CONTROL_INDICATOR_FADE)
                .easing(Easing::InOut);
            self.glyph_fade.to(1.0);
        }
        SliderView {
            position: position.position.clamp(0.0, 100.0),
            percentage,
            icon_visibility: self.icon_visibility.value(),
            glyph: self.glyph,
            previous_glyph: self.previous_glyph,
            glyph_fade: self.glyph_fade.value(),
        }
    }
}

struct SliderView {
    position: f32,
    percentage: f32,
    icon_visibility: f32,
    glyph: &'static str,
    previous_glyph: &'static str,
    glyph_fade: f32,
}

struct ControlState {
    muted: bool,
    brightness_available: bool,
    volume: SliderState,
    brightness: SliderState,
    hovered: bool,
    feedback_until: Option<Instant>,
    reveal: Animation<f32>,
    reveal_target: bool,
}

impl ControlState {
    fn new(levels: Levels) -> Self {
        let brightness = levels.brightness.unwrap_or_default();
        Self {
            muted: levels.muted,
            brightness_available: levels.brightness.is_some(),
            volume: SliderState::new(levels.volume, volume_icon(levels.volume, levels.muted)),
            brightness: SliderState::new(brightness, brightness_icon(brightness)),
            hovered: false,
            feedback_until: None,
            reveal: Animation::new(0.0),
            reveal_target: false,
        }
    }

    fn update(&mut self, levels: Levels, now: Instant, power_visible: bool) {
        self.volume.sync(levels.volume, now);
        if self.muted != levels.muted && self.volume.icon_return_pending {
            self.volume.value_hold_until = Some(now);
        }
        self.muted = levels.muted;
        self.volume.requested_glyph = volume_icon(self.volume.target, levels.muted);

        if let Some(level) = levels.brightness {
            self.brightness.sync(level, now);
            self.brightness.requested_glyph = brightness_icon(self.brightness.target);
        }
        self.brightness_available = levels.brightness.is_some();

        if power_visible {
            self.hovered = false;
        }
        if power_visible || self.feedback_until.is_some_and(|deadline| now >= deadline) {
            self.feedback_until = None;
        }
        let showing_feedback = self.feedback_until.is_some();
        let reveal_target = self.hovered || showing_feedback;
        if reveal_target != self.reveal_target {
            let duration = if reveal_target {
                material::motion::SPATIAL_DEFAULT
            } else {
                CONTROLS_HIDE_DURATION
            };
            self.reveal = Animation::new(self.reveal.value()).duration(duration);
            self.reveal.to(if reveal_target { 1.0 } else { 0.0 });
            self.reveal_target = reveal_target;
        }
        if showing_feedback && !self.hovered {
            request_frame();
        }
    }

    fn show_feedback(&mut self, controller: Controller, now: Instant) {
        let slider = match controller {
            Controller::Volume => &mut self.volume,
            Controller::Brightness => &mut self.brightness,
        };
        slider.pending_until = None;
        self.feedback_until = Some(now + MEDIA_FEEDBACK_DURATION);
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
    if !slider.retarget(value) {
        return;
    }
    slider.pending_until = Some(now + Duration::from_secs(2));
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

pub fn media_feedback(args: &[String]) -> String {
    let controller = match args.first().map(String::as_str) {
        Some("volume") => Controller::Volume,
        Some("brightness") => Controller::Brightness,
        _ => return "Uso: v-shell-media-feedback volume|brightness".to_owned(),
    };
    let now = Instant::now();
    let controls = Controls::write();
    let mut states = controls.0.lock().unwrap_or_else(|error| error.into_inner());
    for (output, state) in states.iter_mut() {
        if matches!(controller, Controller::Volume)
            || crate::monitor_brightness::is_internal(output)
        {
            if matches!(controller, Controller::Brightness) {
                crate::monitor_brightness::refresh(output);
            }
            state.show_feedback(controller, now);
        }
    }
    String::new()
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
    pub stretch: f32,
    pub surface_signal: f32,
}

impl RightPanel {
    pub fn input_area(&self, monitor: &Monitor) -> Option<InputArea> {
        let [x, y, width, height] = self.bounds;
        let center_x = x + width * 0.5;
        let center_y = y + height * 0.5;
        let half_width = width * 0.5 * self.stretch;
        let half_height = height * 0.5 / self.stretch;
        let left = (center_x - half_width).max(0.0).floor();
        let right = (center_x + half_width).min(monitor.width as f32).ceil();
        let top = (center_y - half_height).max(0.0).floor();
        let bottom = (center_y + half_height).min(monitor.height as f32).ceil();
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
    stretch: f32,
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
                .transform_matrix(Transform::from_scale(stretch, stretch.recip()))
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
        stretch,
        surface_signal: progress,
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
    let available_height = (monitor.height as f32 - 2.0 * crate::BORDER_SIZE).max(1.0);
    let scale = POWER_SCALE
        .min(available_height / POWER_HEIGHT)
        .min((monitor.width as f32).max(1.0) / POWER_WIDTH);
    let (width, height) = (POWER_WIDTH * scale, POWER_HEIGHT * scale);
    let motion = Motion::sample_bounded(PanelId::PowerMenu, (-width, 0.0), width);
    let progress = motion.progress;
    let stretch = motion.deformation.sx;
    let place = |content| {
        let mut panel = panel(monitor, width, height, progress, stretch, content);
        let left = panel.bounds[0] + width * (1.0 - stretch) * 0.5;
        panel.surface_signal = motion.surface_signal(
            left - (monitor.width as f32 - crate::BORDER_SIZE),
            crate::BORDER_SIZE,
            shape::CONTROL,
        );
        panel
    };
    let content = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .opacity(motion.content_opacity)
        .align_child(Center, Center);
    if progress <= 0.001 {
        return place(content);
    }
    let focused = POWER_FOCUS.load(Ordering::Relaxed);
    let buttons = POWER_ACTIONS
        .into_iter()
        .enumerate()
        .map(|(index, action)| {
            let progress = interaction::selection(action.key, index == focused);
            let radius = f32::blend(shape::MEDIUM, POWER_SELECTED_RADIUS, progress);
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
                    POWER_ICON_SIZE,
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

    let menu = Rectangle::new()
        .width(POWER_WIDTH)
        .height(POWER_HEIGHT)
        .scale(scale)
        .align_child(Center, Center)
        .padding(POWER_PADDING)
        .child(
            Column::new(buttons)
                .width(POWER_BUTTON_SIZE)
                .height(Parent)
                .gap(POWER_GAP)
                .align(Center)
                .justify(Center),
        );
    place(content.child(menu))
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
        .or_insert_with(|| ControlState::new(levels));
    state.update(levels, now, power_visible);
    let progress = if power_visible {
        0.0
    } else {
        state.reveal.value()
    };
    let mut controls: Vec<Box<dyn Widget>> = Vec::new();
    if progress > 0.001 {
        let ready_for_glyph_fade = progress >= REVEAL_BEFORE_GLYPH_FADE;
        let output = monitor.name.clone();
        controls.push(Box::new(filled_slider(
            theme,
            state.volume.sample(now, ready_for_glyph_fade),
            move |input| adjust_slider(&output, Controller::Volume, input),
        )));
        controls.push(Box::new(if state.brightness_available {
            let output = monitor.name.clone();
            filled_slider(
                theme,
                state.brightness.sample(now, ready_for_glyph_fade),
                move |input| adjust_slider(&output, Controller::Brightness, input),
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
    panel(
        monitor,
        CONTROLS_WIDTH,
        CONTROLS_HEIGHT,
        progress,
        1.0,
        content,
    )
}

pub fn controls_hover_area(
    monitor: &Monitor,
    edge_width: f32,
    panel: &RightPanel,
    blocked: bool,
) -> (Rectangle, Option<InputArea>) {
    let right = monitor.width as f32;
    let [panel_x, panel_y, _, panel_height] = panel.bounds;
    // Start at the right frame and let the hit area track the visible panel.
    let left = if blocked {
        right
    } else {
        panel_x.min(right - edge_width).max(0.0)
    };
    let top = panel_y.max(0.0);
    let bottom = (panel_y + panel_height).min(monitor.height as f32);
    let output = monitor.name.clone();
    let widget = Rectangle::new()
        .width(right - left)
        .height((bottom - top).max(0.0))
        .translate(left, top)
        .on_hover(move |inside| {
            let controls = Controls::read();
            let mut states = controls.0.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(state) = states.get_mut(&output) {
                state.hovered = inside && !blocked;
            }
            request_frame();
        });
    let input = (left < right && top < bottom).then_some(InputArea {
        x: left.floor() as i32,
        y: top.floor() as i32,
        width: monitor.width as i32 - left.floor() as i32,
        height: (bottom.ceil() - top.floor()) as i32,
    });
    (widget, input)
}

fn filled_slider(
    theme: ThemeColors,
    slider: SliderView,
    update: impl Fn(SliderInput) + Clone + 'static,
) -> Rectangle {
    let handle_y = SLIDER_TRAVEL * (1.0 - slider.position.clamp(0.0, 100.0) / 100.0);
    let drag = update.clone();
    let icon_opacity = slider.icon_visibility;
    let indicator = |label: Text, opacity| {
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .align_child(Center, Center)
            .opacity(opacity)
            .child(label)
    };
    let icon = |glyph| material::icon(glyph, component::ICON_COMPACT, theme.bar_surface);
    let contents = Stack::new(vec![
        Box::new(indicator(
            icon(slider.previous_glyph),
            icon_opacity * (1.0 - slider.glyph_fade),
        )),
        Box::new(indicator(
            icon(slider.glyph),
            icon_opacity * slider.glyph_fade,
        )),
        Box::new(indicator(
            Text::new(format!("{:.0}%", slider.position))
                .size(type_size::LABEL_MEDIUM)
                .tight()
                .color(theme.bar_surface),
            slider.percentage,
        )),
    ])
    .width(Parent)
    .height(Parent);
    let layers: Vec<Box<dyn Widget>> = vec![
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
                .child(contents),
        ),
    ];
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
        .child(Stack::new(layers).width(Parent).height(Parent))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_hover_follows_the_visible_panel_from_the_edge() {
        let monitor = Monitor {
            name: "test".into(),
            width: 1280,
            height: 720,
        };
        let hover_input = |progress, blocked| {
            let content = Rectangle::new().width(Parent).height(Parent);
            let controls = panel(
                &monitor,
                CONTROLS_WIDTH,
                CONTROLS_HEIGHT,
                progress,
                1.0,
                content,
            );
            controls_hover_area(&monitor, 14.0, &controls, blocked).1
        };

        let collapsed = hover_input(0.0, false).unwrap();
        assert_eq!(collapsed.width, 14);
        assert_eq!(collapsed.x, monitor.width as i32 - 14);

        let opening = hover_input(0.5, false).unwrap();
        assert_eq!(opening.width, (CONTROLS_WIDTH * 0.5) as i32);
        assert_eq!(opening.y, collapsed.y);
        assert_eq!(opening.height, collapsed.height);

        assert_eq!(
            hover_input(1.0, false).unwrap().width,
            CONTROLS_WIDTH as i32
        );
        assert!(hover_input(1.0, true).is_none());
    }

    #[test]
    fn power_input_follows_the_stretched_panel() {
        let monitor = Monitor {
            name: "test".into(),
            width: 1280,
            height: 720,
        };
        let content = Rectangle::new().width(Parent).height(Parent);
        let panel = panel(&monitor, 160.0, 300.0, 0.75, 1.01, content);
        let area = panel.input_area(&monitor).unwrap();
        assert_eq!((area.x, area.y), (1159, 211));
        assert_eq!((area.width, area.height), (121, 298));
    }

    #[test]
    fn level_changes_do_not_open_controls_without_hover() {
        let now = Instant::now();
        let levels = Levels {
            volume: 40,
            muted: false,
            brightness: Some(50),
        };
        let mut controls = ControlState::new(levels);
        controls.update(
            Levels {
                volume: 60,
                brightness: Some(70),
                ..levels
            },
            now,
            false,
        );

        assert_eq!(controls.volume.target, 60);
        assert_eq!(controls.brightness.target, 70);
        assert_eq!(controls.reveal.value(), 0.0);
    }

    #[test]
    fn media_key_feedback_expires_without_hover() {
        let now = Instant::now();
        let levels = Levels {
            volume: 40,
            muted: false,
            brightness: Some(50),
        };
        let mut controls = ControlState::new(levels);
        controls.show_feedback(Controller::Brightness, now);
        controls.update(levels, now, false);
        assert!(!controls.hovered);
        assert!(controls.feedback_until.is_some());

        controls.update(levels, now + MEDIA_FEEDBACK_DURATION, false);
        assert!(controls.feedback_until.is_none());
    }

    #[test]
    fn backend_update_retargets_the_level_without_extending_the_panel_feedback() {
        let now = Instant::now();
        let levels = Levels {
            volume: 35,
            muted: false,
            brightness: Some(50),
        };
        let mut controls = ControlState::new(levels);
        controls.show_feedback(Controller::Brightness, now);
        controls.update(
            Levels {
                brightness: Some(60),
                ..levels
            },
            now + Duration::from_millis(100),
            false,
        );
        assert_eq!(controls.feedback_until, Some(now + MEDIA_FEEDBACK_DURATION));
        assert_eq!(controls.brightness.target, 60);
        assert_eq!(controls.brightness.position.target(), 60.0);
        assert_eq!(controls.volume.position.target(), 35.0);
    }

    #[test]
    fn mute_change_waits_for_the_feedback_panel_to_reveal_before_fading() {
        let now = Instant::now();
        let levels = Levels {
            volume: 60,
            muted: false,
            brightness: None,
        };
        let mut controls = ControlState::new(levels);
        controls.update(
            Levels {
                muted: true,
                ..levels
            },
            now,
            false,
        );
        controls.show_feedback(Controller::Volume, now);

        let revealing = controls.volume.sample(now, false);
        assert_eq!(revealing.glyph, icon::VOLUME_UP);
        let visible = controls.volume.sample(now, true);
        assert_eq!(visible.previous_glyph, icon::VOLUME_UP);
        assert_eq!(visible.glyph, icon::VOLUME_OFF);
    }

    #[test]
    fn a_settled_level_clears_the_value_before_the_icon_returns() {
        let now = Instant::now();
        let mut controls = ControlState::new(Levels {
            volume: 40,
            muted: false,
            brightness: Some(50),
        });
        controls.show_feedback(Controller::Volume, now);
        let slider = &mut controls.volume;
        slider.percentage = Animation::new(1.0).duration(Duration::ZERO);
        slider.icon_visibility = Animation::new(0.0).duration(Duration::ZERO);
        slider.icon_return_pending = true;

        assert_eq!(slider.sample(now, true).percentage, 1.0);
        let fade_until = now + CONTROL_VALUE_HOLD;
        assert_eq!(
            slider
                .sample(fade_until - Duration::from_micros(1), true)
                .percentage,
            1.0
        );
        let blank = slider.sample(fade_until, true);
        assert_eq!(blank.percentage, 0.0);
        assert_eq!(blank.icon_visibility, 0.0);
        assert_eq!(
            slider
                .sample(
                    fade_until + CONTROL_ICON_GAP - Duration::from_micros(1),
                    true
                )
                .icon_visibility,
            0.0
        );
        assert_eq!(
            slider
                .sample(fade_until + CONTROL_ICON_GAP, true)
                .icon_visibility,
            1.0
        );
        assert_eq!(controls.feedback_until, Some(now + MEDIA_FEEDBACK_DURATION));
    }

    #[test]
    fn slider_keeps_requested_level_until_the_backend_replies() {
        let now = Instant::now();
        let mut slider = SliderState::new(45, volume_icon(45, false));
        assert!(slider.retarget(46));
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
        let mut slider = SliderState::new(42, brightness_icon(42));
        slider.retarget(60);
        slider.pending_until = Some(now + Duration::from_secs(2));

        assert!(slider.sync(42, now + Duration::from_secs(2)));
        assert_eq!(slider.target, 42);
        assert!(slider.pending_until.is_none());
    }
}
