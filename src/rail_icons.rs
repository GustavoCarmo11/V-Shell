use std::cell::RefCell;
use std::collections::HashMap;

use amane::{Animation, Center, Color, Easing, Rectangle, Stack, Widget};

use crate::material;

const ROW_HEIGHT: f32 = material::component::ICON_BUTTON - material::space::SM;
const ICON_SIZE: f32 = material::component::ICON_COMPACT;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    Theme,
    Volume,
    Microphone,
    Wifi,
    Bluetooth,
    Battery,
}

struct IconFade {
    glyphs: HashMap<&'static str, Animation<f32>>,
    charging_bolt: Animation<f32>,
}

thread_local! {
    // Each icon represents the same system state on all outputs.
    static ICON_FADES: RefCell<HashMap<Slot, IconFade>> = RefCell::new(HashMap::new());
}

pub fn button(slot: Slot, glyph: &'static str, charging: bool, color: Color) -> Rectangle {
    let layers = ICON_FADES.with_borrow_mut(|icons| {
        let fade = icons.entry(slot).or_insert_with(|| IconFade {
            glyphs: HashMap::from([(glyph, opacity_animation(1.0))]),
            charging_bolt: opacity_animation(if charging { 1.0 } else { 0.0 }),
        });

        let mut layers: Vec<Box<dyn Widget>> = Vec::new();
        fade.glyphs
            .entry(glyph)
            .or_insert_with(|| opacity_animation(0.0));
        fade.glyphs.retain(|known, animation| {
            let selected = *known == glyph;
            animation.to(if selected { 1.0 } else { 0.0 });
            let opacity = animation.value();
            if opacity > 0.0 {
                // Text has no pointer target, so the hover area keeps its
                // identity while glyphs are added and removed.
                layers.push(Box::new(material::icon(
                    known,
                    ICON_SIZE,
                    with_opacity(color, opacity),
                )));
            }
            selected || opacity > 0.0
        });

        if slot == Slot::Battery {
            fade.charging_bolt.to(if charging { 1.0 } else { 0.0 });
            layers.push(Box::new(
                Rectangle::new()
                    .width(8.0)
                    .height(12.0)
                    .align_child(Center, Center)
                    .translate(0.0, 2.0)
                    .child(material::icon(
                        material::icon::BOLT,
                        8.0,
                        with_opacity(color, fade.charging_bolt.value()),
                    )),
            ));
        }
        layers
    });

    frame(Stack::new(layers))
}

pub fn frame(icon: impl Widget + 'static) -> Rectangle {
    Rectangle::new()
        .width(material::component::ICON_BUTTON)
        .height(ROW_HEIGHT)
        .fill(Color::TRANSPARENT)
        .align_child(Center, Center)
        .child(icon)
}

fn opacity_animation(value: f32) -> Animation<f32> {
    Animation::new(value)
        .duration(material::motion::EFFECTS_SHORT)
        .easing(Easing::InOut)
}

fn with_opacity(color: Color, opacity: f32) -> Color {
    Color::rgba(
        color.red(),
        color.green(),
        color.blue(),
        (f32::from(color.alpha()) * opacity).round() as u8,
    )
}
