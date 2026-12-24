use std::cell::RefCell;
use std::env;
use std::process::Command;
use std::sync::LazyLock;
use std::time::Duration;

use amane::{
    Animation, Center, Color, Column, Easing, End, Key, Parent, Rectangle, Row, Service, Stack,
    Start, Text, Weight, Widget,
};

use crate::material::{
    self, icon as material_icon, motion, shape as material_shape, space as material_space,
    type_size as material_type,
};
use crate::motion::{Spring, SpringConfig};
use crate::theme::{SurfaceLayer, ThemeColors};

const CONTENT_HEIGHT: f32 = 464.0;
const LEFT_COLUMN_WIDTH: f32 = 284.0;
const CALENDAR_WIDTH: f32 = 536.0;
const CARD_GAP: f32 = material_space::LG;
const CONTENT_WIDTH: f32 = LEFT_COLUMN_WIDTH + CARD_GAP + CALENDAR_WIDTH;
const AVATAR_SIZE: f32 = 112.0;
const PROFILE_HEIGHT: f32 = 168.0;
const CLOCK_HEIGHT: f32 = CONTENT_HEIGHT - PROFILE_HEIGHT - CARD_GAP;

#[derive(Clone, PartialEq, Eq)]
struct DateClock {
    time: String,
    weekday: String,
    day: u32,
    month: u32,
    year: i32,
}

