use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use amane::{
    Animation, Blend, Button, Center, Color, Easing, Parent, Pointer, Radius, Rectangle, Row,
    Stack, Text,
};

use super::{component, icon, motion, opacity::HOVER_STATE_LAYER, shape, space, type_size};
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
    selected_shape: Option<Animation<f32>>,
    shape_spring: Option<Spring>,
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
        selected_shape: None,
        shape_spring: None,
        last_used: Instant::now(),
    });
    state.last_used = Instant::now();
    f(state)
}

pub fn selection(key: &str, selected: bool) -> f32 {
    update(key, |state| {
        selection_progress(
            &mut state.selected,
            selected,
            motion::EFFECTS_FAST,
            Easing::Out,
        )
    })
}

fn selection_progress(
    animation: &mut Option<Animation<f32>>,
    selected: bool,
    duration: Duration,
    easing: Easing,
) -> f32 {
    let target = if selected { 1.0 } else { 0.0 };
    let animation =
        animation.get_or_insert_with(|| Animation::new(target).duration(duration).easing(easing));
    animation.to(target);
    animation.value()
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
    update(key, |state| {
        state.hover.to(if inside { HOVER_STATE_LAYER } else { 0.0 })
    });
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

pub fn expressive_press(key: &str, scale_impulse: f32) {
    press(key, Some(scale_impulse));
}

/// Spatial morphs can pass their target briefly, unlike the state-layer opacity.
pub fn expressive_shape(key: &str, selected: bool) -> f32 {
    update(key, |state| {
        let target = if selected { 1.0 } else { 0.0 };
        let spring = state.shape_spring.get_or_insert_with(|| {
            let mut config = SpringConfig::expressive_default_spatial();
            config.damping *= 0.65;
            config.max_duration = motion::SPATIAL_DEFAULT * 2;
            Spring::new(target, config)
        });
        spring.set_target(target);
        spring_value(spring)
    })
}

fn press(key: &str, scale_impulse: Option<f32>) {
    update(key, |state| {
        if let Some(scale_impulse) = scale_impulse {
            let springs = state.press_springs.get_or_insert_with(|| PressSprings {
                scale: Spring::new(1.0, SpringConfig::expressive_default_spatial()),
                opacity: Spring::new(0.0, SpringConfig::expressive_fast_effects()),
            });
            springs.scale.kick(scale_impulse);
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
    action_view(content, height, height, key, layer, None, None, on_click)
}

/// Use the caller's hit test when the row moves independently of the pointer.
pub fn action_with_hover(
    content: Rectangle,
    height: f32,
    layer_height: f32,
    key: String,
    layer: StateLayer,
    hovered: bool,
    on_click: impl Fn() + 'static,
) -> Rectangle {
    action_view(
        content,
        height,
        layer_height,
        key,
        layer,
        None,
        Some(hovered),
        on_click,
    )
}

pub fn expressive_action(
    content: Rectangle,
    height: f32,
    key: String,
    layer: StateLayer,
    on_click: impl Fn() + 'static,
) -> Rectangle {
    expressive_action_with_impulse(content, height, key, layer, PRESS_SCALE_IMPULSE, on_click)
}

pub fn expressive_action_with_impulse(
    content: Rectangle,
    height: f32,
    key: String,
    layer: StateLayer,
    scale_impulse: f32,
    on_click: impl Fn() + 'static,
) -> Rectangle {
    action_view(
        content,
        height,
        height,
        key,
        layer,
        Some(scale_impulse),
        None,
        on_click,
    )
}

fn action_view(
    content: Rectangle,
    height: f32,
    layer_height: f32,
    key: String,
    layer: StateLayer,
    scale_impulse: Option<f32>,
    hovered: Option<bool>,
    on_click: impl Fn() + 'static,
) -> Rectangle {
    if let Some(hovered) = hovered {
        hover(&key, hovered);
    }
    let opacity = opacity(&key);
    let expressive = scale_impulse.is_some();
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
        .on_click(move |button| {
            if button == Button::Left {
                press(&key, scale_impulse);
                on_click();
            }
        });
    let action = if hovered.is_none() {
        action.on_hover(move |inside| hover(&hover_key, inside))
    } else {
        action
    };
    if expressive {
        action.child(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .scale(scale)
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
    text_size: f32,
    theme: ThemeColors,
    on_click: impl Fn() + 'static,
) -> Rectangle {
    action(
        button_content(
            title,
            glyph,
            theme.active_surface,
            theme.active_text,
            shape::FULL.into(),
            text_size,
            1.0,
        ),
        component::BUTTON_HEIGHT,
        key.to_owned(),
        StateLayer {
            color: theme.active_text,
            radius: shape::FULL.into(),
        },
        on_click,
    )
}

pub fn filled_toggle_button(
    key: &str,
    title: &str,
    glyph: &'static str,
    selected: bool,
    theme: ThemeColors,
    scale: f32,
    on_click: impl Fn() + 'static,
) -> Rectangle {
    let (color_progress, shape_progress) = update(key, |state| {
        (
            selection_progress(
                &mut state.selected,
                selected,
                motion::EFFECTS_FAST,
                Easing::Out,
            ),
            selection_progress(
                &mut state.selected_shape,
                selected,
                motion::SPATIAL_DEFAULT,
                Easing::InOut,
            ),
        )
    });
    let radius = (f32::blend(
        component::BUTTON_HEIGHT * 0.5,
        shape::MEDIUM,
        shape_progress,
    ) * scale)
        .into();
    let fill = Color::blend(theme.workspace_group_surface, theme.accent, color_progress);
    let foreground = Color::blend(theme.muted, theme.on_accent, color_progress);
    action(
        button_content(
            title,
            glyph,
            fill,
            foreground,
            radius,
            type_size::LABEL_LARGE,
            scale,
        ),
        component::BUTTON_HEIGHT * scale,
        key.to_owned(),
        StateLayer {
            color: foreground,
            radius,
        },
        on_click,
    )
}

fn button_content(
    title: &str,
    glyph: &'static str,
    fill: Color,
    foreground: Color,
    radius: Radius,
    text_size: f32,
    scale: f32,
) -> Rectangle {
    Rectangle::new()
        .width(Parent)
        .height(component::BUTTON_HEIGHT * scale)
        .radius(radius)
        .fill(fill)
        .align_child(Center, Center)
        .child(
            Row::new(vec![
                Box::new(icon(glyph, component::ICON * scale, foreground)),
                Box::new(Text::new(title).size(text_size * scale).color(foreground)),
            ])
            .height(Parent)
            .gap(space::SM * scale)
            .align(Center)
            .justify(Center),
        )
}
