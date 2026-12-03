use image::RgbImage;
use material_color_utils::{
    dislike::dislike_analyzer::DislikeAnalyzer,
    hct::Hct,
    quantize::{Quantizer, QuantizerCelebi},
    utils::color_utils::Argb,
};

pub fn source_color(image: &RgbImage, fallback: Argb) -> Hct {
    let pixels: Vec<_> = image
        .pixels()
        .map(|pixel| Argb::from_rgb(pixel[0], pixel[1], pixel[2]))
        .collect();
    let quantized = QuantizerCelebi::new().quantize(&pixels, 128);
    pick_source(quantized.color_to_count.into_iter()).unwrap_or_else(|| Hct::from_argb(fallback))
}

// Match the hue-population scoring and lightness cutoff of Caelestia's dynamic scheme.
fn pick_source(colors: impl Iterator<Item = (Argb, u32)>) -> Option<Hct> {
    let colors: Vec<_> = colors
        .map(|(color, population)| (Hct::from_argb(color), population))
        .collect();
    let mut nearby_population = [0_u64; 360];
    let mut total = 0_u64;
    for (color, population) in &colors {
        let hue = color.hue() as i32;
        let population = u64::from(*population);
        for neighbor in hue - 14..=hue + 15 {
            nearby_population[neighbor.rem_euclid(360) as usize] += population;
        }
        total += population;
    }
    if total == 0 {
        return None;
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
        .map(|(color, _)| DislikeAnalyzer::fix_if_disliked(color))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bright_accent_can_win_over_a_much_larger_dark_region() {
        let blue = Argb::from_rgb(28, 46, 96);
        let orange = Argb::from_rgb(246, 150, 57);
        let selected = pick_source([(blue, 900), (orange, 100)].into_iter());
        assert_eq!(selected.unwrap().to_argb(), orange);
    }

    #[test]
    fn a_muted_accent_can_win_over_uncolored_paper() {
        let paper = Argb::from_rgb(242, 240, 233);
        let red = Argb::from_rgb(202, 147, 153);
        let selected = pick_source([(paper, 900), (red, 100)].into_iter());
        assert_eq!(selected.unwrap().to_argb(), red);
    }
}
