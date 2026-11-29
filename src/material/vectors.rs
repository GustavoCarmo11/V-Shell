use amane::{Canvas, Color, Path, Rectangle, Shape};

const VIEWBOX: f32 = 24.0;

/// The exact Material Icons Round star_rate outline supplied for the rail.
pub fn star_rate(size: f32, color: Color) -> Rectangle {
    let outline = Path::new()
        .move_to(14.43, 10.0)
        .line_to(12.96, 5.16)
        .cubic_to(12.67, 4.21, 11.33, 4.21, 11.05, 5.16)
        .line_to(9.57, 10.0)
        .line_to(5.12, 10.0)
        .cubic_to(4.15, 10.0, 3.75, 11.25, 4.54, 11.81)
        .line_to(8.18, 14.41)
        .line_to(6.75, 19.02)
        .cubic_to(6.46, 19.95, 7.54, 20.70, 8.31, 20.11)
        .line_to(12.0, 17.31)
        .line_to(15.69, 20.12)
        .cubic_to(16.46, 20.71, 17.54, 19.96, 17.25, 19.03)
        .line_to(15.82, 14.42)
        .line_to(19.46, 11.82)
        .cubic_to(20.25, 11.25, 19.85, 10.01, 18.88, 10.01)
        .line_to(14.43, 10.01)
        .close();
    vector(outline, size, color)
}

/// Material Icons Round power_settings_new, Google, Apache-2.0.
/// https://github.com/google/material-design-icons/blob/master/src/action/power_settings_new/materialiconsround/24px.svg
pub fn power_settings_new(size: f32, color: Color) -> Rectangle {
    let outline = Path::new()
        .move_to(12.0, 3.0)
        .cubic_to(11.45, 3.0, 11.0, 3.45, 11.0, 4.0)
        .line_to(11.0, 12.0)
        .cubic_to(11.0, 12.55, 11.45, 13.0, 12.0, 13.0)
        .cubic_to(12.55, 13.0, 13.0, 12.55, 13.0, 12.0)
        .line_to(13.0, 4.0)
        .cubic_to(13.0, 3.45, 12.55, 3.0, 12.0, 3.0)
        .close()
        .move_to(17.14, 5.86)
        .cubic_to(16.75, 6.25, 16.76, 6.86, 17.13, 7.25)
        .cubic_to(18.26, 8.45, 18.96, 10.05, 19.0, 11.82)
        .cubic_to(19.09, 15.65, 15.92, 18.95, 12.09, 18.99)
        .cubic_to(8.18, 19.05, 5.0, 15.9, 5.0, 12.0)
        .cubic_to(5.0, 10.16, 5.71, 8.49, 6.87, 7.24)
        .cubic_to(7.24, 6.85, 7.24, 6.24, 6.86, 5.86)
        .cubic_to(6.46, 5.46, 5.81, 5.47, 5.43, 5.88)
        .cubic_to(3.98, 7.42, 3.07, 9.47, 3.0, 11.74)
        .cubic_to(2.86, 16.62, 6.83, 20.84, 11.71, 20.99)
        .cubic_to(16.81, 21.15, 21.0, 17.06, 21.0, 11.99)
        .cubic_to(21.0, 9.62, 20.08, 7.48, 18.58, 5.88)
        .cubic_to(18.2, 5.47, 17.54, 5.46, 17.14, 5.86)
        .close();
    vector(outline, size, color)
}

fn vector(outline: Path, size: f32, color: Color) -> Rectangle {
    Rectangle::new()
        .width(VIEWBOX)
        .height(VIEWBOX)
        .fill(Color::TRANSPARENT)
        .scale(size / VIEWBOX)
        .child(
            Canvas::new()
                .width(VIEWBOX)
                .height(VIEWBOX)
                .shapes(vec![Box::new(outline.fill(color))]),
        )
}
