use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use amane::{
    Button, Center, Color, Column, Key, Padding, Parent, Pointer, Rectangle, Row, Service,
    SpaceBetween, Stack, Text, Widget,
};

use crate::material::{
    self, component, icon as material_icon, shape as material_shape, space as material_space,
    type_size as material_type,
};
use crate::motion::{Spring, SpringConfig};
use crate::theme::{ThemeColors, ThemeMode};
use crate::wallpaper::{PreviewStatus, WallpaperService};

const HEADER_HEIGHT: f32 = component::BUTTON_HEIGHT;
const SIDE_CARD_WIDTH: f32 = 275.0;
const SIDE_CARD_HEIGHT: f32 = 228.0;
const SELECTED_CARD_WIDTH: f32 = 480.0;
const SELECTED_CARD_HEIGHT: f32 = 368.0;
const CARD_GAP: f32 = material_space::MD;
// Critically damped travel and a slightly slower zoom. Keep velocity on repeat.
const fn carousel_spring(rate: f32) -> SpringConfig {
    SpringConfig {
        stiffness: rate * rate,
        damping: 2.0 * rate,
        mass: 1.0,
        rest_delta: 0.0005,
        rest_speed: 0.01,
        max_duration: Duration::from_millis(850),
    }
}

const TRAVEL: SpringConfig = carousel_spring(18.0);
const ZOOM: SpringConfig = carousel_spring(15.0);
const CONTENT_WIDTH: f32 =
    SELECTED_CARD_WIDTH + 2.0 * (SIDE_CARD_WIDTH + CARD_GAP + material_space::LG);
const CAPTION_HEIGHT: f32 = 20.0;
const CAROUSEL_HEIGHT: f32 =
    SELECTED_CARD_HEIGHT + material_space::XS + CAPTION_HEIGHT + 2.0 * material_space::SM;
const CONTENT_HEIGHT: f32 = HEADER_HEIGHT + CAROUSEL_HEIGHT + material_space::SM;

#[derive(Default)]
struct WallpaperPickerState {
    selected: Option<PathBuf>,
    slide: Option<Slide>,
}

struct Slide {
    position: Spring,
    // Only cards still changing size need a spring. Unselected cards stay small
    // even when fast navigation carries them through the center.
    zoom: Vec<(i32, Spring)>,
}

struct CardPose {
    slot: i32,
    distance: f32,
    prominence: f32,
    focused: bool,
}

impl Slide {
    fn new(origin: i32) -> Self {
        Self {
            position: Spring::new(origin as f32, TRAVEL),
            zoom: vec![(origin, Spring::new(1.0, ZOOM))],
        }
    }

    fn select(&mut self, slot: i32, now: Instant) {
        self.position.retarget_at(now, slot as f32, TRAVEL);
        self.zoom
            .retain(|(_, zoom)| zoom.target() > 0.0 || !zoom.sample_at(now).settled);
        if !self.zoom.iter().any(|(id, _)| *id == slot) {
            self.zoom.push((slot, Spring::new(0.0, ZOOM)));
        }
        for (id, zoom) in &mut self.zoom {
            zoom.retarget_at(now, if *id == slot { 1.0 } else { 0.0 }, ZOOM);
        }
    }

    fn poses(slide: Option<&Self>, index: usize, now: Instant) -> [CardPose; 4] {
        let sample = |spring: &Spring| {
            let value = spring.sample_at(now);
            if !value.settled {
                amane::request_frame();
            }
            value.position
        };
        let position = slide.map_or(index as f32, |s| sample(&s.position));
        let target = slide.map_or(index as i32, |s| s.position.target() as i32);
        std::array::from_fn(|offset| {
            let slot = position.floor() as i32 - 1 + offset as i32;
            let distance = slot as f32 - position;
            let prominence = match slide {
                Some(s) => s
                    .zoom
                    .iter()
                    .find(|(id, _)| *id == slot)
                    .map_or(0.0, |(_, zoom)| sample(zoom).clamp(0.0, 1.0)),
                None if slot == target => 1.0,
                None => 0.0,
            };
            CardPose {
                slot,
                distance,
                prominence,
                focused: slot == target && distance.abs() <= 0.5,
            }
        })
    }
}

impl Service for WallpaperPickerState {
    fn new() -> Self {
        Self::default()
    }
    fn listen() {}
}

pub(super) fn enter(refresh: bool) {
    if refresh {
        WallpaperService::refresh();
    }
    *WallpaperPickerState::write() = WallpaperPickerState::default();
    WallpaperService::preview_initial_video();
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
        let slide = state.slide.get_or_insert_with(|| Slide::new(origin as i32));
        slide.select(slot, Instant::now());
        state.selected = Some(files[index].clone());
    }
    WallpaperService::request_preview(&files[index]);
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
                .map_or(index as i32, |slide| slide.position.target() as i32);
            let next = if files.len() == 2 {
                1 - index as i32
            } else {
                slot + if key == Key::Right { 1 } else { -1 }
            };
            choose_slot(&files, index, next);
        }
        Key::Enter if super::wallpaper_picker_active() => WallpaperService::confirm(&files[index]),
        _ => {}
    }
}

