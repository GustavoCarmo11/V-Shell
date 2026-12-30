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
    let source = pick_source(quantized.color_to_count.into_iter()).unwrap_or_else(|| SourceColor {
        color: Hct::from_argb(fallback),
        dominant: false,
    });
    subject_color(image, source.color).map_or(source, |color| SourceColor {
        color,
        dominant: false,
    })
}

#[derive(Clone, Copy, Default)]
struct HueBand {
    count: u32,
    border: u32,
    tone: f64,
    chroma: f64,
    rgb: [u32; 3],
}

impl HueBand {
    fn add(&mut self, color: Hct, [red, green, blue]: [u8; 3], border: bool) {
        self.count += 1;
        self.border += u32::from(border);
        self.tone += color.tone();
        self.chroma += color.chroma();
        self.rgb[0] += u32::from(red);
        self.rgb[1] += u32::from(green);
        self.rgb[2] += u32::from(blue);
    }

    fn average(self) -> Hct {
        let [red, green, blue] = self
            .rgb
            .map(|sum| ((sum + self.count / 2) / self.count) as u8);
        Hct::from_argb(Argb::from_rgb(red, green, blue))
    }
}

fn hue_distance(first: i32, second: i32) -> i32 {
    let distance = (first - second).abs();
    distance.min(360 - distance)
}

fn subject_color(image: &RgbImage, source: Hct) -> Option<Hct> {
    const HUE_RADIUS: i32 = 20;
    // Neutral scenes and very small images keep the original palette scoring.
    if source.chroma() < 8.0 || image.width().min(image.height()) < 24 {
        return None;
    }
    let source_hue = source.hue().round() as i32 % 360;
    let cool_source = (180..=285).contains(&source_hue) && source.chroma() >= 30.0;
    let (width, height) = image.dimensions();
    let (border_x, border_y) = (width / 12, height / 12);
    let mut background = [HueBand::default(); 360];
    let mut foreground = [HueBand::default(); 360];
    let mut source_halves = [0; 2];
    let mut pastel_halves = [[HueBand::default(); 360]; 2];
    let (mut total, mut border_total) = (0_u32, 0_u32);
    for y in (0..height).step_by(2) {
        for x in (0..width).step_by(2) {
            let border =
                x < border_x || x >= width - border_x || y < border_y || y >= height - border_y;
            total += 1;
            border_total += u32::from(border);
            let rgb = image.get_pixel(x, y).0;
            let [red, green, blue] = rgb;
            let color = Hct::from_argb(Argb::from_rgb(red, green, blue));
            if color.chroma() < 8.0 {
                continue;
            }
            let eligible = color.chroma() >= 14.0 && color.tone() >= 40.0;
            let hue = color.hue().round() as i32 % 360;
            let half = usize::from(y >= height / 2);
            let pastel =
                cool_source && color.tone() >= 80.0 && (10.0..=36.0).contains(&color.chroma());
            if cool_source && hue_distance(hue, source_hue) <= 30 {
                source_halves[half] += 1;
            }
            for neighbor in hue - HUE_RADIUS..=hue + HUE_RADIUS {
                let bin = neighbor.rem_euclid(360) as usize;
                background[bin].add(color, rgb, border);
                if eligible {
                    foreground[bin].add(color, rgb, border);
                }
                if pastel {
                    pastel_halves[half][bin].add(color, rgb, border);
                }
            }
        }
    }

    if let Some(color) = pastel_ground(&pastel_halves, source_halves, total, source_hue) {
        return Some(color);
    }

    let (border_hue, backdrop) = background
        .iter()
        .enumerate()
        .filter(|(hue, _)| hue_distance(*hue as i32, source_hue) <= HUE_RADIUS)
        .max_by_key(|(_, band)| (band.border, band.count))?;
    let coverage = |band: &HueBand| f64::from(band.count) / f64::from(total);
    let border_coverage = |band: &HueBand| f64::from(band.border) / f64::from(border_total);
    let backdrop_coverage = coverage(backdrop);
    let backdrop_border = border_coverage(backdrop);
    if backdrop_border < 0.75
        || backdrop_border < backdrop_coverage + 0.10
        || backdrop_coverage >= 0.88
    {
        return None;
    }
    let backdrop_tone = backdrop.tone / f64::from(backdrop.count);
    let backdrop_chroma = backdrop.chroma / f64::from(backdrop.count);

    foreground
        .iter()
        .enumerate()
        .filter_map(|(hue, band)| {
            let area = coverage(band);
            let edge = border_coverage(band);
            // Smaller accents need stronger evidence that they belong to the subject.
            let max_edge_ratio = if area < 0.05 { 0.1 } else { 0.5 };
            if hue_distance(hue as i32, border_hue as i32) < 55
                || area < 0.035
                || edge > area * max_edge_ratio
            {
                return None;
            }
            let tone = band.tone / f64::from(band.count);
            let chroma = band.chroma / f64::from(band.count);
            if tone < backdrop_tone + 10.0 && chroma < backdrop_chroma + 16.0 {
                return None;
            }
            let color = band.average();
            if hue_distance(color.hue().round() as i32 % 360, source_hue) < 65 {
                return None;
            }
            // Rank by coverage beyond what would be expected from the frame edges.
            let score = (area - edge) * (chroma / 25.0).clamp(0.8, 1.6);
            Some((color, score))
        })
        .max_by(|(_, left), (_, right)| left.total_cmp(right))
        .map(|(color, _)| DislikeAnalyzer::fix_if_disliked(color))
}

