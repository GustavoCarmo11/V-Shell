use std::path::PathBuf;

use amane::{
    Center, Color, Column, Image, Key, Parent, Pointer, Rectangle, Row, Service, SpaceBetween,
    Stack, Start, Text, Widget,
};

use crate::material::{
    self, icon as material_icon, shape as material_shape, space as material_space,
    type_size as material_type,
};
use crate::motion::{Spring, SpringConfig};
use crate::theme::ThemeColors;
use crate::wallpaper::WallpaperService;

const CONTENT_WIDTH: f32 = 784.0;
const CONTENT_HEIGHT: f32 = 360.0;
const HEADER_HEIGHT: f32 = 80.0;
const SIDE_CARD_WIDTH: f32 = 156.0;
const SIDE_CARD_HEIGHT: f32 = 158.0;
const SELECTED_CARD_WIDTH: f32 = 376.0;
const SELECTED_CARD_HEIGHT: f32 = 232.0;
const CARD_GAP: f32 = material_space::MD;

#[derive(Default)]
struct WallpaperPickerState {
    selected: Option<PathBuf>,
    slide: Option<Spring>,
}

impl Service for WallpaperPickerState {
    fn new() -> Self {
        Self::default()
    }
    fn listen() {}
}

pub(super) fn reset() {
    *WallpaperPickerState::write() = WallpaperPickerState::default();
}

pub(super) fn enter() {
    WallpaperService::refresh();
    WallpaperPickerState::write().slide = None;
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

fn move_to(files: &[PathBuf], origin: usize, slot: i32) {
    let index = slot.rem_euclid(files.len() as i32) as usize;
    if index == origin {
        return;
    }
    let mut state = WallpaperPickerState::write();
    let motion = state
        .slide
        .get_or_insert_with(|| Spring::new(origin as f32, SpringConfig::panel_resize()));
    motion.set_target(slot as f32);
    state.selected = Some(files[index].clone());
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
                .map_or(index as i32, |s| s.target() as i32);
            let next = if files.len() == 2 {
                1 - index as i32
            } else {
                slot + if key == Key::Right { 1 } else { -1 }
            };
            move_to(&files, index, next);
        }
        Key::Enter | Key::Space => apply_wallpaper(files[index].clone()),
        _ => {}
    }
}

pub(super) fn view(theme: ThemeColors) -> Rectangle {
    let files = WallpaperService::wallpapers();
    if files.is_empty() {
        return empty_view(theme);
    }
    let index = selected_index(&files);
    let position = WallpaperPickerState::read()
        .slide
        .as_ref()
        .map_or(index as f32, |s| {
            let sample = s.sample();
            if !sample.settled {
                amane::request_frame();
            }
            sample.position
        });
    let header = header(&files, index, theme);
    let carousel = carousel(&files, position, theme);
    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(CONTENT_HEIGHT)
        .child(
            Column::new(vec![Box::new(header), Box::new(carousel)])
                .width(Parent)
                .height(Parent)
                .gap(material_space::MD),
        )
}

fn header(files: &[PathBuf], selected_index: usize, theme: ThemeColors) -> Rectangle {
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

    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(HEADER_HEIGHT)
        .radius(material_shape::CARD)
        .fill(super::card_surface(theme))
        .padding(material_space::LG)
        .child(
            Row::new(vec![Box::new(title), Box::new(counter)])
                .width(Parent)
                .height(Parent)
                .gap(material_space::MD)
                .align(Center)
                .justify(SpaceBetween),
        )
}

fn carousel(files: &[PathBuf], position: f32, theme: ThemeColors) -> Rectangle {
    const HEIGHT: f32 = CONTENT_HEIGHT - HEADER_HEIGHT - material_space::MD;
    let current = WallpaperService::current();
    let mut cards: Vec<Box<dyn Widget>> = Vec::new();
    let pitch = (SIDE_CARD_WIDTH + SELECTED_CARD_WIDTH) / 2.0 + CARD_GAP;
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
        // Hold the decode size fixed while only the displayed bounds change.
        let preview = crate::image_preview::thumbnail(
            Image::cover(&path),
            SELECTED_CARD_WIDTH,
            SELECTED_CARD_HEIGHT,
        );
        let mut card = Rectangle::new()
            .width(width)
            .height(height)
            .radius(material_shape::CARD)
            .fill(preview)
            .cursor(Pointer)
            .translate(
                (CONTENT_WIDTH - width) * 0.5 + distance * pitch,
                (HEIGHT - height) * 0.5,
            )
            .opacity(opacity);
        if current.as_ref() == Some(&path) {
            card = card.border(2.0, theme.accent);
        }
        cards.push(Box::new(card.on_click(move |_| {
            let library = WallpaperService::wallpapers();
            if library.get(index) == Some(&path) {
                move_to(&library, selected_index(&library), slot);
                apply_wallpaper(path.clone());
            }
        })));
    }
    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(HEIGHT)
        .clip()
        .child(Stack::new(cards).width(Parent).height(Parent))
}

fn empty_view(theme: ThemeColors) -> Rectangle {
    let message = WallpaperService::directory().display().to_string();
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
            ])
            .width(Parent)
            .align(Center)
            .justify(Center)
            .gap(material_space::MD),
        )
}

fn apply_wallpaper(path: PathBuf) {
    use std::sync::{OnceLock, mpsc};
    static QUEUE: OnceLock<mpsc::Sender<PathBuf>> = OnceLock::new();
    let sender = QUEUE.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<PathBuf>();
        std::thread::spawn(move || {
            while let Ok(first) = receiver.recv() {
                let latest = receiver.try_iter().last().unwrap_or(first);
                WallpaperService::select(&latest);
            }
        });
        sender
    });
    let _ = sender.send(path);
}
