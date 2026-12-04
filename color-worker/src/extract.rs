use image::RgbImage;
use material_color_utils::{
    dislike::dislike_analyzer::DislikeAnalyzer,
    hct::Hct,
    quantize::{Quantizer, QuantizerCelebi},
    utils::color_utils::Argb,
};

pub struct SourceColor {
    pub color: Hct,
    pub dominant: bool,
}

pub fn source_color(image: &RgbImage, fallback: Argb) -> SourceColor {
    let pixels: Vec<_> = image
        .pixels()
        .map(|pixel| Argb::from_rgb(pixel[0], pixel[1], pixel[2]))
        .collect();
    let quantized = QuantizerCelebi::new().quantize(&pixels, 128);
    pick_source(quantized.color_to_count.into_iter()).unwrap_or_else(|| SourceColor {
        color: Hct::from_argb(fallback),
        dominant: false,
    })
}

fn pick_source(colors: impl Iterator<Item = (Argb, u32)>) -> Option<SourceColor> {
    let colors: Vec<_> = colors
        .map(|(color, population)| (Hct::from_argb(color), population))
        .collect();
    let total = colors.iter().map(|(_, count)| u64::from(*count)).sum();
    if total == 0 {
        return None;
    }
    if let Some(color) = dominant_color(&colors, total) {
        return Some(SourceColor {
            color,
            dominant: true,
        });
    }

    // Keep the existing accent scoring for mixed images and tinted details on neutral backgrounds.
    let mut nearby_population = [0_u64; 360];
    for (color, population) in &colors {
        let hue = color.hue() as i32;
        let population = u64::from(*population);
        for neighbor in hue - 14..=hue + 15 {
            nearby_population[neighbor.rem_euclid(360) as usize] += population;
        }
    }

    let rank = |color: &Hct| {
        let least = color.chroma().min(color.tone() / 3.0);
        // Highest integer cutoff strictly below both chroma and one-third tone.
        let cutoff = (least.ceil() as i32 - 1).min(20);
        let hue = color.hue().round_ties_even() as usize % 360;
        let coverage = nearby_population[hue] as f64 / total as f64;
        let chroma_delta = color.chroma() - 48.0;
        let chroma_weight = if chroma_delta < 0.0 { 0.1 } else { 0.3 };
        (cutoff, 70.0 * coverage + chroma_delta * chroma_weight)
    };
    colors
        .into_iter()
        .map(|(color, _)| (color, rank(&color)))
        .max_by(
            |(_, (left_cutoff, left_score)), (_, (right_cutoff, right_score))| {
                left_cutoff
                    .cmp(right_cutoff)
                    .then_with(|| left_score.total_cmp(right_score))
            },
        )
        .map(|(color, _)| SourceColor {
            color: DislikeAnalyzer::fix_if_disliked(color),
            dominant: false,
        })
}

fn dominant_color(colors: &[(Hct, u32)], total: u64) -> Option<Hct> {
    const HUE_RADIUS: i32 = 15;
    const MIN_CHROMA: f64 = 8.0;

    // Count neighboring shades together, including dark colors with a discernible hue.
    let chromatic = colors
        .iter()
        .filter(|(color, _)| color.chroma() >= MIN_CHROMA);
    let mut population = [0_u64; 360];
    for (color, count) in chromatic.clone() {
        let hue = color.hue().round() as i32;
        for bin in hue - HUE_RADIUS..=hue + HUE_RADIUS {
            population[bin.rem_euclid(360) as usize] += u64::from(*count);
        }
    }
    let (center, count) = population
        .into_iter()
        .enumerate()
        .max_by_key(|&(_, count)| count)?;
    if count * 5 < total * 3 {
        return None;
    }

    // Use the group's average color so a tiny, vivid shade cannot set the saturation.
    let mut sum = [0_u64; 3];
    for (color, count) in chromatic {
        let delta = (color.hue().round() as i32 - center as i32).rem_euclid(360);
        if delta <= HUE_RADIUS || delta >= 360 - HUE_RADIUS {
            let rgb = color.to_argb();
            for (sum, channel) in sum.iter_mut().zip([rgb.red(), rgb.green(), rgb.blue()]) {
                *sum += u64::from(channel) * u64::from(*count);
            }
        }
    }
    let [red, green, blue] = sum.map(|sum| ((sum + count / 2) / count) as u8);
    Some(DislikeAnalyzer::fix_if_disliked(Hct::from_argb(
        Argb::from_rgb(red, green, blue),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_coherent_dark_blue_background_wins_over_a_bright_orange_detail() {
        let blue = Argb::from_rgb(28, 46, 96);
        let orange = Argb::from_rgb(246, 150, 57);
        let selected = pick_source([(blue, 900), (orange, 100)].into_iter()).unwrap();
        assert!(selected.dominant);
        assert_eq!(selected.color.to_argb(), blue);
    }

    #[test]
    fn neighboring_dark_blues_form_a_group_against_neon_green() {
        let background = Argb::from_rgb(15, 22, 30);
        let suit = Argb::from_rgb(17, 21, 30);
        let green = Argb::from_rgb(15, 249, 56);
        let selected =
            pick_source([(background, 550), (suit, 350), (green, 100)].into_iter()).unwrap();
        assert!(selected.dominant);
        assert_eq!(selected.color.to_argb(), Argb::from_rgb(16, 22, 30));
    }

    #[test]
    fn a_muted_accent_can_win_over_uncolored_paper() {
        let paper = Argb::from_rgb(242, 240, 233);
        let red = Argb::from_rgb(202, 147, 153);
        let selected = pick_source([(paper, 900), (red, 100)].into_iter()).unwrap();
        assert!(!selected.dominant);
        assert_eq!(selected.color.to_argb(), red);
    }
}
