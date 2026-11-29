use std::path::PathBuf;

use amane::{
    Center, Color, Column, Image, Key, Parent, Pointer, Rectangle, Row, Service, SpaceBetween,
    Stack, Text,
};

use crate::material::{
    self, icon as material_icon, shape as material_shape, space as material_space,
    type_size as material_type,
};
use crate::theme::ThemeColors;
use crate::wallpaper::WallpaperService;

const CONTENT_WIDTH: f32 = 820.0;
const CONTENT_HEIGHT: f32 = 410.0;
const SIDE_CARD_WIDTH: f32 = 205.0;
const SIDE_CARD_HEIGHT: f32 = 132.0;
const SELECTED_CARD_WIDTH: f32 = 338.0;
const SELECTED_CARD_HEIGHT: f32 = 216.0;
const CARD_GAP: f32 = material_space::MD;

#[derive(Default)]
struct WallpaperPickerState {
    selected: Option<PathBuf>,
}

impl Service for WallpaperPickerState {
    fn new() -> Self {
        let files = WallpaperService::wallpapers();
        let current = WallpaperService::current();
        let selected = current
            .filter(|path| files.contains(path))
            .or_else(|| files.first().cloned());

        Self { selected }
    }

    fn listen() {}
}

pub(super) fn content_size() -> (f32, f32) {
    (CONTENT_WIDTH, CONTENT_HEIGHT)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Focus {
    #[default]
    Carousel,
    Refresh,
}

pub(super) fn handle_key(key: Key, focus: Focus) -> Focus {
    let files = WallpaperService::wallpapers();
    let Some(index) = selected_index(&files, WallpaperService::current().as_ref()) else {
        if matches!(key, Key::Enter | Key::Space) {
            refresh_library();
        }
        return Focus::Refresh;
    };
    match key {
        Key::Up => Focus::Refresh,
        Key::Down => Focus::Carousel,
        Key::Left | Key::Right => {
            let next = if key == Key::Left {
                (index + files.len() - 1) % files.len()
            } else {
                (index + 1) % files.len()
            };
            WallpaperPickerState::write().selected = Some(files[next].clone());
            Focus::Carousel
        }
        Key::Enter | Key::Space => {
            match focus {
                Focus::Carousel => apply_wallpaper(files[index].clone()),
                Focus::Refresh => refresh_library(),
            }
            focus
        }
        _ => focus,
    }
}

fn selected_index(files: &[PathBuf], current: Option<&PathBuf>) -> Option<usize> {
    let state = WallpaperPickerState::read();
    state
        .selected
        .as_ref()
        .and_then(|path| files.iter().position(|candidate| candidate == path))
        .or_else(|| current.and_then(|path| files.iter().position(|candidate| candidate == path)))
        .or_else(|| (!files.is_empty()).then_some(0))
}

pub(super) fn view(theme: ThemeColors, focus: Focus) -> Rectangle {
    let files = WallpaperService::wallpapers();
    let current = WallpaperService::current();

    if files.is_empty() {
        return empty_view(theme, focus);
    }

    let selected_index = selected_index(&files, current.as_ref()).unwrap_or(0);
    let selected = files[selected_index].clone();

    let previous = if files.len() >= 3 {
        Some(files[(selected_index + files.len() - 1) % files.len()].clone())
    } else {
        None
    };
    let next = if files.len() >= 2 {
        Some(files[(selected_index + 1) % files.len()].clone())
    } else {
        None
    };

    let header = header(&files, selected_index, theme, focus == Focus::Refresh);
    let carousel = carousel(previous, selected.clone(), next, current.as_ref(), theme);

    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(CONTENT_HEIGHT)
        .fill(Color::TRANSPARENT)
        .child(
            Column::new(vec![Box::new(header), Box::new(carousel)])
                .width(Parent)
                .height(Parent)
                .gap(material_space::MD)
                .justify(SpaceBetween),
        )
}

fn header(
    files: &[PathBuf],
    selected_index: usize,
    theme: ThemeColors,
    refresh_focused: bool,
) -> Rectangle {
    let directory = WallpaperService::directory();
    let directory_label = if let Ok(home) = std::env::var("HOME") {
        directory
            .strip_prefix(&home)
            .map(|relative| format!("~/{}", relative.display()))
            .unwrap_or_else(|_| directory.display().to_string())
    } else {
        directory.display().to_string()
    };

    let title = Column::new(vec![
        Box::new(
            Text::new("Wallpapers")
                .size(material_type::TITLE_MEDIUM)
                .color(theme.text),
        ),
        Box::new(
            Text::new(directory_label)
                .size(material_type::LABEL_SMALL)
                .color(theme.muted)
                .elide(),
        ),
    ])
    .width(CONTENT_WIDTH - 120.0)
    .gap(material_space::XS)
    .justify(Center);

    let counter = Text::new(format!("{:02} / {:02}", selected_index + 1, files.len()))
        .size(material::type_size::LABEL_MEDIUM)
        .color(theme.muted);

    let refresh = Rectangle::new()
        .width(34.0)
        .height(34.0)
        .radius(material_shape::CONTROL)
        .fill(theme.button_surface)
        .cursor(Pointer)
        .align_child(Center, Center)
        .child(material_icon(material::icon::REFRESH, 18.0, theme.muted))
        .on_click(|_| refresh_library());
    let refresh = if refresh_focused {
        refresh.border(2.0, theme.accent)
    } else {
        refresh
    };

    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(38.0)
        .fill(Color::TRANSPARENT)
        .child(
            Row::new(vec![Box::new(title), Box::new(counter), Box::new(refresh)])
                .width(Parent)
                .height(Parent)
                .gap(material_space::MD)
                .align(Center)
                .justify(SpaceBetween),
        )
}

fn carousel(
    previous: Option<PathBuf>,
    selected: PathBuf,
    next: Option<PathBuf>,
    current: Option<&PathBuf>,
    theme: ThemeColors,
) -> Rectangle {
    let center_is_current = current == Some(&selected);
    let center_candidate = selected.clone();
    let center_card = wallpaper_card(
        selected,
        SELECTED_CARD_WIDTH,
        SELECTED_CARD_HEIGHT,
        true,
        center_is_current,
        theme,
        move || apply_wallpaper(center_candidate.clone()),
    );

    let mut cards: Vec<Box<dyn amane::Widget>> = Vec::new();

    if let Some(path) = previous {
        let candidate = path.clone();
        let card = wallpaper_card(
            path,
            SIDE_CARD_WIDTH,
            SIDE_CARD_HEIGHT,
            false,
            current == Some(&candidate),
            theme,
            move || apply_wallpaper(candidate.clone()),
        );
        cards.push(Box::new(
            Column::new(vec![Box::new(card)])
                .width(SIDE_CARD_WIDTH + 8.0)
                .height(SELECTED_CARD_HEIGHT + 10.0)
                .align(Center)
                .justify(Center),
        ));
    }

    cards.push(Box::new(
        Column::new(vec![Box::new(center_card)])
            .width(SELECTED_CARD_WIDTH + 8.0)
            .height(SELECTED_CARD_HEIGHT + 10.0)
            .align(Center)
            .justify(Center),
    ));

    if let Some(path) = next {
        let candidate = path.clone();
        let card = wallpaper_card(
            path,
            SIDE_CARD_WIDTH,
            SIDE_CARD_HEIGHT,
            false,
            current == Some(&candidate),
            theme,
            move || apply_wallpaper(candidate.clone()),
        );
        cards.push(Box::new(
            Column::new(vec![Box::new(card)])
                .width(SIDE_CARD_WIDTH + 8.0)
                .height(SELECTED_CARD_HEIGHT + 10.0)
                .align(Center)
                .justify(Center),
        ));
    }

    // Three odd-numbered carousel slots mirror Caelestia's centered picker:
    // neighbors remain visible on either side of the current candidate.

    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(SELECTED_CARD_HEIGHT + 20.0)
        .fill(Color::TRANSPARENT)
        .child(
            Row::new(cards)
                .width(Parent)
                .height(Parent)
                .gap(CARD_GAP)
                .align(Center)
                .justify(Center),
        )
}

fn wallpaper_card(
    path: PathBuf,
    width: f32,
    height: f32,
    selected: bool,
    current: bool,
    theme: ThemeColors,
    on_select: impl Fn() + 'static,
) -> Rectangle {
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Wallpaper")
        .to_owned();

    let status = if current {
        " · Atual"
    } else if selected {
        " · Selecionado"
    } else {
        ""
    };
    let caption = format!("{filename}{status}");
    let overlay = Rectangle::new()
        .width(Parent)
        .height(34.0)
        .radius(0.0)
        .fill(theme.bar_surface)
        .opacity(0.88)
        .translate(0.0, height - 34.0)
        .padding(material_space::SM)
        .align_child(amane::Start, Center)
        .child(
            Text::new(caption)
                .size(material::type_size::LABEL_SMALL)
                .color(theme.text)
                .elide(),
        );

    let preview = crate::image_preview::thumbnail(Image::cover(path), width, height);
    let image = Rectangle::new()
        .width(width)
        .height(height)
        .radius(material_shape::CARD)
        .clip()
        .fill(preview)
        .child(Stack::new(vec![Box::new(overlay)]))
        .cursor(Pointer)
        .on_click(move |_| on_select());

    if selected {
        Rectangle::new()
            .width(width + 6.0)
            .height(height + 6.0)
            .radius(material_shape::CARD)
            .fill(theme.accent)
            .padding(material_space::XS)
            .child(image)
    } else {
        image.opacity(0.76)
    }
}

fn navigation_button(
    icon: &'static str,
    theme: ThemeColors,
    action: impl Fn() + 'static,
) -> Rectangle {
    Rectangle::new()
        .width(40.0)
        .height(40.0)
        .radius(material_shape::CONTROL)
        .fill(theme.button_surface)
        .cursor(Pointer)
        .align_child(Center, Center)
        .child(crate::material::icon(
            icon,
            material::component::ICON,
            theme.text,
        ))
        .on_click(move |_| action())
}

fn refresh_library() {
    let count = WallpaperService::refresh();
    let current = WallpaperService::current();
    let files = WallpaperService::wallpapers();
    WallpaperPickerState::write().selected = current
        .filter(|path| files.contains(path))
        .or_else(|| files.first().cloned());
    println!("Wallpaper: biblioteca atualizada ({count} imagens)");
}

fn empty_view(theme: ThemeColors, focus: Focus) -> Rectangle {
    let directory = WallpaperService::directory();
    let message = format!("Nenhum wallpaper encontrado em {}", directory.display());
    let refresh = Rectangle::new()
        .width(130.0)
        .height(40.0)
        .radius(material_shape::CONTROL)
        .fill(theme.active_surface)
        .cursor(Pointer)
        .align_child(Center, Center)
        .child(
            Text::new("ATUALIZAR")
                .size(material::type_size::LABEL_SMALL)
                .color(theme.active_text),
        )
        .on_click(|_| refresh_library());
    let refresh = if focus == Focus::Refresh {
        refresh.border(2.0, theme.accent)
    } else {
        refresh
    };

    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(CONTENT_HEIGHT)
        .fill(Color::TRANSPARENT)
        .align_child(Center, Center)
        .child(
            Column::new(vec![
                Box::new(material_icon(material::icon::WALLPAPER, 44.0, theme.muted)),
                Box::new(
                    Text::new("Nenhum wallpaper disponível")
                        .size(material::type_size::TITLE_MEDIUM)
                        .color(theme.text),
                ),
                Box::new(
                    Text::new(message)
                        .size(material::type_size::LABEL_SMALL)
                        .color(theme.muted)
                        .elide(),
                ),
                Box::new(refresh),
            ])
            .width(Parent)
            .align(Center)
            .justify(Center)
            .gap(material_space::MD),
        )
}

fn apply_wallpaper(path: PathBuf) {
    if let Some(applied) = WallpaperService::select(&path) {
        WallpaperPickerState::write().selected = Some(applied);
    }
}
