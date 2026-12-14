use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use amane::{
    Center, Column, Image, Lock, Media, MediaPlayer, Parent, Rectangle, Row, Service, Start, Text,
};

use crate::image_preview;
use crate::material::{self, component, icon, interaction, shape, space, type_size};
use crate::modules::dashboard::resolve_artwork;
use crate::theme::{SurfaceLayer, ThemeColors};

pub(super) const MIN_WIDTH: f32 = 256.0;
pub(super) const HEIGHT: f32 = 116.0;
const COVER_SIZE: f32 = 76.0;

#[derive(Default)]
struct Player(Option<MediaPlayer>);

impl Service for Player {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        loop {
            let next = if Lock::read().active() {
                Media::read().active().cloned()
            } else {
                None
            };
            let changed = {
                let current = Self::read();
                match (current.0.as_ref(), next.as_ref()) {
                    (Some(current), Some(next)) => {
                        current.name() != next.name()
                            || current.title() != next.title()
                            || current.artist() != next.artist()
                            || current.identity() != next.identity()
                            || current.art_url() != next.art_url()
                            || current.playing() != next.playing()
                    }
                    (None, None) => false,
                    _ => true,
                }
            };
            if changed {
                Self::write().0 = next;
            }
            thread::sleep(Duration::from_millis(250));
        }
    }
}

#[derive(Default)]
struct Artwork {
    source: String,
    file: Option<PathBuf>,
}

impl Service for Artwork {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        loop {
            if Lock::read().active() {
                let source = Player::read()
                    .0
                    .as_ref()
                    .map_or("", MediaPlayer::art_url)
                    .to_owned();
                if Self::read().source != source {
                    let file = resolve_artwork(&source);
                    *Self::write() = Self { source, file };
                }
            }
            thread::sleep(Duration::from_millis(400));
        }
    }
}

pub(super) fn view(width: f32, theme: ThemeColors) -> Option<Rectangle> {
    let player = Player::read().0.as_ref()?.clone();
    let title = if player.title().is_empty() {
        "Sem título"
    } else {
        player.title()
    };
    let artist = if player.artist().is_empty() {
        player.identity()
    } else {
        player.artist()
    };
    let path = {
        let artwork = Artwork::read();
        if artwork.source == player.art_url() {
            artwork.file.clone()
        } else {
            None
        }
    };
    let cover = Rectangle::new()
        .width(COVER_SIZE)
        .height(COVER_SIZE)
        .radius(shape::MEDIUM);
    let cover = if let Some(path) = path {
        cover.fill(image_preview::thumbnail(
            Image::cover(path),
            COVER_SIZE,
            COVER_SIZE,
        ))
    } else {
        cover
            .fill(theme.secondary_container)
            .align_child(Center, Center)
            .child(material::icon(
                icon::ALBUM,
                component::ICON,
                theme.on_secondary_container,
            ))
    };

    let playback_icon = if player.playing() {
        icon::PAUSE
    } else {
        icon::PLAY
    };
    let controls = Row::new(vec![
        Box::new(control(
            "previous",
            icon::SKIP_PREVIOUS,
            theme,
            false,
            player.clone(),
            MediaPlayer::previous,
        )),
        Box::new(control(
            "play",
            playback_icon,
            theme,
            true,
            player.clone(),
            MediaPlayer::play_pause,
        )),
        Box::new(control(
            "next",
            icon::SKIP_NEXT,
            theme,
            false,
            player.clone(),
            MediaPlayer::next,
        )),
    ])
    .height(component::ICON_BUTTON)
    .gap(space::XS)
    .align(Center);
    let details = Column::new(vec![
        Box::new(
            Text::new(title)
                .size(type_size::TITLE_SMALL)
                .weight(amane::Weight::Medium)
                .color(theme.text)
                .elide(),
        ),
        Box::new(
            Text::new(artist)
                .size(type_size::BODY_SMALL)
                .color(theme.muted)
                .elide(),
        ),
        Box::new(controls),
    ])
    .width(Parent)
    .height(Parent)
    .gap(space::XS)
    .justify(Center)
    .align(Start);
    Some(
        Rectangle::new()
            .width(width)
            .height(HEIGHT)
            .padding(space::MD)
            .radius(shape::EXTRA_LARGE)
            .fill(theme.surface(SurfaceLayer::LockField))
            .child(
                Row::new(vec![Box::new(cover), Box::new(details)])
                    .width(Parent)
                    .height(Parent)
                    .gap(space::MD)
                    .align(Center),
            ),
    )
}

fn control(
    key: &str,
    glyph: &'static str,
    theme: ThemeColors,
    primary: bool,
    player: MediaPlayer,
    activate: fn(&MediaPlayer),
) -> Rectangle {
    let (fill, foreground) = if primary {
        (theme.accent, theme.on_accent)
    } else {
        (theme.secondary_container, theme.on_secondary_container)
    };
    let content = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .radius(shape::FULL)
        .fill(fill)
        .align_child(Center, Center)
        .child(material::icon(glyph, component::ICON_COMPACT, foreground));
    Rectangle::new()
        .width(component::ICON_BUTTON)
        .height(component::ICON_BUTTON)
        .child(interaction::action(
            content,
            component::ICON_BUTTON,
            format!("lock-media-{key}"),
            interaction::StateLayer {
                color: foreground,
                radius: shape::FULL.into(),
            },
            move || {
                if Lock::read().active() {
                    activate(&player);
                }
            },
        ))
}