impl Default for DateClock {
    fn default() -> Self {
        Self {
            time: "--:--".into(),
            weekday: String::new(),
            day: 1,
            month: 1,
            year: 1970,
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
    let output = Command::new("timeout")
        .args(["2s", "date", "+%H:%M|%A|%d|%m|%Y"])
        .output();
    let Ok(output) = output else {
        return DateClock::default();
    };
    if !output.status.success() {
        return DateClock::default();
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let fields: Vec<&str> = text.trim().split('|').collect();
    if fields.len() != 5 {
        return DateClock::default();
    }

    let day = fields[2].parse::<u32>().unwrap_or(1).clamp(1, 31);
    let month = fields[3].parse::<u32>().unwrap_or(1).clamp(1, 12);
    let year = fields[4].parse::<i32>().unwrap_or(1970).clamp(1, 9999);

    DateClock {
        time: fields[0].to_owned(),
        weekday: fields[1].to_owned(),
        day,
        month,
        year,
    }
}

const MONTHS: [&str; 12] = [
    "Janeiro",
    "Fevereiro",
    "Março",
    "Abril",
    "Maio",
    "Junho",
    "Julho",
    "Agosto",
    "Setembro",
    "Outubro",
    "Novembro",
    "Dezembro",
];
const MIN_MONTH: i32 = 12; // January, year 1
const MAX_MONTH: i32 = 9999 * 12 + 11;
const MONTH_SLIDE: f32 = material_space::XL;

thread_local! {
    static CALENDAR_MOTION: RefCell<Option<CalendarMotion>> = const { RefCell::new(None) };
}

struct CalendarMotion {
    month: i32,
    leaving: bool,
    opacity: Animation<f32>,
    slide: Spring,
}

struct CalendarFrame {
    month: i32,
    opacity: f32,
    x: f32,
}

impl CalendarFrame {
    fn viewport(&self, height: f32, content: Rectangle) -> Rectangle {
        Rectangle::new()
            .width(Parent)
            .height(height)
            .clip()
            .child(content.opacity(self.opacity).translate(self.x, 0.0))
    }
}

impl CalendarMotion {
    fn new(month: i32) -> Self {
        Self {
            month,
            leaving: false,
            opacity: Animation::new(1.0),
            slide: Spring::new(0.0, SpringConfig::expressive_default_spatial()),
        }
    }

    fn sample(&mut self, target: i32) -> CalendarFrame {
        let direction = (self.month - target).signum() as f32;
        let opacity = self.opacity.value();
        let entry = SpringConfig::expressive_default_spatial();
        // Swap at zero opacity so the title and days enter from the opposite side together.
        if direction != 0.0 && opacity == 0.0 {
            self.month = target;
            self.slide = Spring::new(-direction * MONTH_SLIDE, entry);
        }
        let leaving = self.month != target;
        if leaving != self.leaving {
            let (duration, destination) = if leaving {
                (motion::EFFECTS_FAST, 0.0)
            } else {
                (motion::EFFECTS_MEDIUM, 1.0)
            };
            self.opacity = Animation::new(opacity)
                .duration(duration)
                .easing(Easing::Out);
            self.opacity.to(destination);
            self.leaving = leaving;
        }
        if leaving {
            self.slide
                .set_target_with_config(direction * MONTH_SLIDE, SpringConfig::component());
        } else {
            self.slide.set_target_with_config(0.0, entry);
        }
        let slide = self.slide.sample();
        if !slide.settled {
            amane::request_frame();
        }
        CalendarFrame {
            month: self.month,
            opacity: self.opacity.value(),
            x: slide.position,
        }
    }
}

#[derive(Default)]
struct Calendar(Option<i32>);

impl Service for Calendar {
    fn new() -> Self {
        Self::default()
    }
    fn listen() {}
}

fn current_month(clock: &DateClock) -> i32 {
    clock.year * 12 + clock.month as i32 - 1
}

fn move_month(delta: i32) {
    let current = current_month(&DateClock::read());
    let mut state = Calendar::write();
    let month = (state.0.unwrap_or(current) + delta).clamp(MIN_MONTH, MAX_MONTH);
    state.0 = (month != current).then_some(month);
}

fn show_current_month() {
    if Calendar::read().0.is_some() {
        Calendar::write().0 = None;
    }
}

pub(super) fn reset_calendar() {
    show_current_month();
    CALENDAR_MOTION.with_borrow_mut(|motion| *motion = None);
}

pub(super) fn handle_key(key: Key) {
    match key {
        Key::Left => move_month(-1),
        Key::Right => move_month(1),
        Key::Home => show_current_month(),
        _ => {}
    }
}

fn first_weekday(year: i32, month: u32) -> u32 {
    let before_year = year as u32 - 1;
    let before_month: u32 = (1..month).map(|month| days_in_month(year, month)).sum();
    // 1 January, year 1 was a Monday in the proleptic Gregorian calendar.
    (1 + 365 * before_year + before_year / 4 - before_year / 100 + before_year / 400 + before_month)
        % 7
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
    let user = env::var("USER").unwrap_or_else(|_| "Usuário".to_owned());

    let profile = profile_card(&user, theme);
    let clock_card = clock_card(&clock, theme);
    let left_column = Column::new(vec![Box::new(profile), Box::new(clock_card)])
        .width(LEFT_COLUMN_WIDTH)
        .height(CONTENT_HEIGHT)
        .gap(CARD_GAP)
        .align(Start)
        .justify(Start);

    let calendar = calendar_card(&clock, theme);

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
    static HOST: LazyLock<String> = LazyLock::new(|| {
        std::fs::read_to_string("/proc/sys/kernel/hostname")
            .map(|name| name.trim().to_owned())
            .unwrap_or_default()
    });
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
                Box::new(
                    Stack::new(vec![
                        Box::new(avatar),
                        Box::new(
                            Rectangle::new()
                                .width(AVATAR_SIZE)
                                .height(AVATAR_SIZE)
                                .align_child(End, End)
                                .child(profile_photo_button(theme)),
                        ),
                    ])
                    .width(AVATAR_SIZE)
                    .height(AVATAR_SIZE),
                ),
                Box::new(
                    Column::new(vec![
                        Box::new(
                            Text::new(HOST.as_str())
                                .elide()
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
                    Text::new(clock.time.clone())
                        .font(material::FONT_CLOCK)
                        .weight(Weight::SemiBold)
                        .size(material_type::DISPLAY_LARGE)
                        .color(theme.accent),
                ),
                Box::new(
                    Text::new(format!(
                        "{} · {} de {}",
                        capitalize(&clock.weekday),
                        clock.day,
                        MONTHS[clock.month as usize - 1]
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

fn profile_photo_button(theme: ThemeColors) -> Rectangle {
    let size = material::component::ICON_BUTTON;
    let content = Rectangle::new()
        .width(size)
        .height(size)
        .radius(material_shape::FULL)
        .fill(theme.accent)
        .align_child(Center, Center)
        .child(material_icon(
            material::icon::PHOTO_CAMERA,
            material::component::ICON_COMPACT,
            theme.on_accent,
        ));
    let button = material::interaction::action(
        content,
        size,
        "dashboard-profile-photo".into(),
        material::interaction::StateLayer {
            color: theme.on_accent,
            radius: material_shape::FULL.into(),
        },
        || {
            crate::drawer::DrawerState::close();
            std::thread::spawn(|| {
                let result = Command::new("timeout")
                    .arg("10s")
                    .arg(crate::project_dir().join("scripts/v-shell-profile-photo"))
                    .status();
                if !result.is_ok_and(|status| status.success()) {
                    eprintln!("V-Shell: não foi possível abrir o seletor de foto");
                }
            });
        },
    );
    Rectangle::new().width(size).height(size).child(button)
}

fn profile_image() -> Option<Rectangle> {
    crate::image_preview::profile_photo().map(|image| {
        Rectangle::new()
            .width(AVATAR_SIZE)
            .height(AVATAR_SIZE)
            .radius(AVATAR_SIZE / 2.0)
            .clip()
            .fill(crate::image_preview::thumbnail(
                image,
                AVATAR_SIZE,
                AVATAR_SIZE,
            ))
    })
}

fn calendar_card(clock: &DateClock, theme: ThemeColors) -> Rectangle {
    let current = current_month(clock);
    let target = Calendar::read().0.unwrap_or(current);
    let frame = CALENDAR_MOTION.with_borrow_mut(|motion| {
        motion
            .get_or_insert_with(|| CalendarMotion::new(target))
            .sample(target)
    });
    let displayed = frame.month;
    let year = displayed.div_euclid(12);
    let month = displayed.rem_euclid(12) as u32 + 1;
    let title = format!("{} {}", MONTHS[month as usize - 1], year);
    let start = first_weekday(year, month);
    let days = days_in_month(year, month);
    const GRID_GAP: f32 = material_space::XS;
    const WEEKDAY_HEIGHT: f32 = 24.0;
    const CELL_WIDTH: f32 = (CALENDAR_WIDTH - 2.0 * material_space::LG - 6.0 * GRID_GAP) / 7.0;
    const CELL_HEIGHT: f32 = 50.0;
    const DAYS_HEIGHT: f32 = 6.0 * CELL_HEIGHT + 5.0 * GRID_GAP;
    const GRID_HEIGHT: f32 = WEEKDAY_HEIGHT + GRID_GAP + DAYS_HEIGHT;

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
    let weekdays = Row::new(weekday_cells)
        .width(Parent)
        .height(WEEKDAY_HEIGHT)
        .gap(GRID_GAP)
        .align(Center)
        .justify(Start);

    for week in 0..6 {
        let mut cells: Vec<Box<dyn Widget>> = Vec::new();
        for column in 0..7 {
            let slot = week * 7 + column;
            let day = slot as i32 - start as i32 + 1;
            if day < 1 || day > days as i32 {
                cells.push(Box::new(
                    Rectangle::new().width(CELL_WIDTH).height(CELL_HEIGHT),
                ));
                continue;
            }

            let is_today = displayed == current && day as u32 == clock.day;
            let label = Text::new(day.to_string())
                .size(material_type::BODY_MEDIUM)
                .color(if is_today {
                    theme.on_accent
                } else {
                    theme.text
                });
            let cell = Rectangle::new()
                .width(CELL_WIDTH)
                .height(CELL_HEIGHT)
                .align_child(Center, Center);
            let cell = if is_today {
                let size = material::component::ICON_BUTTON;
                cell.child(
                    Stack::new(vec![
                        Box::new(crate::material_shapes::sunny_canvas(size, theme.accent)),
                        Box::new(
                            Rectangle::new()
                                .width(size)
                                .height(size)
                                .align_child(Center, Center)
                                .child(label),
                        ),
                    ])
                    .width(size)
                    .height(size),
                )
            } else {
                cell.child(label)
            };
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

    let title = frame.viewport(
        material::component::ICON_BUTTON,
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .align_child(Start, Center)
            .child(
                Text::new(title)
                    .size(material_type::HEADLINE_SMALL)
                    .color(theme.text)
                    .elide(),
            ),
    );
    let day_grid = frame.viewport(
        DAYS_HEIGHT,
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .child(Column::new(rows).width(Parent).height(Parent).gap(GRID_GAP)),
    );

    Rectangle::new()
        .width(CALENDAR_WIDTH)
        .height(CONTENT_HEIGHT)
        .radius(material_shape::PANEL)
        .fill(theme.surface(SurfaceLayer::DashboardCalendar))
        .padding(material_space::LG)
        .child(
            Column::new(vec![
                Box::new(
                    Row::new(vec![
                        Box::new(title),
                        Box::new(month_button(
                            "today",
                            material::icon::TODAY,
                            current != target,
                            theme,
                            show_current_month,
                        )),
                        Box::new(month_button(
                            "previous",
                            material::icon::CHEVRON_LEFT,
                            target > MIN_MONTH,
                            theme,
                            || move_month(-1),
                        )),
                        Box::new(month_button(
                            "next",
                            material::icon::CHEVRON_RIGHT,
                            target < MAX_MONTH,
                            theme,
                            || move_month(1),
                        )),
                    ])
                    .width(Parent)
                    .height(material::component::ICON_BUTTON)
                    .gap(material_space::XS)
                    .align(Center),
                ),
                Box::new(
                    Column::new(vec![Box::new(weekdays), Box::new(day_grid)])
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

fn month_button(
    key: &str,
    glyph: &'static str,
    enabled: bool,
    theme: ThemeColors,
    action: impl Fn() + 'static,
) -> Rectangle {
    let size = material::component::ICON_BUTTON;
    let content = Rectangle::new()
        .width(Parent)
        .height(size)
        .align_child(Center, Center)
        .child(material_icon(glyph, material::component::ICON, theme.text));
    let button = if enabled {
        material::interaction::action(
            content,
            size,
            format!("calendar-{key}"),
            material::interaction::StateLayer {
                color: theme.text,
                radius: material_shape::FULL.into(),
            },
            action,
        )
    } else {
        content.opacity(0.38)
    };
    Rectangle::new().width(size).height(size).child(button)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_weekday_tracks_year_boundaries_and_leap_centuries() {
        assert_eq!(first_weekday(2026, 12), 2);
        assert_eq!(first_weekday(2027, 1), 5);
        assert_eq!(first_weekday(2000, 3), 3);
        assert_eq!(first_weekday(1900, 3), 4);
    }

    #[test]
    fn month_change_swaps_to_the_latest_target_after_the_exit_fade() {
        let month = 2026 * 12 + 11;
        for direction in [-1, 1] {
            let mut motion = CalendarMotion::new(month);
            assert_eq!(motion.sample(month + direction).month, month);
            assert_eq!(motion.slide.target(), -direction as f32 * MONTH_SLIDE);

            motion.opacity = Animation::new(0.0);
            let target = month + 2 * direction;
            let entering = motion.sample(target);
            assert_eq!(entering.month, target);
            assert_eq!(motion.slide.target(), 0.0);
            assert!(entering.x * direction as f32 >= 0.0);
        }
    }
}
