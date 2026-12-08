use std::path::{Path, PathBuf};

use amane::{
    Button, Center, Color, Column, Easing, End, Key, Padding, Parent, Pointer, Rectangle, Row,
    Service, Stack, Start, Text, Widget,
};

use crate::material::{
    self, component, icon as material_icon, interaction, shape as material_shape,
    space as material_space, type_size as material_type,
};
use crate::motion::Animation;
use crate::theme::{ThemeColors, ThemeMode};
use crate::wallpaper::{PreviewStatus, WallpaperService};

const CONTENT_WIDTH: f32 = 976.0;
const HEADER_HEIGHT: f32 = 48.0;
const CAROUSEL_HEIGHT: f32 = 360.0;
const ACTION_HEIGHT: f32 = component::BUTTON_HEIGHT;
const CONTENT_HEIGHT: f32 =
    HEADER_HEIGHT + CAROUSEL_HEIGHT + ACTION_HEIGHT + 2.0 * material_space::SM;
const SIDE_CARD_WIDTH: f32 = 208.0;
const SIDE_CARD_HEIGHT: f32 = 196.0;
const SELECTED_CARD_WIDTH: f32 = 480.0;
const SELECTED_CARD_HEIGHT: f32 = 320.0;
const CARD_GAP: f32 = material_space::MD;
const CAPTION_HEIGHT: f32 = 20.0;

#[derive(Default)]
struct WallpaperPickerState {
    selected: Option<PathBuf>,
    slide: Option<Slide>,
}

struct Slide {
    target: i32,
    position: Animation<f32>,
}

impl Service for WallpaperPickerState {
    fn new() -> Self {
        Self::default()
    }
    fn listen() {}
}

pub(super) fn enter() {
    WallpaperService::refresh();
    *WallpaperPickerState::write() = WallpaperPickerState::default();
}

pub(super) fn content_size() -> (f32, f32) {
    (CONTENT_WIDTH, CONTENT_HEIGHT)
}

fn selected_index(files: &[PathBuf]) -> usize {
    let current = WallpaperService::current();
    let state = WallpaperPickerState::read();
    state
        .selected
        .as_ref()
        .and_then(|p| files.iter().position(|f| f == p))
        .or_else(|| files.iter().position(|f| Some(f) == current.as_ref()))
        .unwrap_or(0)
}

fn choose_slot(files: &[PathBuf], origin: usize, slot: i32) {
    let index = slot.rem_euclid(files.len() as i32) as usize;
    if index != origin {
        let mut state = WallpaperPickerState::write();
        let slide = state.slide.get_or_insert_with(|| Slide {
            target: origin as i32,
            position: Animation::new(origin as f32)
                .duration(material::motion::SPATIAL_DEFAULT)
                .easing(Easing::InOut),
        });
        slide.target = slot;
        slide.position.to(slot as f32);
        state.selected = Some(files[index].clone());
    }
    WallpaperService::request_preview(&files[index]);
}

fn confirm_or_preview() {
    if !super::wallpaper_picker_active() {
        return;
    }
    match WallpaperService::preview_status() {
        Some(PreviewStatus::Ready | PreviewStatus::SaveFailed) => {
            WallpaperService::confirm_preview();
        }
        Some(PreviewStatus::Loading) => {}
        Some(PreviewStatus::Failed) | None => {
            let files = WallpaperService::wallpapers();
            if let Some(path) = files.get(selected_index(&files))
                && WallpaperService::current().as_ref() != Some(path)
            {
                WallpaperService::request_preview(path);
            }
        }
    }
}

pub(super) fn handle_key(key: Key) {
    let files = WallpaperService::wallpapers();
    if files.is_empty() {
        return;
    }
    let index = selected_index(&files);
    match key {
        Key::Left | Key::Right if files.len() > 1 => {
            let slot = WallpaperPickerState::read()
                .slide
                .as_ref()
                .map_or(index as i32, |slide| slide.target);
            let next = if files.len() == 2 {
                1 - index as i32
            } else {
                slot + if key == Key::Right { 1 } else { -1 }
            };
            choose_slot(&files, index, next);
        }
        Key::Enter | Key::Space => confirm_or_preview(),
        _ => {}
    }
}

