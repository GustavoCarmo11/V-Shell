// Material 3 Cookie4Sided and Cookie6Sided vector geometry.
//
// The Bézier paths are generated from the official AndroidX Material 3 shape
// definitions (MaterialShapes.kt) and androidx.graphics-shapes RoundedPolygon
// implementation. Static vector data keeps Android/Compose out of this Rust shell.
//
// Upstream: https://android.googlesource.com/platform/frameworks/support/
// MaterialShapes.kt: Copyright 2024 The Android Open Source Project.
// RoundedPolygon/Cubic: Copyright 2022 The Android Open Source Project.
// Licensed under the Apache License, Version 2.0.

use std::f32::consts::{FRAC_PI_2, TAU};

use amane::{Canvas, Color, Path, Shape};

const COOKIE4_START: [f32; 2] = [0.918609930, 0.621309279];
const COOKIE6_START: [f32; 2] = [0.770333088, 0.850117729];

// [control1.x, control1.y, control2.x, control2.y, end.x, end.y].
// Degenerate curves/edges are omitted; all remaining cubic segments are unchanged.
const COOKIE4: [[f32; 6]; 16] = [
    [
        1.000000000,
        0.809093265,
        0.809731196,
        0.999674084,
        0.621814103,
        0.918591811,
    ],
    [
        0.608214125,
        0.912723707,
        0.594614148,
        0.906855602,
        0.581014170,
        0.900987498,
    ],
    [
        0.529318164,
        0.878681758,
        0.470702603,
        0.878729780,
        0.419043214,
        0.901120194,
    ],
    [
        0.405592383,
        0.906950106,
        0.392141552,
        0.912780018,
        0.378690721,
        0.918609930,
    ],
    [
        0.190906735,
        1.000000000,
        0.000325916,
        0.809731196,
        0.081408189,
        0.621814103,
    ],
    [
        0.087276293,
        0.608214125,
        0.093144398,
        0.594614148,
        0.099012502,
        0.581014170,
    ],
    [
        0.121318242,
        0.529318164,
        0.121270220,
        0.470702603,
        0.098879806,
        0.419043214,
    ],
    [
        0.093049894,
        0.405592383,
        0.087219982,
        0.392141552,
        0.081390070,
        0.378690721,
    ],
    [
        0.000000000,
        0.190906735,
        0.190268804,
        0.000325916,
        0.378185897,
        0.081408189,
    ],
    [
        0.391785875,
        0.087276293,
        0.405385852,
        0.093144398,
        0.418985830,
        0.099012502,
    ],
    [
        0.470681836,
        0.121318242,
        0.529297397,
        0.121270220,
        0.580956786,
        0.098879806,
    ],
    [
        0.594407617,
        0.093049894,
        0.607858448,
        0.087219982,
        0.621309279,
        0.081390070,
    ],
    [
        0.809093265,
        -0.000000000,
        0.999674084,
        0.190268804,
        0.918591811,
        0.378185897,
    ],
    [
        0.912723707,
        0.391785875,
        0.906855602,
        0.405385852,
        0.900987498,
        0.418985830,
    ],
    [
        0.878681758,
        0.470681836,
        0.878729780,
        0.529297397,
        0.901120194,
        0.580956786,
    ],
    [
        0.906950106,
        0.594407617,
        0.912780018,
        0.607858448,
        0.918609930,
        0.621309279,
    ],
];

const COOKIE6: [[f32; 6]; 18] = [
    [
        0.732595506,
        0.860899924,
        0.698083372,
        0.880784998,
        0.669828889,
        0.908025868,
    ],
    [
        0.669329425,
        0.908507414,
        0.668829961,
        0.908988960,
        0.668330497,
        0.909470506,
    ],
    [
        0.574432463,
        1.000000000,
        0.425694086,
        0.999868973,
        0.331955696,
        0.909174187,
    ],
    [
        0.303749250,
        0.881883579,
        0.269272204,
        0.861937732,
        0.231553677,
        0.851089066,
    ],
    [
        0.230886914,
        0.850897290,
        0.230220151,
        0.850705515,
        0.229553388,
        0.850513739,
    ],
    [
        0.104203530,
        0.814460404,
        0.029947813,
        0.685583677,
        0.061622608,
        0.559056457,
    ],
    [
        0.071153744,
        0.520983655,
        0.071188832,
        0.481152733,
        0.061724789,
        0.443063198,
    ],
    [
        0.061557490,
        0.442389876,
        0.061390190,
        0.441716555,
        0.061222891,
        0.441043234,
    ],
    [
        0.029771066,
        0.314460404,
        0.104253728,
        0.185714704,
        0.229666912,
        0.149882271,
    ],
    [
        0.267404494,
        0.139100076,
        0.301916628,
        0.119215002,
        0.330171111,
        0.091974132,
    ],
    [
        0.330670575,
        0.091492586,
        0.331170039,
        0.091011040,
        0.331669503,
        0.090529494,
    ],
    [
        0.425567537,
        0.000000000,
        0.574305914,
        0.000131027,
        0.668044304,
        0.090825813,
    ],
    [
        0.696250750,
        0.118116421,
        0.730727796,
        0.138062268,
        0.768446323,
        0.148910934,
    ],
    [
        0.769113086,
        0.149102710,
        0.769779849,
        0.149294485,
        0.770446612,
        0.149486261,
    ],
    [
        0.895796470,
        0.185539596,
        0.970052187,
        0.314416323,
        0.938377392,
        0.440943543,
    ],
    [
        0.928846256,
        0.479016345,
        0.928811168,
        0.518847267,
        0.938275211,
        0.556936802,
    ],
    [
        0.938442510,
        0.557610124,
        0.938609810,
        0.558283445,
        0.938777109,
        0.558956766,
    ],
    [
        0.970228934,
        0.685539596,
        0.895746272,
        0.814285296,
        0.770333088,
        0.850117729,
    ],
];

