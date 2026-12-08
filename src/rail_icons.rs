use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

use amane::{Center, Color, Easing, Rectangle, Stack, Widget};

use crate::material;
use crate::motion::Animation;
use crate::motion::icon_gap_elapsed;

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
    glyph: &'static str,
    opacity: Animation<f32>,
    gap_until: Option<Instant>,
    charging_bolt: Animation<f32>,
}

impl IconFade {
    fn update(&mut self, glyph: &'static str, now: Instant) {
        if self.glyph != glyph {
            self.opacity.to(0.0);
            if self.opacity.value() > 0.0
                || !icon_gap_elapsed(&mut self.gap_until, now, material::motion::ICON_SWAP_GAP)
            {
                return;
            }
            self.glyph = glyph;
        }
        self.gap_until = None;
        self.opacity.to(1.0);
    }
}

thread_local! {
    // Each icon represents the same system state on all outputs.
    static ICON_FADES: RefCell<HashMap<Slot, IconFade>> = RefCell::new(HashMap::new());
}

pub fn button(slot: Slot, glyph: &'static str, charging: bool, color: Color) -> Rectangle {
    let layers = ICON_FADES.with_borrow_mut(|icons| {
        let fade = icons.entry(slot).or_insert_with(|| IconFade {
            glyph,
            opacity: opacity_animation(1.0),
            gap_until: None,
            charging_bolt: opacity_animation(if charging { 1.0 } else { 0.0 }),
        });

        fade.update(glyph, Instant::now());
        let opacity = fade.opacity.value();
        let mut layers: Vec<Box<dyn Widget>> = vec![Box::new(material::icon(
            fade.glyph,
            ICON_SIZE,
            with_opacity(color, opacity),
        ))];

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
                        with_opacity(color, opacity * fade.charging_bolt.value()),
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_status_icon_waits_while_blank_and_uses_the_latest_glyph() {
        let now = Instant::now();
        let mut icon = IconFade {
            glyph: material::icon::VOLUME_DOWN,
            opacity: Animation::new(1.0).duration(Duration::ZERO),
            gap_until: None,
            charging_bolt: opacity_animation(0.0),
        };

        icon.update(material::icon::VOLUME_UP, now);
        assert_eq!(icon.opacity.value(), 0.0);

        icon.update(material::icon::VOLUME_OFF, now + Duration::from_micros(499));
        assert_eq!(icon.opacity.value(), 0.0);

        icon.update(material::icon::VOLUME_OFF, now + Duration::from_micros(500));
        assert_eq!(icon.glyph, material::icon::VOLUME_OFF);
        assert_eq!(icon.opacity.value(), 1.0);
    }
}