pub(super) fn view(theme: ThemeColors, active: bool) -> Rectangle {
    let files = WallpaperService::wallpapers();
    let index = selected_index(&files);
    let position = WallpaperPickerState::read()
        .slide
        .as_ref()
        .map_or(index as f32, |slide| slide.position.value());
    let header = Rectangle::new()
        .width(Parent)
        .height(HEADER_HEIGHT)
        .radius(material_shape::CARD)
        .fill(super::card_surface(theme))
        .padding(Padding {
            left: material_space::LG,
            right: material_space::LG,
            ..Default::default()
        })
        .align_child(Start, Center)
        .child(
            Text::new("Wallpapers")
                .size(material_type::TITLE_LARGE)
                .color(theme.text),
        );
    let gallery = if files.is_empty() {
        empty_view(theme)
    } else {
        carousel(&files, position, active, theme.mode)
    };
    let candidate = files.get(index).filter(|_| active).map(PathBuf::as_path);
    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(CONTENT_HEIGHT)
        .child(
            Column::new(vec![
                Box::new(header),
                Box::new(gallery),
                Box::new(preview_actions(theme, candidate)),
            ])
            .width(Parent)
            .height(Parent)
            .gap(material_space::SM),
        )
}

fn preview_actions(theme: ThemeColors, candidate: Option<&Path>) -> Rectangle {
    let footer = Rectangle::new().width(Parent).height(ACTION_HEIGHT);
    let Some(path) = candidate else {
        return footer;
    };
    let applied = WallpaperService::current().as_deref() == Some(path);
    let status = WallpaperService::preview_status();
    if status == Some(PreviewStatus::Loading) {
        return footer.align_child(End, Center).child(
            crate::material_shapes::compact_loading_indicator(theme.accent),
        );
    }
    let error = match status {
        Some(PreviewStatus::Failed) => Some("Não foi possível carregar o wallpaper"),
        Some(PreviewStatus::SaveFailed) => Some("Não foi possível salvar o wallpaper"),
        _ => None,
    };
    let (label, glyph) = if applied {
        ("Selecionado", material::icon::CHECK)
    } else if error.is_some() {
        ("Tentar novamente", material::icon::REFRESH)
    } else {
        ("Selecionar", material::icon::WALLPAPER)
    };
    let mut actions: Vec<Box<dyn Widget>> = Vec::new();
    if let Some(message) = error {
        actions.push(Box::new(
            Text::new(message)
                .size(material_type::BODY_MEDIUM)
                .color(theme.error),
        ));
    }
    actions.push(Box::new(
        Rectangle::new().width(168.0).height(ACTION_HEIGHT).child(
            interaction::filled_toggle_button(
                "wallpaper-apply",
                label,
                glyph,
                applied,
                theme,
                confirm_or_preview,
            ),
        ),
    ));
    footer.align_child(End, Center).child(
        Row::new(actions)
            .height(Parent)
            .align(Center)
            .gap(material_space::MD),
    )
}