pub(super) fn view(theme: ThemeColors, active: bool) -> Rectangle {
    let files = WallpaperService::wallpapers();
    let index = selected_index(&files);
    let poses = Slide::poses(
        WallpaperPickerState::read().slide.as_ref(),
        index,
        Instant::now(),
    );
    let header = picker_header(theme, active);
    let gallery = if files.is_empty() {
        empty_view(theme)
    } else {
        carousel(&files, poses, active, theme.mode)
    };
    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(CONTENT_HEIGHT)
        .child(
            Column::new(vec![Box::new(header), Box::new(gallery)])
                .width(Parent)
                .height(Parent)
                .gap(material_space::SM),
        )
}

fn picker_header(theme: ThemeColors, active: bool) -> Rectangle {
    let mut children: Vec<Box<dyn Widget>> = vec![Box::new(
        Text::new("Wallpapers")
            .size(material_type::TITLE_LARGE)
            .color(theme.text),
    )];
    if active {
        let error = match WallpaperService::preview_status() {
            Some(PreviewStatus::Failed) => Some("Não foi possível carregar o wallpaper"),
            Some(PreviewStatus::SaveFailed) => Some("Não foi possível salvar o wallpaper"),
            _ => None,
        };
        if let Some(message) = error {
            children.push(Box::new(
                Text::new(message)
                    .size(material_type::BODY_MEDIUM)
                    .color(theme.error),
            ));
        }
    }
    Rectangle::new()
        .width(Parent)
        .height(HEADER_HEIGHT)
        .radius(material_shape::CARD)
        .fill(super::card_surface(theme))
        .padding(Padding {
            left: material_space::LG,
            right: material_space::LG,
            ..Default::default()
        })
        .child(
            Row::new(children)
                .width(Parent)
                .height(Parent)
                .align(Center)
                .justify(SpaceBetween),
        )
}

fn carousel(files: &[PathBuf], poses: [CardPose; 4], active: bool, mode: ThemeMode) -> Rectangle {
    let mut cards: Vec<Box<dyn Widget>> = Vec::new();
    let pitch = (SIDE_CARD_WIDTH + SELECTED_CARD_WIDTH) / 2.0 + CARD_GAP;
    let directory = WallpaperService::directory();
    let caption_color = match mode {
        ThemeMode::Light => Color::BLACK,
        ThemeMode::Dark => Color::WHITE,
    };
    let playing = active && super::wallpaper_picker_active();
    for CardPose {
        slot,
        distance,
        prominence,
        focused,
    } in poses
    {
        if files.len() <= 2 && !(0..files.len() as i32).contains(&slot) {
            continue;
        }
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
        let preview = WallpaperService::thumbnail(
            &path,
            SELECTED_CARD_WIDTH,
            SELECTED_CARD_HEIGHT,
            playing && focused,
        );
        let card = Rectangle::new()
            .width(width)
            .height(height)
            .radius(material_shape::CARD)
            .fill(Color::rgba(
                caption_color.red(),
                caption_color.green(),
                caption_color.blue(),
                22,
            ));
        let card = match preview {
            Some(preview) => card.child(
                Rectangle::new()
                    .width(Parent)
                    .height(Parent)
                    .radius(material_shape::CARD)
                    .fill(preview.stable_sampling()),
            ),
            None => card,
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
    fn zoom_and_travel_settle_without_overshoot_or_overlap() {
        let mut slide = Slide::new(0);
        let now = Instant::now();
        slide.select(1, now);
        let mut last = 0.0;
        for ms in (0..=900).step_by(5) {
            let poses = Slide::poses(Some(&slide), 1, now + Duration::from_millis(ms));
            let incoming = poses.iter().find(|p| p.slot == 1).unwrap();
            assert!((last..=1.0).contains(&incoming.prominence));
            assert!((0.0..=1.0).contains(&incoming.distance));
            assert!(poses.iter().filter(|p| p.focused).count() <= 1);
            assert!(poses.iter().map(|p| p.prominence).sum::<f32>() <= 1.001);
            last = incoming.prominence;
        }
        assert_eq!(last, 1.0);
    }

    #[test]
    fn rapid_navigation_preserves_card_sizes_and_only_plays_the_target() {
        let mut slide = Slide::new(0);
        let start = Instant::now();
        slide.select(-1, start);
        let now = start + Duration::from_millis(80);
        let before = Slide::poses(Some(&slide), 2, now);
        slide.select(-2, now);
        let after = Slide::poses(Some(&slide), 1, now);
        for (a, b) in before.iter().zip(after.iter()) {
            assert_eq!(a.slot, b.slot);
            assert!((a.prominence - b.prominence).abs() < 0.0001);
            assert!((a.distance - b.distance).abs() < 0.0001);
            assert!(!b.focused);
        }
        let end = Slide::poses(Some(&slide), 1, now + Duration::from_secs(1));
        assert_eq!(end.iter().find(|p| p.focused).unwrap().slot, -2);
    }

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
