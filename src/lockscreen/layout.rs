use std::path::PathBuf;

use amane::{
    Center, Column, End, Image, Padding, Parent, Rectangle, Size, Stack, Start, Text, Weight,
    Widget,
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

struct CenteredPortrait {
    size: f32,
    gap: f32,
    clock_top: f32,
}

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

    fn centered_portrait(
        &self,
        clock_height: f32,
        name_height: f32,
        form_height: f32,
    ) -> Option<CenteredPortrait> {
        let center = self.height * 0.5;
        let above = center - BODY_TOP - clock_height;
        let below = BODY_TOP + self.body_height() - center - form_height;
        let room = above.min(below);
        let minimum_gap = name_height + 2.0 * space::SM;
        let size = (2.0 * (room - minimum_gap))
            .min(self.account_width)
            .min(MAX_PORTRAIT);
        if size < material::component::ICON_BUTTON {
            return None;
        }
        let gap = (room - size * 0.5).min(name_height + space::LG + space::XL);
        Some(CenteredPortrait {
            size,
            gap,
            clock_top: center - size * 0.5 - gap - clock_height,
        })
    }

    pub(super) fn content(
        &self,
        clock: &RailClock,
        user: &str,
        portrait: Option<PathBuf>,
        field: FieldState,
        theme: ThemeColors,
    ) -> Stack {
        Stack::new(vec![
            Box::new(account_view(self, clock, user, portrait, field, theme)),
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
                .font(material::FONT_CLOCK)
                .weight(Weight::Bold)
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
    layout: &LockLayout,
    clock: &RailClock,
    user: &str,
    portrait: Option<PathBuf>,
    field: FieldState,
    theme: ThemeColors,
) -> Rectangle {
    let width = layout.account_width;
    let height = layout.body_height();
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
    let clock_height = fixed_height(&clock);
    let name_height = fixed_height(&username);
    let (top, body) = if let Some(centered) =
        layout.centered_portrait(clock_height, name_height, form_height)
    {
        let space_around_name = centered.gap - name_height;
        let name_gap = (space_around_name * 0.5).min(space::LG);
        let form_gap = space_around_name - name_gap;
        (
            centered.clock_top,
            Column::new(vec![
                Box::new(clock),
                Box::new(with_top_space(
                    portrait_view(portrait, centered.size, theme),
                    width,
                    centered.gap,
                )),
                Box::new(with_top_space(username, width, name_gap)),
                Box::new(with_top_space(form, width, form_gap)),
            ]),
        )
    } else {
        let remaining = height - clock_height - name_height - form_height;
        let gap = (remaining * 0.5).clamp(0.0, space::XL);
        let body = Column::new(vec![Box::new(clock), Box::new(username), Box::new(form)]).gap(gap);
        let top = BODY_TOP + (height - fixed_height(&body)).max(0.0) * 0.5;
        (top, body)
    };
    Rectangle::new()
        .width(Parent)
        .height(fixed_height(&body))
        .translate(0.0, top)
        .align_child(Center, Start)
        .child(body.width(width).align(Center))
}

fn with_top_space(content: impl Widget + 'static, width: f32, gap: f32) -> Rectangle {
    Rectangle::new()
        .width(width)
        .height(fixed_height(&content) + gap)
        .align_child(Center, End)
        .child(content)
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
            let body = account_view(&layout, &clock, "Usuário", None, field, theme);
            assert!(fixed_height(&body) <= layout.body_height());
        }
    }

    #[test]
    fn portrait_is_centered_and_clock_and_password_are_equidistant() {
        let (clock_height, name_height, form_height) = (114.0, 28.0, 84.0);
        for height in [600.0, 720.0, 1080.0] {
            let layout = LockLayout::new(1280.0, height);
            let portrait = layout
                .centered_portrait(clock_height, name_height, form_height)
                .expect("enough room for the centered portrait");
            let clock_bottom = portrait.clock_top + clock_height;
            let photo_top = clock_bottom + portrait.gap;
            let photo_bottom = photo_top + portrait.size;
            let password_top = photo_bottom + portrait.gap;

            assert_eq!((photo_top + photo_bottom) * 0.5, height * 0.5);
            assert_eq!(photo_top - clock_bottom, password_top - photo_bottom);
            assert!(portrait.clock_top >= BODY_TOP);
            assert!(password_top + form_height <= BODY_TOP + layout.body_height());
        }
    }
}
