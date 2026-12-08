use std::path::PathBuf;

use amane::{
    Blend, Center, Color, Column, End, Image, Rectangle, Row, Size, Start, Text, Weight, Widget,
};

use super::{FieldState, password_form};
use crate::image_preview;
use crate::material::{self, icon, shape, space, type_size};
use crate::rail_clock::RailClock;
use crate::theme::ThemeColors;

const MAX_PORTRAIT: f32 = 240.0;

pub(super) struct LockLayout {
    pub(super) width: f32,
    height_budget: f32,
    scale: f32,
}

impl LockLayout {
    pub(super) fn new(monitor_width: f32, monitor_height: f32) -> Self {
        let available = (monitor_width - 2.0 * (space::XL + space::LG)).max(0.0);
        Self {
            width: available.min(320.0),
            height_budget: (monitor_height - 2.0 * space::LG).max(0.0),
            scale: (monitor_height / 760.0).clamp(0.28, 1.0),
        }
    }

    pub(super) fn content(
        &self,
        clock: &RailClock,
        portrait: Option<PathBuf>,
        field: FieldState,
        theme: ThemeColors,
    ) -> Column {
        let gap = ((space::XL + space::SM) * self.scale).max(space::SM);
        let clock = clock_display(clock, self.width, self.scale, theme);
        let account = password_form(self.width, theme, field);
        let clock_height = fixed_height(&clock);
        let account_height = fixed_height(&account);
        let portrait_size = (MAX_PORTRAIT * self.scale)
            .min(self.width)
            .min((self.height_budget - clock_height - account_height - 2.0 * gap).max(1.0));

        // Balance the space above and below the portrait whenever it fits.
        let taller_wing = clock_height.max(account_height);
        let balanced =
            taller_wing.min(self.height_budget - portrait_size - 2.0 * gap - taller_wing);
        let clock_slot = Rectangle::new()
            .width(self.width)
            .height(clock_height.max(balanced))
            .align_child(Center, End)
            .child(clock);
        let account_slot = Rectangle::new()
            .width(self.width)
            .height(account_height.max(balanced))
            .align_child(Center, Start)
            .child(account);

        Column::new(vec![
            Box::new(clock_slot),
            Box::new(portrait_view(portrait, portrait_size, theme)),
            Box::new(account_slot),
        ])
        .width(self.width)
        .gap(gap)
        .align(Center)
    }
}

pub(super) fn fixed_height(widget: &impl Widget) -> f32 {
    match widget.height() {
        Size::Fixed(height) => height,
        Size::Parent => 0.0,
    }
}

fn clock_display(clock: &RailClock, width: f32, scale: f32, theme: ThemeColors) -> Row {
    let (hours, minutes) = clock.time.split_once(':').unwrap_or(("--", "--"));
    let hours_size = (type_size::DISPLAY_LARGE * 1.75 * scale).min(width / 3.5);
    let minutes_size = hours_size * 0.58;
    let date_color = Color::blend(theme.text, theme.secondary, 0.3);
    let separator_color = Color::blend(theme.outline, theme.accent, 0.35);
    Row::new(vec![
        Box::new(
            Text::new(hours)
                .font(material::FONT_BODY)
                .size(hours_size)
                .weight(Weight::SemiBold)
                .color(theme.accent),
        ),
        Box::new(
            Rectangle::new()
                .width(1.0)
                .height(hours_size * 0.60)
                .fill(separator_color),
        ),
        Box::new(
            Column::new(vec![
                Box::new(
                    Text::new(minutes)
                        .font(material::FONT_BODY)
                        .size(minutes_size)
                        .weight(Weight::Medium)
                        .color(theme.secondary),
                ),
                Box::new(
                    Text::new(&clock.day_month)
                        .font(material::FONT_BODY)
                        .size(type_size::LABEL_LARGE)
                        .color(date_color),
                ),
            ])
            .align(Start),
        ),
    ])
    .gap(space::MD)
    .align(Center)
}

fn portrait_view(path: Option<PathBuf>, size: f32, theme: ThemeColors) -> Rectangle {
    let tile = Rectangle::new()
        .width(size)
        .height(size)
        .radius(shape::FULL);
    if let Some(path) = path {
        tile.fill(image_preview::thumbnail(Image::cover(path), size, size))
    } else {
        tile.fill(theme.secondary_container)
            .align_child(Center, Center)
            .child(material::icon(
                icon::PERSON,
                size * 0.36,
                theme.on_secondary_container,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_layout_fits_desktop_and_compact_displays() {
        let clock = RailClock {
            day_month: "05 DEZ".to_owned(),
            time: "23:59".to_owned(),
        };
        let field = FieldState {
            checking: false,
            show_error: false,
            emphasis: 0.0,
            error: 0.0,
            verification: 0.0,
        };
        let theme = crate::theme::Theme::snapshot();
        for (width, height) in [
            (1920.0, 1080.0),
            (800.0, 360.0),
            (480.0, 360.0),
            (360.0, 320.0),
        ] {
            let layout = LockLayout::new(width, height);
            let center = layout.content(&clock, None, field, theme);
            assert!(layout.width + 2.0 * (space::XL + space::LG) <= width);
            let panel_height = fixed_height(&center) + 2.0 * space::LG;
            assert!(
                panel_height <= height + 0.001,
                "panel height {panel_height} exceeds a {width} × {height} display",
            );
        }
    }
}