/// Draws the official Material 3 Cookie4Sided (4) or Cookie6Sided (6) path.
pub fn cookie_canvas(size: f32, sides: usize, fill: Color) -> Canvas {
    let (start, segments): (&[f32; 2], &[[f32; 6]]) = if sides == 4 {
        (&COOKIE4_START, &COOKIE4)
    } else {
        (&COOKIE6_START, &COOKIE6)
    };

    let mut path = Path::new().move_to(start[0] * size, start[1] * size);

    for segment in segments {
        path = path.cubic_to(
            segment[0] * size,
            segment[1] * size,
            segment[2] * size,
            segment[3] * size,
            segment[4] * size,
            segment[5] * size,
        );
    }

    let path = path.close().fill(fill);

    Canvas::new()
        .width(size)
        .height(size)
        .shapes(vec![Box::new(path)])
}

// Sample each outline clockwise so corresponding points can move continuously
// between shapes with different numbers of Bézier segments.
const OUTLINE_POINTS: usize = 144;
type Outline = [[f32; 2]; OUTLINE_POINTS];

fn cookie_outline(start: [f32; 2], segments: &[[f32; 6]]) -> Outline {
    std::array::from_fn(|i| {
        let position = i as f32 * segments.len() as f32 / OUTLINE_POINTS as f32;
        let index = position as usize;
        let t = position.fract();
        let u = 1.0 - t;
        let curve = segments[index];
        let previous = if index == 0 {
            start
        } else {
            [segments[index - 1][4], segments[index - 1][5]]
        };
        std::array::from_fn(|axis| {
            u * u * u * previous[axis]
                + 3.0 * u * u * t * curve[axis]
                + 3.0 * u * t * t * curve[axis + 2]
                + t * t * t * curve[axis + 4]
                - 0.5
        })
    })
}

fn loading_outlines() -> &'static [Outline; 3] {
    static SHAPES: std::sync::OnceLock<[Outline; 3]> = std::sync::OnceLock::new();
    SHAPES.get_or_init(|| {
        let circle = std::array::from_fn(|i| {
            let angle = (COOKIE4_START[1] - 0.5).atan2(COOKIE4_START[0] - 0.5)
                + std::f32::consts::TAU * i as f32 / OUTLINE_POINTS as f32;
            [0.5 * angle.cos(), 0.5 * angle.sin()]
        });
        [
            circle,
            cookie_outline(COOKIE4_START, &COOKIE4),
            cookie_outline(COOKIE6_START, &COOKIE6),
        ]
    })
}

/// Uncontained indeterminate indicator. Call only while visible work is pending.
pub fn loading_indicator(fill: Color) -> Canvas {
    loading_indicator_at(48.0, fill)
}

pub fn compact_loading_indicator(fill: Color) -> Canvas {
    loading_indicator_at(crate::material::component::ICON, fill)
}

