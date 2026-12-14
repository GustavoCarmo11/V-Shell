use std::path::PathBuf;

use amane::{
    Center, Column, End, Image, Parent, Rectangle, Size, Stack, Start, Text, Weight, Widget,
};

use super::{FieldState, fit_line, media, password_form, power};
use crate::image_preview;
use crate::material::{self, icon, shape, space, type_size};
use crate::rail_clock::RailClock;
use crate::theme::ThemeColors;

const ACCOUNT_WIDTH: f32 = 320.0;
const MAX_PORTRAIT: f32 = 152.0;

pub(super) struct LockLayout {
    width: f32,
    height: f32,
    side_width: f32,
    account_width: f32,
    inset: f32,
}

impl LockLayout {
    pub(super) fn new(width: f32, height: f32) -> Self {
        let inset = (width * 0.075).clamp(space::LG, 136.0);
        let available = (width - 2.0 * inset).max(1.0);
        let account_width = available.min(ACCOUNT_WIDTH);
        let side_width = (available - account_width) * 0.5 - space::XL;
        Self {
            width,
            height,
            side_width,
            account_width,
            inset,
        }
    }

    fn wide(&self) -> bool {
        self.side_width >= media::MIN_WIDTH && self.height >= 340.0
    }

    pub(super) fn content(
        &self,
        clock: &RailClock,
        user: &str,
        portrait: Option<PathBuf>,
        field: FieldState,
        theme: ThemeColors,
    ) -> Stack {
        let bottom_inset = space::LG;
        let reserved = power::HEIGHT + space::MD + bottom_inset;
        let body_top = if self.wide() { reserved } else { space::LG };
        let body_height = (self.height - reserved - body_top).max(1.0);
        let width = self.width - 2.0 * self.inset;
        let body = if self.wide() {
            self.wide_body(width, body_height, clock, user, portrait, field, theme)
        } else {
            self.compact_body(body_height, clock, user, portrait, field, theme)
        };
        Stack::new(vec![
            Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(body_height)
                    .translate(0.0, body_top)
                    .align_child(Center, Center)
                    .child(body),
            ),
            Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(Parent)
                    .padding(amane::Padding {
                        bottom: bottom_inset,
                        ..Default::default()
                    })
                    .align_child(Center, End)
                    .child(power::view(self.account_width, theme)),
            ),
        ])
        .width(self.width)
        .height(self.height)
    }

    fn wide_body(
        &self,
        width: f32,
        height: f32,
        clock: &RailClock,
        user: &str,
        portrait: Option<PathBuf>,
        field: FieldState,
        theme: ThemeColors,
    ) -> Stack {
        let clock = clock_display(
            clock,
            self.side_width,
            type_size::DISPLAY_LARGE * 1.15,
            theme,
        );
        let account = account_view(self.account_width, height, user, portrait, field, theme);
        let mut layers = vec![
            Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(Parent)
                    .align_child(Start, Center)
                    .child(clock),
            ) as Box<dyn Widget>,
            Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(Parent)
                    .align_child(Center, Center)
                    .child(account),
            ),
        ];
        if let Some(player) = media::view(self.side_width.min(380.0), theme) {
            layers.push(Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(Parent)
                    .align_child(End, Center)
                    .child(player),
            ));
        }
        Stack::new(layers).width(width).height(height)
    }

    fn compact_body(
        &self,
        height: f32,
        clock: &RailClock,
        user: &str,
        portrait: Option<PathBuf>,
        field: FieldState,
        theme: ThemeColors,
    ) -> Stack {
        let clock = clock_display(clock, self.account_width, type_size::DISPLAY_SMALL, theme);
        let player = if height >= 342.0 && self.account_width >= media::MIN_WIDTH {
            media::view(self.account_width, theme)
        } else {
            None
        };
        let media_height = player
            .as_ref()
            .map_or(0.0, |card| fixed_height(card) + space::SM);
        let account = account_view(
            self.account_width,
            height - fixed_height(&clock) - space::SM - media_height,
            user,
            portrait,
            field,
            theme,
        );
        let mut rows = vec![Box::new(clock) as Box<dyn Widget>, Box::new(account)];
        if let Some(player) = player {
            rows.push(Box::new(player));
        }
        Stack::new(vec![Box::new(
            Column::new(rows)
                .width(self.account_width)
                .gap(space::SM)
                .align(Center),
        )])
        .width(self.account_width)
    }
}

pub(super) fn fixed_height(widget: &impl Widget) -> f32 {
    match widget.height() {
        Size::Fixed(height) => height,
        Size::Parent => 0.0,
    }
}

fn clock_display(clock: &RailClock, width: f32, size: f32, theme: ThemeColors) -> Column {
    let alignment: amane::Align = if size > type_size::DISPLAY_SMALL {
        Start.into()
    } else {
        Center.into()
    };
    let date = if clock.long_date.is_empty() {
        &clock.day_month
    } else {
        &clock.long_date
    };
    Column::new(vec![
        Box::new(fit_line(
            Text::new(&clock.time)
                .size(size.min(width * 0.32))
                .color(theme.accent),
            width,
        )),
        Box::new(fit_line(
            Text::new(date)
                .size(type_size::TITLE_MEDIUM)
                .weight(Weight::Medium)
                .color(theme.text),
            width,
        )),
    ])
    .width(width)
    .gap(space::XS)
    .align(alignment)
}

fn account_view(
    width: f32,
    height: f32,
    user: &str,
    portrait: Option<PathBuf>,
    field: FieldState,
    theme: ThemeColors,
) -> Column {
    let form = password_form(width, theme, field);
    let username = fit_line(
        Text::new(user)
            .size(type_size::TITLE_LARGE)
            .weight(Weight::Medium)
            .color(theme.text),
        width,
    );
    let portrait_size = (height - fixed_height(&form) - fixed_height(&username) - 2.0 * space::MD)
        .min(width)
        .min(MAX_PORTRAIT);
    let mut rows: Vec<Box<dyn Widget>> = Vec::new();
    if portrait_size >= material::component::ICON_BUTTON {
        rows.push(Box::new(portrait_view(portrait, portrait_size, theme)));
    }
    rows.push(Box::new(username));
    rows.push(Box::new(form));
    Column::new(rows).width(width).gap(space::MD).align(Center)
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
                size * 0.38,
                theme.on_secondary_container,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_columns_leave_room_for_the_centered_account() {
        let narrow = LockLayout::new(800.0, 360.0);
        assert!(!narrow.wide());
        for width in [1280.0, 1920.0] {
            let layout = LockLayout::new(width, 720.0);
            assert!(layout.wide());
            let center_left = (width - layout.account_width) * 0.5;
            assert!((layout.inset + layout.side_width + space::XL - center_left).abs() < 0.01);
        }
    }

    #[test]
    fn compact_account_and_clock_fit_above_the_power_buttons() {
        let clock = RailClock {
            day_month: "14 DEZ".to_owned(),
            long_date: "Segunda-feira, 14 de dezembro".to_owned(),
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
        for (width, height) in [(360.0, 320.0), (480.0, 360.0), (800.0, 360.0)] {
            let layout = LockLayout::new(width, height);
            let body_height = height - power::HEIGHT - 2.0 * space::LG - space::MD;
            let body = layout.compact_body(body_height, &clock, "Usuário", None, field, theme);
            assert!(fixed_height(&body) <= body_height);
        }
    }
}