fn pastel_ground(
    [top, bottom]: &[[HueBand; 360]; 2],
    [sky, ground]: [u32; 2],
    total: u32,
    source_hue: i32,
) -> Option<Hct> {
    // A coherent cool upper field can dominate the histogram even when the
    // lower field has a large, contrasting pastel surface of its own.
    if f64::from(sky) < f64::from(total) * 0.34 || ground * 3 > sky {
        return None;
    }
    bottom
        .iter()
        .enumerate()
        .filter(|&(hue, band)| {
            f64::from(band.count) >= f64::from(total) * 0.16
                && top[hue].count * 4 <= band.count
                && hue_distance(hue as i32, source_hue) >= 65
        })
        .max_by_key(|&(_, band)| band.count)
        .map(|(_, band)| band.average())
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

    let coverage = |color: &Hct| {
        let hue = color.hue().round_ties_even() as usize % 360;
        nearby_population[hue] as f64 / total as f64
    };
    let score = |color: &Hct| {
        let chroma_delta = color.chroma() - 48.0;
        let chroma_weight = if chroma_delta < 0.0 { 0.1 } else { 0.3 };
        70.0 * coverage(color) + chroma_delta * chroma_weight
    };
    let rank = |color: &Hct| {
        let least = color.chroma().min(color.tone() / 3.0);
        // Highest integer cutoff strictly below both chroma and one-third tone.
        ((least.ceil() as i32 - 1).min(20), score(color))
    };
    let (seed, _) = colors
        .iter()
        .map(|(color, _)| (*color, rank(color)))
        .max_by(
            |(_, (left_cutoff, left_score)), (_, (right_cutoff, right_score))| {
                left_cutoff
                    .cmp(right_cutoff)
                    .then_with(|| left_score.total_cmp(right_score))
            },
        )?;

    // The tone cutoff occasionally selects a sparse, pale highlight even when
    // much of the image belongs to a genuinely different, saturated hue.
    let seed = if coverage(&seed) < 0.12 {
        colors
            .iter()
            .map(|(color, _)| *color)
            .filter(|color| {
                coverage(color) >= 1.0 / 3.0
                    && color.chroma() >= 40.0
                    && color.tone() >= 42.0
                    && hue_distance(color.hue() as i32, seed.hue() as i32) >= 55
            })
            .max_by(|left, right| score(left).total_cmp(&score(right)))
            .unwrap_or(seed)
    } else {
        seed
    };
    Some(SourceColor {
        color: DislikeAnalyzer::fix_if_disliked(seed),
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
    use image::Rgb;

    #[test]
    fn picks_an_interior_accent_from_a_portrait_with_a_cool_backdrop() {
        for (backdrop, accent) in [
            ([41, 46, 111], [221, 135, 160]),
            ([104, 136, 147], [211, 165, 142]),
        ] {
            let image = RgbImage::from_fn(100, 100, |x, y| {
                if (18..40).contains(&x) && (35..53).contains(&y) {
                    Rgb(accent)
                } else if (10..54).contains(&x) && (24..60).contains(&y) {
                    Rgb([28, 19, 25])
                } else {
                    Rgb(backdrop)
                }
            });
            let selected = source_color(&image, Argb::from_rgb(128, 128, 128));
            assert_eq!(
                selected.color.to_argb(),
                Argb::from_rgb(accent[0], accent[1], accent[2])
            );
        }
    }

    #[test]
    fn retains_the_dominant_hue_for_an_almost_uniform_wallpaper() {
        let image = RgbImage::from_fn(100, 100, |x, y| {
            if (30..50).contains(&x) && (20..70).contains(&y) {
                Rgb([246, 150, 57])
            } else {
                Rgb([28, 46, 96])
            }
        });
        let selected = source_color(&image, Argb::from_rgb(128, 128, 128));
        assert!(selected.dominant);
        assert_eq!(selected.color.to_argb(), Argb::from_rgb(28, 46, 96));
    }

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

    #[test]
    fn a_large_saturated_magenta_area_beats_sparse_pale_blue_highlights() {
        let pink = Argb::from_rgb(249, 20, 127);
        let colors = [
            (pink, 450),
            (Argb::from_rgb(46, 42, 82), 300),
            (Argb::from_rgb(19, 15, 20), 242),
            (Argb::from_rgb(137, 161, 182), 8),
        ];
        let selected = pick_source(colors.into_iter()).unwrap();
        assert!(!selected.dominant);
        assert_eq!(selected.color.to_argb(), pink);
    }

    #[test]
    fn a_separate_pastel_ground_can_set_the_accent_below_a_blue_sky() {
        let sky = [56, 158, 225];
        let sand = [247, 214, 224];
        let image = RgbImage::from_fn(100, 100, |x, y| {
            if y >= 55 && !(40..60).contains(&x) {
                Rgb(sand)
            } else {
                Rgb(sky)
            }
        });
        let selected = source_color(&image, Argb::from_rgb(128, 128, 128));
        assert_eq!(
            selected.color.to_argb(),
            Argb::from_rgb(sand[0], sand[1], sand[2])
        );

        let scattered =
            RgbImage::from_fn(100, 100, |x, _| if x < 32 { Rgb(sand) } else { Rgb(sky) });
        let selected = source_color(&scattered, Argb::from_rgb(128, 128, 128));
        assert_eq!(
            selected.color.to_argb(),
            Argb::from_rgb(sky[0], sky[1], sky[2])
        );
    }
}