fn loading_indicator_at(bounds: f32, fill: Color) -> Canvas {
    use std::{sync::OnceLock, time::Instant};
    const SHAPE_MS: u128 = 650;
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let shapes = loading_outlines();
    let elapsed = EPOCH.get_or_init(Instant::now).elapsed().as_millis();
    let phase = (elapsed % (SHAPE_MS * shapes.len() as u128)) as f32 / SHAPE_MS as f32;
    let from = phase as usize;
    let to = (from + 1) % shapes.len();
    let t = phase.fract();
    let mix = t * t * (3.0 - 2.0 * t);
    let (sin, cos) = (phase * std::f32::consts::TAU / shapes.len() as f32).sin_cos();
    let size = (38.0 / 48.0) * bounds;

    let mut path = Path::new();
    for (i, (a, b)) in shapes[from].iter().zip(&shapes[to]).enumerate() {
        let x = a[0] + mix * (b[0] - a[0]);
        let y = a[1] + mix * (b[1] - a[1]);
        let px = bounds * 0.5 + size * (cos * x - sin * y);
        let py = bounds * 0.5 + size * (sin * x + cos * y);
        path = if i == 0 {
            path.move_to(px, py)
        } else {
            path.line_to(px, py)
        };
    }
    amane::request_frame();
    Canvas::new()
        .width(bounds)
        .height(bounds)
        .shapes(vec![Box::new(path.close().fill(fill))])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_contours_keep_their_winding_and_fit_through_each_morph() {
        let shapes = loading_outlines();
        for (from, to) in shapes.iter().zip(shapes.iter().cycle().skip(1)) {
            for step in 0..=10 {
                let mix = step as f32 / 10.0;
                let points: Outline = std::array::from_fn(|i| {
                    std::array::from_fn(|axis| from[i][axis] + mix * (to[i][axis] - from[i][axis]))
                });
                for ([x, y], [nx, ny]) in points.iter().zip(points.iter().cycle().skip(1)) {
                    assert!(x.hypot(*y) * 38.0 < 24.0);
                    assert!(x * ny - y * nx > 0.0);
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExpressiveShape {
    Cookie4Sided,
    Cookie7Sided,
    VerySunny,
    SoftBurst,
}

/// Rounded contours based on the Material 3 vertex and rounding parameters in MaterialShapes.kt.
pub fn expressive_canvas(size: f32, shape: ExpressiveShape, fill: Color) -> Canvas {
    match shape {
        ExpressiveShape::Cookie4Sided => cookie_canvas(size, 4, fill),
        ExpressiveShape::Cookie7Sided => {
            let vertices = star_vertices::<14>(0.75, -FRAC_PI_2);
            rounded_polygon_canvas(size, &vertices, 0.5, fill)
        }
        ExpressiveShape::VerySunny => {
            repeated_polygon_canvas(size, [(0.0, 0.58), (-0.142, 0.343)], 8, 0.085, fill)
        }
        ExpressiveShape::SoftBurst => {
            repeated_polygon_canvas(size, [(-0.307, -0.223), (-0.324, -0.445)], 10, 0.053, fill)
        }
    }
}

pub fn sunny_canvas(size: f32, fill: Color) -> Canvas {
    rounded_polygon_canvas(size, &star_vertices::<16>(0.8, 0.0), 0.15, fill)
}

fn star_vertices<const N: usize>(inner: f32, rotation: f32) -> [(f32, f32); N] {
    std::array::from_fn(|index| {
        let (sin, cos) = (rotation + index as f32 * TAU / N as f32).sin_cos();
        let radius = if index % 2 == 0 { 1.0 } else { inner };
        (cos * radius, sin * radius)
    })
}

fn repeated_polygon_canvas(
    size: f32,
    sector: [(f32, f32); 2],
    repeats: usize,
    rounding: f32,
    fill: Color,
) -> Canvas {
    let radius = sector[0]
        .0
        .hypot(sector[0].1)
        .max(sector[1].0.hypot(sector[1].1));
    let vertices: Vec<_> = (0..repeats)
        .flat_map(|index| {
            let (sin, cos) = (index as f32 * TAU / repeats as f32).sin_cos();
            sector.map(|(x, y)| ((cos * x - sin * y) / radius, (sin * x + cos * y) / radius))
        })
        .collect();
    rounded_polygon_canvas(size, &vertices, rounding / radius, fill)
}

fn rounded_polygon_canvas(
    size: f32,
    vertices: &[(f32, f32)],
    rounding: f32,
    fill: Color,
) -> Canvas {
    let project = |x: f32| (x + 1.0) * size * 0.5;
    let mut path = Path::new();
    for (i, &(x, y)) in vertices.iter().enumerate() {
        let count = vertices.len();
        let (px, py) = vertices[(i + count - 1) % count];
        let (nx, ny) = vertices[(i + 1) % count];
        let tangent = |dx: f32, dy: f32| {
            let length = dx.hypot(dy);
            (dx / length, dy / length, length)
        };
        let (ux, uy, prev_len) = tangent(x - px, y - py);
        let (vx, vy, next_len) = tangent(nx - x, ny - y);
        let turn = (ux * vx + uy * vy).clamp(-1.0, 1.0).acos();
        let tangent_length = (turn * 0.5).tan();
        let cut = (rounding * tangent_length).min(prev_len.min(next_len) * 0.5);
        let handle = (4.0 / 3.0) * (cut / tangent_length) * (turn * 0.25).tan();
        let (ax, ay) = (x - ux * cut, y - uy * cut);
        let (bx, by) = (x + vx * cut, y + vy * cut);
        path = if i == 0 {
            path.move_to(project(ax), project(ay))
        } else {
            path.line_to(project(ax), project(ay))
        };
        path = path.cubic_to(
            project(ax + ux * handle),
            project(ay + uy * handle),
            project(bx - vx * handle),
            project(by - vy * handle),
            project(bx),
            project(by),
        );
    }
    Canvas::new()
        .width(size)
        .height(size)
        .shapes(vec![Box::new(path.close().fill(fill))])
}