fn carousel(files: &[PathBuf], position: f32, active: bool, mode: ThemeMode) -> Rectangle {
    let mut cards: Vec<Box<dyn Widget>> = Vec::new();
    let pitch = (SIDE_CARD_WIDTH + SELECTED_CARD_WIDTH) / 2.0 + CARD_GAP;
    let directory = WallpaperService::directory();
    let caption_color = match mode {
        ThemeMode::Light => Color::BLACK,
        ThemeMode::Dark => Color::WHITE,
    };
    for slot in (position.floor() as i32 - 1)..=(position.ceil() as i32 + 1) {
        if files.len() <= 2 && !(0..files.len() as i32).contains(&slot) {
            continue;
        }
        let distance = slot as f32 - position;
        let prominence = (1.0 - distance.abs()).clamp(0.0, 1.0);
        let opacity = (2.0 - distance.abs()).clamp(0.0, 1.0);
        if opacity == 0.0 {
            continue;
        }
        let index = slot.rem_euclid(files.len() as i32) as usize;
        let path = files[index].clone();
        let width = SIDE_CARD_WIDTH + prominence * (SELECTED_CARD_WIDTH - SIDE_CARD_WIDTH);
        let height = SIDE_CARD_HEIGHT + prominence * (SELECTED_CARD_HEIGHT - SIDE_CARD_HEIGHT);
        let caption = Text::new(wallpaper_path_label(&path, &directory))
            .size(material_type::BODY_MEDIUM)
            .color(caption_color);
        let caption = match caption.width() {
            amane::Size::Fixed(text_width) if text_width <= width => caption,
            _ => caption.elide(),
        };
        let tile_height = height + material_space::XS + CAPTION_HEIGHT;
        // Hold the decode size fixed while only the displayed bounds change.
        let preview = WallpaperService::thumbnail(&path, SELECTED_CARD_WIDTH, SELECTED_CARD_HEIGHT);
        let card = Rectangle::new()
            .width(width)
            .height(height)
            .radius(material_shape::CARD);
        let card = if let Some(preview) = preview {
            card.fill(preview)
        } else {
            card.fill(Color::rgba(
                caption_color.red(),
                caption_color.green(),
                caption_color.blue(),
                22,
            ))
            .align_child(Center, Center)
            .child(material_icon(
                material::icon::WALLPAPER,
                material::component::ICON_LARGE,
                caption_color,
            ))
        };
        let card = if active {
            card.cursor(Pointer).on_click(move |button| {
                if button != Button::Left || !super::wallpaper_picker_active() {
                    return;
                }
                let library = WallpaperService::wallpapers();
                if library.get(index) == Some(&path) {
                    choose_slot(&library, selected_index(&library), slot);
                }
            })
        } else {
            card
        };
        cards.push(Box::new(
            Rectangle::new()
                .width(width)
                .height(tile_height)
                .translate(
                    (CONTENT_WIDTH - width) * 0.5 + distance * pitch,
                    (CAROUSEL_HEIGHT - tile_height) * 0.5,
                )
                .opacity(opacity)
                .child(
                    Column::new(vec![
                        Box::new(card),
                        Box::new(
                            Rectangle::new()
                                .width(Parent)
                                .height(CAPTION_HEIGHT)
                                .align_child(Center, Center)
                                .child(caption),
                        ),
                    ])
                    .width(Parent)
                    .gap(material_space::XS),
                ),
        ));
    }
    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(CAROUSEL_HEIGHT)
        .clip()
        .child(Stack::new(cards).width(Parent).height(Parent))
}

fn wallpaper_path_label(path: &Path, directory: &Path) -> String {
    path.strip_prefix(directory)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

fn empty_view(theme: ThemeColors) -> Rectangle {
    let message = WallpaperService::directory().display().to_string();
    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(CAROUSEL_HEIGHT)
        .fill(Color::TRANSPARENT)
        .align_child(Center, Center)
        .child(
            Column::new(vec![
                Box::new(material_icon(material::icon::WALLPAPER, 44.0, theme.muted)),
                Box::new(
                    Text::new("Nenhum papel de parede")
                        .size(material_type::TITLE_MEDIUM)
                        .color(theme.text),
                ),
                Box::new(
                    Text::new(message)
                        .size(material::type_size::LABEL_SMALL)
                        .color(theme.muted)
                        .elide(),
                ),
            ])
            .width(Parent)
            .align(Center)
            .justify(Center)
            .gap(material_space::MD),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_labels_keep_subfolders_relative_to_the_library_root() {
        let root = Path::new("/home/user/Pictures/Wallpapers");
        assert_eq!(
            wallpaper_path_label(&root.join("forest.jpg"), root),
            "forest.jpg",
        );
        assert_eq!(
            wallpaper_path_label(&root.join("Anim/wallpaper.mp4"), root),
            "Anim/wallpaper.mp4",
        );
        assert_eq!(
            wallpaper_path_label(Path::new("/home/user-library/forest.jpg"), root),
            "/home/user-library/forest.jpg",
        );
    }
}
