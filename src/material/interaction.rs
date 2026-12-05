use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use amane::{
    Animation, Button, Center, Color, Easing, Parent, Pointer, Radius, Rectangle, Row, Stack, Text,
};

use super::{component, icon, motion, shape, space, type_size};
use crate::motion::{Spring, SpringConfig};
use crate::theme::ThemeColors;

#[derive(Clone, Copy)]
pub struct StateLayer {
    pub color: Color,
    pub radius: Radius,
}

struct Interaction {
    hover: Animation<f32>,
    pressed: Option<Animation<f32>>,
    press_springs: Option<PressSprings>,
    selected: Option<Animation<f32>>,
    last_used: Instant,
}

struct PressSprings {
    scale: Spring,
    opacity: Spring,
}

const PRESS_OPACITY: f32 = 0.12;
const PRESS_SCALE_IMPULSE: f32 = 2.6;
const PRESS_OPACITY_IMPULSE: f32 = 20.0;

fn interactions() -> &'static Mutex<HashMap<String, Interaction>> {
    static INTERACTIONS: OnceLock<Mutex<HashMap<String, Interaction>>> = OnceLock::new();
    INTERACTIONS.get_or_init(Mutex::default)
}

fn update<T>(key: &str, f: impl FnOnce(&mut Interaction) -> T) -> T {
    let mut states = interactions()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if states.len() >= 128 && !states.contains_key(key) {
        let oldest = states
            .iter()
            .min_by_key(|(_, state)| state.last_used)
            .map(|(key, _)| key.clone());
        if let Some(key) = oldest {
            states.remove(&key);
        }
    }
    let state = states.entry(key.to_owned()).or_insert_with(|| Interaction {
        hover: Animation::new(0.0).duration(motion::EFFECTS_SHORT),
        pressed: None,
        press_springs: None,
        selected: None,
        last_used: Instant::now(),
    });
    state.last_used = Instant::now();
    f(state)
}

pub fn selection(key: &str, selected: bool) -> f32 {
    let target = if selected { 1.0 } else { 0.0 };
    update(key, |state| {
        let animation = state
            .selected
            .get_or_insert_with(|| Animation::new(target).duration(motion::EFFECTS_FAST));
        animation.to(target);
        animation.value()
    })
}

pub fn opacity(key: &str) -> f32 {
    let states = interactions()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    states.get(key).map_or(0.0, |state| {
        let press = match &state.press_springs {
            Some(springs) => spring_value(&springs.opacity).clamp(0.0, PRESS_OPACITY),
            None => state.pressed.as_ref().map_or(0.0, Animation::value),
        };
        state.hover.value().max(press)
    })
}

pub fn hover(key: &str, inside: bool) {
    update(key, |state| state.hover.to(if inside { 0.08 } else { 0.0 }));
}

pub fn clear_hover() {
    for state in interactions()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .values_mut()
    {
        state.hover.to(0.0);
    }
}

pub fn expressive_press(key: &str) {
    press(key, true);
}

fn press(key: &str, expressive: bool) {
    update(key, |state| {
        if expressive {
            let springs = state.press_springs.get_or_insert_with(|| PressSprings {
                scale: Spring::new(1.0, SpringConfig::expressive_fast_spatial()),
                opacity: Spring::new(0.0, SpringConfig::expressive_fast_effects()),
            });
            springs.scale.kick(PRESS_SCALE_IMPULSE);
            springs.opacity.kick(PRESS_OPACITY_IMPULSE);
        } else {
            state.press_springs = None;
            let mut pulse = Animation::new(PRESS_OPACITY)
                .duration(motion::EFFECTS_FAST)
                .easing(Easing::Out);
            pulse.to(0.0);
            state.pressed = Some(pulse);
        }
    });
}

fn press_scale(key: &str) -> f32 {
    let states = interactions()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    states
        .get(key)
        .and_then(|state| state.press_springs.as_ref())
        .map_or(1.0, |springs| spring_value(&springs.scale))
}

fn spring_value(spring: &Spring) -> f32 {
    let sample = spring.sample();
    if !sample.settled {
        amane::request_frame();
    }
    sample.position
}

pub fn action(
    content: Rectangle,
    height: f32,
    key: String,
    layer: StateLayer,
    on_click: impl Fn() + 'static,
) -> Rectangle {
    action_with_layer_height(content, height, height, key, layer, on_click)
}

pub fn action_with_layer_height(
    content: Rectangle,
    height: f32,
    layer_height: f32,
    key: String,
    layer: StateLayer,
    on_click: impl Fn() + 'static,
) -> Rectangle {
    action_view(content, height, layer_height, key, layer, false, on_click)
}

pub fn expressive_action(
    content: Rectangle,
    height: f32,
    key: String,
    layer: StateLayer,
    on_click: impl Fn() + 'static,
) -> Rectangle {
    action_view(content, height, height, key, layer, true, on_click)
}

fn action_view(
    content: Rectangle,
    height: f32,
    layer_height: f32,
    key: String,
    layer: StateLayer,
    expressive: bool,
    on_click: impl Fn() + 'static,
) -> Rectangle {
    let opacity = opacity(&key);
    let scale = if expressive { press_scale(&key) } else { 1.0 };
    let hover_key = key.clone();
    let paint = Stack::new(vec![
        Box::new(content),
        Box::new(
            Rectangle::new()
                .width(Parent)
                .height(layer_height)
                .translate(0.0, (height - layer_height) * 0.5)
                .radius(layer.radius)
                .fill(layer.color)
                .opacity(opacity),
        ),
    ])
    .width(Parent)
    .height(Parent);
    let action = Rectangle::new()
        .width(Parent)
        .height(height)
        .cursor(Pointer)
        .on_hover(move |inside| hover(&hover_key, inside))
        .on_click(move |button| {
            if button == Button::Left {
                press(&key, expressive);
                on_click();
            }
        });
    if expressive {
        action.child(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .scale(scale)
                .translate(0.0, (1.0 - scale) * height)
                .child(paint),
        )
    } else {
        action.child(paint)
    }
}

pub fn filled_button(
    key: &str,
    title: &str,
    glyph: &'static str,
    theme: ThemeColors,
    on_click: impl Fn() + 'static,
) -> Rectangle {
    let button = Rectangle::new()
        .width(Parent)
        .height(component::BUTTON_HEIGHT)
        .radius(shape::FULL)
        .fill(theme.active_surface)
        .align_child(Center, Center)
        .child(
            Row::new(vec![
                Box::new(icon(glyph, component::ICON, theme.active_text)),
                Box::new(
                    Text::new(title.to_owned())
                        .size(type_size::BODY_MEDIUM)
                        .color(theme.active_text),
                ),
            ])
            .height(Parent)
            .gap(space::SM)
            .align(Center)
            .justify(Center),
        );
    action(
        button,
        component::BUTTON_HEIGHT,
        key.to_owned(),
        StateLayer {
            color: theme.active_text,
            radius: shape::FULL.into(),
        },
        on_click,
    )
}
