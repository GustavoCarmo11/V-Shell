use std::path::PathBuf;

use amane::{
    Center, Color, Column, Image, Key, Parent, Pointer, Rectangle, Row, Service, SpaceBetween,
    Start, Text, Widget,
};

use crate::material::{
    self, icon as material_icon, shape as material_shape, space as material_space,
    type_size as material_type,
};
use crate::theme::ThemeColors;
use crate::wallpaper::WallpaperService;

const CONTENT_WIDTH: f32 = 912.0;
const CONTENT_HEIGHT: f32 = 476.0;
const HEADER_HEIGHT: f32 = 80.0;
const SIDE_CARD_WIDTH: f32 = 208.0;
const SIDE_CARD_HEIGHT: f32 = 300.0;
const SELECTED_CARD_WIDTH: f32 = 464.0;
const SELECTED_CARD_HEIGHT: f32 = 360.0;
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
    let carousel = carousel(previous, selected, next, current.as_ref(), theme, focus);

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
            Text::new("Papéis de parede")
                .size(material_type::HEADLINE_SMALL)
                .color(theme.text),
        ),
        Box::new(
            Text::new(directory_label)
                .size(material_type::BODY_SMALL)
                .color(theme.muted)
                .elide(),
        ),
    ])
    .width(Parent)
    .align(Start)
    .gap(material_space::XS)
    .justify(Center);

    let counter = Text::new(format!("{:02} / {:02}", selected_index + 1, files.len()))
        .size(material::type_size::LABEL_MEDIUM)
        .color(theme.muted);

    let refresh = Rectangle::new()
        .width(material::component::ICON_BUTTON)
        .height(material::component::ICON_BUTTON)
        .radius(material_shape::FULL)
        .fill(theme.secondary_container)
        .cursor(Pointer)
        .align_child(Center, Center)
        .child(material_icon(
            material::icon::REFRESH,
            material::component::ICON,
            theme.on_secondary_container,
        ))
        .on_click(|_| refresh_library());
    let refresh = if refresh_focused {
        refresh.border(2.0, theme.accent)
    } else {
        refresh
    };

    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(HEADER_HEIGHT)
        .radius(material_shape::CARD)
        .fill(super::card_surface(theme))
        .padding(material_space::LG)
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
    focus: Focus,
) -> Rectangle {
    let mut cards: Vec<Box<dyn Widget>> = Vec::new();
    for (path, centered) in [(previous, false), (Some(selected), true), (next, false)] {
        let (width, height) = if centered {
            (SELECTED_CARD_WIDTH, SELECTED_CARD_HEIGHT)
        } else {
            (SIDE_CARD_WIDTH, SIDE_CARD_HEIGHT)
        };
        let Some(path) = path else {
            cards.push(Box::new(Rectangle::new().width(width).height(height)));
            continue;
        };
        let current = current == Some(&path);
        let filename = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let caption_height = material::component::LIST_ITEM_COMPACT;
        let image_height = height - caption_height;
        let preview = crate::image_preview::thumbnail(Image::cover(&path), width, image_height);
        let mut caption: Vec<Box<dyn Widget>> = Vec::new();
        if current {
            caption.push(Box::new(material_icon(
                material::icon::CHECK,
                material::component::ICON_COMPACT,
                theme.on_secondary_container,
            )));
        }
        let (surface, ink) = if current {
            (theme.secondary_container, theme.on_secondary_container)
        } else {
            (super::card_surface(theme), theme.text)
        };
        caption.push(Box::new(
            Text::new(filename)
                .size(material_type::LABEL_LARGE)
                .color(ink)
                .elide(),
        ));
        let footer = Rectangle::new()
            .width(Parent)
            .height(caption_height)
            .fill(surface)
            .padding(material_space::SM)
            .child(
                Row::new(caption)
                    .width(Parent)
                    .height(Parent)
                    .align(Center)
                    .gap(material_space::SM),
            );
        let image = Rectangle::new()
            .width(width)
            .height(image_height)
            .fill(preview);
        let card = Rectangle::new()
            .width(width)
            .height(height)
            .radius(material_shape::CARD)
            .clip()
            .child(Column::new(vec![Box::new(image), Box::new(footer)]))
            .cursor(Pointer)
            .on_click(move |_| apply_wallpaper(path.clone()));
        cards.push(Box::new(if centered {
            Rectangle::new()
                .width(width + material_space::XS)
                .height(height + material_space::XS)
                .radius(material_shape::CARD + 2.0)
                .align_child(Center, Center)
                .fill(if focus == Focus::Carousel {
                    theme.accent
                } else {
                    Color::TRANSPARENT
                })
                .child(card)
        } else {
            card
        }));
    }

    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(CONTENT_HEIGHT - HEADER_HEIGHT - material_space::MD)
        .child(
            Row::new(cards)
                .width(Parent)
                .height(Parent)
                .gap(CARD_GAP)
                .align(Center)
                .justify(Center),
        )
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
    let message = directory.display().to_string();
    let refresh = Rectangle::new()
        .width(130.0)
        .height(40.0)
        .radius(material_shape::CONTROL)
        .fill(theme.active_surface)
        .cursor(Pointer)
        .align_child(Center, Center)
        .child(
            Text::new("Atualizar")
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
                    Text::new("Nenhum papel de parede")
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
