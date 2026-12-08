use material_color_utils::{
    dynamic::variant::Variant,
    hct::Hct,
    utils::{color_utils::Argb, math_utils::MathUtils},
    MaterializedScheme,
};

// ANSI bases used by Caelestia's Material generator.
// https://github.com/caelestia-dots/cli/blob/main/src/caelestia/utils/material/generator.py
const LIGHT: [u32; 16] = [
    0xfdf9f3, 0xff6188, 0xa9dc76, 0xfc9867, 0xffd866, 0xf47fd4, 0x78dce8, 0x333034, 0x121212,
    0xff6188, 0xa9dc76, 0xfc9867, 0xffd866, 0xf47fd4, 0x78dce8, 0x333034,
];
const DARK: [u32; 16] = [
    0x282828, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984, 0x928374,
    0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2,
];

pub(crate) fn palette(scheme: &MaterializedScheme) -> [Argb; 16] {
    let base = if scheme.is_dark { DARK } else { LIGHT };
    let accent_hue = scheme.primary_palette.key_color.hue();
    std::array::from_fn(|index| {
        let colour = Hct::from(0xff000000 | base[index]);
        let distance = MathUtils::difference_degrees(colour.hue(), accent_hue);
        let direction = MathUtils::rotation_direction(colour.hue(), accent_hue);
        let hue = colour.hue() + direction * (distance * 0.8).min(100.0);
        let boost = if index < 8 { 0.35 } else { 0.2 };
        let tone = colour.tone() * (1.0 + if scheme.is_dark { boost } else { -boost });
        let mut colour = Hct::new(hue, colour.chroma(), tone);
        if scheme.variant == Variant::Neutral {
            colour.set_chroma((colour.chroma() - 15.0).max(0.0));
        }
        if index == 0 {
            // Use the terminal background adjustment of Caelestia's hard flavour.
            let shift = if scheme.is_dark {
                -colour.tone() * 0.9
            } else {
                (100.0 - colour.tone()) * 0.4
            };
            colour = Hct::new(
                colour.hue(),
                (colour.chroma() + shift / 5.0).max(0.0),
                colour.tone() + shift,
            );
        }
        colour.to_argb()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use material_color_utils::theme_from_color;

    #[test]
    fn ansi_hues_follow_the_wallpaper_and_tones_follow_the_mode() {
        let warm = theme_from_color(Argb::from_rgb(233, 71, 72)).call();
        let cool = theme_from_color(Argb::from_rgb(52, 110, 210)).call();
        let warm = palette(&warm.schemes.dark);
        let dark = palette(&cool.schemes.dark);
        let light = palette(&cool.schemes.light);
        let hue_difference = MathUtils::difference_degrees(
            Hct::from_argb(warm[1]).hue(),
            Hct::from_argb(dark[1]).hue(),
        );
        assert!(hue_difference > 60.0);
        assert!(Hct::from_argb(dark[1]).tone() > Hct::from_argb(light[1]).tone());
        assert!(Hct::from_argb(dark[0]).tone() < 7.0);
    }
}
