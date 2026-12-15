use std::path::PathBuf;

use amane::{
    Center, Column, End, Image, Padding, Parent, Rectangle, Size, Stack, Text, Weight, Widget,
};

use super::{FieldState, fit_line, password_form, power};
use crate::image_preview;
use crate::material::{self, icon, shape, space, type_size};
use crate::rail_clock::RailClock;
use crate::theme::ThemeColors;

const ACCOUNT_WIDTH: f32 = 320.0;
const MAX_PORTRAIT: f32 = 272.0;
const BODY_TOP: f32 = space::LG;
const BOTTOM_INSET: f32 = space::LG;
const POWER_GAP: f32 = space::LG;
const PASSWORD_EXTRA_GAP: f32 = 2.0 * space::XL;

pub(super) struct LockLayout {
    width: f32,
    height: f32,
    account_width: f32,
}

impl LockLayout {
    pub(super) fn new(width: f32, height: f32) -> Self {
        let inset = (width * 0.075).clamp(space::LG, 136.0);
        let available = (width - 2.0 * inset).max(1.0);
        let account_width = available.min(ACCOUNT_WIDTH);
        Self {
            width,
            height,
            account_width,
        }
    }

    fn body_height(&self) -> f32 {
        (self.height - BODY_TOP - power::HEIGHT - POWER_GAP - BOTTOM_INSET).max(1.0)
    }

    pub(super) fn content(
        &self,
        clock: &RailClock,
        user: &str,
        portrait: Option<PathBuf>,
        field: FieldState,
        theme: ThemeColors,
    ) -> Stack {
        let body_height = self.body_height();
        let body = account_view(
            self.account_width,
            body_height,
            clock,
            user,
            portrait,
            field,
            theme,
        );
        Stack::new(vec![
            Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(body_height)
                    .translate(0.0, BODY_TOP)
                    .align_child(Center, Center)
                    .child(body),
            ),
            Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(Parent)
                    .padding(Padding {
                        bottom: BOTTOM_INSET,
                        ..Default::default()
                    })
                    .align_child(Center, End)
                    .child(power::view(self.account_width, theme)),
            ),
        ])
        .width(self.width)
        .height(self.height)
    }
}

pub(super) fn fixed_height(widget: &impl Widget) -> f32 {
    match widget.height() {
        Size::Fixed(height) => height,
        Size::Parent => 0.0,
    }
}

fn clock_display(
    clock: &RailClock,
    width: f32,
    time_size: f32,
    date_size: f32,
    theme: ThemeColors,
) -> Column {
    let date = if clock.long_date.is_empty() {
        &clock.day_month
    } else {
        &clock.long_date
    };
    let date = Text::new(date)
        .size(date_size)
        .weight(Weight::Medium)
        .color(theme.text);
    let date = match date.width() {
        Size::Fixed(measured) if measured > width => {
            date.size((date_size * width / measured).max(type_size::TITLE_MEDIUM))
        }
        _ => date,
    };
    Column::new(vec![
        Box::new(fit_line(
            Text::new(&clock.time)
                .size(time_size.min(width * 0.32))
                .color(theme.accent),
            width,
        )),
        Box::new(fit_line(date, width)),
    ])
    .width(width)
    .gap(space::SM)
    .align(Center)
}

fn account_view(
    width: f32,
    height: f32,
    clock: &RailClock,
    user: &str,
    portrait: Option<PathBuf>,
    field: FieldState,
    theme: ThemeColors,
) -> Column {
    let form = password_form(width, theme, field);
    let form_height = fixed_height(&form);
    let username = fit_line(
        Text::new(user)
            .size(type_size::TITLE_LARGE)
            .weight(Weight::Medium)
            .color(theme.text),
        width,
    );
    let (time_size, date_size) = if height >= 450.0 {
        (type_size::DISPLAY_LARGE + space::LG, type_size::TITLE_LARGE)
    } else {
        (type_size::DISPLAY_SMALL, type_size::TITLE_MEDIUM)
    };
    let clock = clock_display(clock, width, time_size, date_size, theme);
    let remaining =
        (height - fixed_height(&clock) - form_height - fixed_height(&username)).max(0.0);
    let min_portrait = material::component::ICON_BUTTON;
    let portrait_gap = ((remaining - min_portrait) / 3.0).clamp(space::MD, space::XL);
    let portrait_room = remaining - 3.0 * portrait_gap;
    let portrait_size = portrait_room.min(width).min(MAX_PORTRAIT);
    let mut rows: Vec<Box<dyn Widget>> = vec![Box::new(clock)];
    let (gap, extra_room) = if portrait_size >= min_portrait {
        rows.push(Box::new(portrait_view(portrait, portrait_size, theme)));
        (portrait_gap, portrait_room - portrait_size)
    } else {
        let gap = (remaining / 2.0).min(space::XL);
        (gap, remaining - 2.0 * gap)
    };
    let password_gap = extra_room.min(PASSWORD_EXTRA_GAP);
    rows.push(Box::new(username));
    rows.push(Box::new(
        Rectangle::new()
            .width(width)
            .height(form_height + password_gap)
            .padding(Padding {
                top: password_gap,
                ..Default::default()
            })
            .child(form),
    ));
    Column::new(rows).width(width).gap(gap).align(Center)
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
    fn account_and_clock_fit_above_the_power_buttons_at_different_sizes() {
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
        for (width, height) in [
            (360.0, 320.0),
            (480.0, 360.0),
            (800.0, 360.0),
            (800.0, 600.0),
            (1280.0, 720.0),
            (1920.0, 1080.0),
        ] {
            let layout = LockLayout::new(width, height);
            let body_height = layout.body_height();
            let body = account_view(
                layout.account_width,
                body_height,
                &clock,
                "Usuário",
                None,
                field,
                theme,
            );
            assert!(fixed_height(&body) <= body_height);
        }
    }
}
