use std::env;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use amane::{Center, Color, Column, Image, Parent, Rectangle, Row, Service, Start, Text, Widget};

use crate::material::{
    self, icon as material_icon, shape as material_shape, space as material_space,
    type_size as material_type,
};
use crate::theme::{SurfaceLayer, ThemeColors};

const CONTENT_HEIGHT: f32 = 448.0;
const LEFT_COLUMN_WIDTH: f32 = 276.0;
const CALENDAR_WIDTH: f32 = 520.0;
const CARD_GAP: f32 = material_space::LG;
const CONTENT_WIDTH: f32 = LEFT_COLUMN_WIDTH + CARD_GAP + CALENDAR_WIDTH;
const AVATAR_SIZE: f32 = 80.0;
const PROFILE_HEIGHT: f32 = 160.0;
const CLOCK_HEIGHT: f32 = CONTENT_HEIGHT - PROFILE_HEIGHT - CARD_GAP;

#[derive(Clone, PartialEq, Eq)]
struct DateClock {
    time: String,
    weekday: String,
    day: u32,
    month_name: String,
    year: i32,
    first_weekday: u32,
    days_in_month: u32,
}

impl Default for DateClock {
    fn default() -> Self {
        Self {
            time: "--:--".into(),
            weekday: String::new(),
            day: 1,
            month_name: String::new(),
            year: 1970,
            first_weekday: 4,
            days_in_month: 31,
        }
    }
}

impl Service for DateClock {
    fn new() -> Self {
        read_clock()
    }

    fn interval() -> Duration {
        Duration::from_secs(10)
    }

    fn update(&mut self) -> bool {
        let next = read_clock();
        if *self == next {
            return false;
        }
        *self = next;
        true
    }
}

fn read_clock() -> DateClock {
    let output = Command::new("date")
        .arg("+%H:%M|%A|%d|%B|%m|%Y|%w")
        .output();
    let Ok(output) = output else {
        return DateClock::default();
    };
    if !output.status.success() {
        return DateClock::default();
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let fields: Vec<&str> = text.trim().split('|').collect();
    if fields.len() != 7 {
        return DateClock::default();
    }

    let day = fields[2].parse::<u32>().unwrap_or(1).clamp(1, 31);
    let month = fields[4].parse::<u32>().unwrap_or(1).clamp(1, 12);
    let year = fields[5].parse::<i32>().unwrap_or(1970);
    let weekday_index = fields[6].parse::<u32>().unwrap_or(0).min(6);
    let days_in_month = days_in_month(year, month);
    let first_weekday = (weekday_index + 7 - ((day - 1) % 7)) % 7;

    DateClock {
        time: fields[0].to_owned(),
        weekday: fields[1].to_owned(),
        day,
        month_name: fields[3].to_owned(),
        year,
        first_weekday,
        days_in_month,
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 400 == 0 || (year % 4 == 0 && year % 100 != 0) => 29,
        2 => 28,
        _ => 30,
    }
}

pub(super) fn content_size() -> (f32, f32) {
    (CONTENT_WIDTH, CONTENT_HEIGHT)
}

pub(super) fn view(theme: ThemeColors) -> Rectangle {
    let clock = DateClock::read();
    let title = format!("{} {}", capitalize(&clock.month_name), clock.year);
    let user = env::var("USER").unwrap_or_else(|_| "Usuário".to_owned());

    let profile = profile_card(&user, theme);
    let clock_card = clock_card(&clock, theme);
    let left_column = Column::new(vec![Box::new(profile), Box::new(clock_card)])
        .width(LEFT_COLUMN_WIDTH)
        .height(CONTENT_HEIGHT)
        .gap(CARD_GAP)
        .align(Start)
        .justify(Start);

    let calendar = calendar_card(&clock, &title, theme);

    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(CONTENT_HEIGHT)
        .fill(Color::TRANSPARENT)
        .child(
            Row::new(vec![Box::new(left_column), Box::new(calendar)])
                .width(CONTENT_WIDTH)
                .height(CONTENT_HEIGHT)
                .gap(CARD_GAP)
                .align(Start)
                .justify(Start),
        )
}

fn profile_card(user: &str, theme: ThemeColors) -> Rectangle {
    let avatar = profile_image().unwrap_or_else(|| {
        Rectangle::new()
            .width(AVATAR_SIZE)
            .height(AVATAR_SIZE)
            .radius(AVATAR_SIZE / 2.0)
            .fill(theme.active_surface)
            .align_child(Center, Center)
            .child(material_icon(
                material::icon::PERSON,
                54.0,
                theme.active_text,
            ))
    });

    Rectangle::new()
        .width(LEFT_COLUMN_WIDTH)
        .height(PROFILE_HEIGHT)
        .radius(material_shape::CARD)
        .fill(super::card_surface(theme))
        .padding(material_space::LG)
        .child(
            Row::new(vec![
                Box::new(avatar),
                Box::new(
                    Column::new(vec![
                        Box::new(
                            Text::new("Sessão atual")
                                .size(material_type::LABEL_MEDIUM)
                                .color(theme.muted),
                        ),
                        Box::new(
                            Text::new(user.to_owned())
                                .size(material_type::TITLE_LARGE)
                                .color(theme.text)
                                .elide(),
                        ),
                    ])
                    .width(Parent)
                    .height(Parent)
                    .gap(material_space::SM)
                    .align(Start)
                    .justify(Center),
                ),
            ])
            .width(Parent)
            .height(Parent)
            .gap(material_space::MD)
            .align(Center)
            .justify(Start),
        )
}

fn clock_card(clock: &DateClock, theme: ThemeColors) -> Rectangle {
    Rectangle::new()
        .width(LEFT_COLUMN_WIDTH)
        .height(CLOCK_HEIGHT)
        .radius(material_shape::CARD)
        .fill(super::card_surface(theme))
        .padding(material_space::LG)
        .child(
            Column::new(vec![
                Box::new(
                    Text::new("Hora local")
                        .size(material_type::LABEL_SMALL)
                        .color(theme.accent),
                ),
                Box::new(
                    Text::new(clock.time.clone())
                        .size(material_type::DISPLAY_LARGE)
                        .color(theme.accent),
                ),
                Box::new(
                    Text::new(format!(
                        "{} · {} de {}",
                        capitalize(&clock.weekday),
                        clock.day,
                        capitalize(&clock.month_name)
                    ))
                    .size(material_type::BODY_MEDIUM)
                    .color(theme.muted),
                ),
            ])
            .width(Parent)
            .height(Parent)
            .gap(material_space::XS)
            .align(Start)
            .justify(Center),
        )
}

fn profile_image() -> Option<Rectangle> {
    let home = env::var_os("HOME").map(PathBuf::from)?;
    let candidates = [home.join(".face"), home.join(".face.icon")];
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .map(|path| {
            Rectangle::new()
                .width(AVATAR_SIZE)
                .height(AVATAR_SIZE)
                .radius(AVATAR_SIZE / 2.0)
                .clip()
                .fill(crate::image_preview::thumbnail(
                    Image::cover(path),
                    AVATAR_SIZE,
                    AVATAR_SIZE,
                ))
        })
}

fn calendar_card(clock: &DateClock, title: &str, theme: ThemeColors) -> Rectangle {
    const GRID_GAP: f32 = material_space::XS;
    const WEEKDAY_HEIGHT: f32 = 24.0;
    const CELL_WIDTH: f32 = (CALENDAR_WIDTH - 2.0 * material_space::LG - 6.0 * GRID_GAP) / 7.0;
    const CELL_HEIGHT: f32 = 48.0;
    const GRID_HEIGHT: f32 = WEEKDAY_HEIGHT + 6.0 * (CELL_HEIGHT + GRID_GAP);

    let mut rows: Vec<Box<dyn Widget>> = Vec::new();
    let weekdays = ["Dom", "Seg", "Ter", "Qua", "Qui", "Sex", "Sáb"];
    let weekday_cells = weekdays
        .iter()
        .map(|day| {
            Box::new(
                Rectangle::new()
                    .width(CELL_WIDTH)
                    .height(WEEKDAY_HEIGHT)
                    .align_child(Center, Center)
                    .child(
                        Text::new(*day)
                            .size(material::type_size::LABEL_MEDIUM)
                            .color(theme.muted),
                    ),
            ) as Box<dyn Widget>
        })
        .collect();
    rows.push(Box::new(
        Row::new(weekday_cells)
            .width(Parent)
            .height(WEEKDAY_HEIGHT)
            .gap(GRID_GAP)
            .align(Center)
            .justify(Start),
    ));

    for week in 0..6 {
        let mut cells: Vec<Box<dyn Widget>> = Vec::new();
        for column in 0..7 {
            let slot = week * 7 + column;
            let day = slot as i32 - clock.first_weekday as i32 + 1;
            if day < 1 || day > clock.days_in_month as i32 {
                cells.push(Box::new(
                    Rectangle::new().width(CELL_WIDTH).height(CELL_HEIGHT),
                ));
                continue;
            }

            let is_today = day as u32 == clock.day;
            let cell = Rectangle::new()
                .width(CELL_WIDTH)
                .height(CELL_HEIGHT)
                .align_child(Center, Center)
                .child(
                    Rectangle::new()
                        .width(material::component::ICON_BUTTON)
                        .height(material::component::ICON_BUTTON)
                        .radius(material_shape::FULL)
                        .fill(if is_today {
                            theme.accent
                        } else {
                            Color::TRANSPARENT
                        })
                        .align_child(Center, Center)
                        .child(
                            Text::new(day.to_string())
                                .size(material_type::BODY_MEDIUM)
                                .color(if is_today {
                                    theme.on_accent
                                } else {
                                    theme.text
                                }),
                        ),
                );
            cells.push(Box::new(cell));
        }
        rows.push(Box::new(
            Row::new(cells)
                .width(Parent)
                .height(CELL_HEIGHT)
                .gap(GRID_GAP)
                .align(Center)
                .justify(Start),
        ));
    }

    Rectangle::new()
        .width(CALENDAR_WIDTH)
        .height(CONTENT_HEIGHT)
        .radius(material_shape::PANEL)
        .fill(theme.surface(SurfaceLayer::DashboardCalendar))
        .padding(material_space::LG)
        .child(
            Column::new(vec![
                Box::new(
                    Text::new(title.to_owned())
                        .size(material_type::HEADLINE_SMALL)
                        .color(theme.text),
                ),
                Box::new(
                    Column::new(rows)
                        .width(Parent)
                        .height(GRID_HEIGHT)
                        .gap(GRID_GAP)
                        .align(Start)
                        .justify(Start),
                ),
            ])
            .width(Parent)
            .height(Parent)
            .gap(material_space::MD)
            .align(Start)
            .justify(Center),
        )
}

fn capitalize(value: &str) -> String {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    first.to_uppercase().collect::<String>() + chars.as_str()
}
