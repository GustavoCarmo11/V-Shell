use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::env;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use amane::{
    Animation, Argument, Blend, Bus, Canvas, Cap, Center, Color, Column, Image, Key, Media,
    Padding, Parent, Path, Pointer, Rectangle, Row, ScrollArea, Service, Shape, Stack, Start, Text,
    Widget,
};

use crate::material::{
    self, icon as material_icon, shape as material_shape, space as material_space,
    type_size as material_type,
};
use crate::theme::{SurfaceLayer, ThemeColors};

use super::{
    playback::{Playback, Track},
    visualizer,
};

mod lyrics_browser;

const COVER_SIZE: f32 = 280.0;
const COVER_DIAMETER: f32 = 192.0;
const SPECTRUM_INNER_RADIUS: f32 = COVER_DIAMETER * 0.5 + material_space::XS;
const SPECTRUM_BAR_WIDTH: f32 = 6.0;
const SPECTRUM_OUTER_RADIUS: f32 = (COVER_SIZE - SPECTRUM_BAR_WIDTH) * 0.5 - material_space::XS;
const SPECTRUM_MIN_LENGTH: f32 = 1.0;
const PLAYER_WIDTH: f32 = 368.0;
const LYRICS_WIDTH: f32 = 504.0;
const COLUMN_GAP: f32 = material_space::LG;
const CONTENT_WIDTH: f32 = PLAYER_WIDTH + COLUMN_GAP + LYRICS_WIDTH;
const CONTENT_HEIGHT: f32 = 528.0;
const EMPTY_WIDTH: f32 = 752.0;
const EMPTY_HEIGHT: f32 = 376.0;
const DETAILS_HEIGHT: f32 =
    CONTENT_HEIGHT - COVER_SIZE - 2.0 * material_space::LG - material_space::SM;
const LYRICS_HEADER_HEIGHT: f32 = 32.0;
const LYRICS_SCROLL_ID: &str = "vshell-dashboard-media-lyrics";
const LYRICS_VIEWPORT_HEIGHT: f32 =
    CONTENT_HEIGHT - 2.0 * material_space::LG - LYRICS_HEADER_HEIGHT - material_space::MD;
const LYRICS_TEXT_WIDTH: f32 = LYRICS_WIDTH - 2.0 * material_space::LG;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Control {
    Previous,
    PlayPause,
    Next,
}

impl Control {
    fn key(self) -> &'static str {
        match self {
            Self::Previous => "media-previous",
            Self::PlayPause => "media-play-pause",
            Self::Next => "media-next",
        }
    }

    fn activate(self) {
        Playback::transport(match self {
            Self::Previous => "Previous",
            Self::PlayPause => "PlayPause",
            Self::Next => "Next",
        });
    }
}

pub(super) fn handle_key(key: Key, focus: Option<Control>) -> Option<Control> {
    if Media::read().active().is_none() {
        return None;
    }
    let current = focus.unwrap_or(Control::PlayPause);
    match key {
        Key::Left => Some(match current {
            Control::Previous | Control::PlayPause => Control::Previous,
            Control::Next => Control::PlayPause,
        }),
        Key::Right => Some(match current {
            Control::Previous => Control::PlayPause,
            Control::PlayPause | Control::Next => Control::Next,
        }),
        Key::Enter | Key::Space => {
            material::interaction::press(current.key());
            current.activate();
            Some(current)
        }
        Key::Up | Key::Down => {
            navigate_lyrics(key == Key::Down);
            focus
        }
        _ => focus,
    }
}

fn plain_lyrics_text(lines: &[LyricLine]) -> Text {
    let contents = lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    Text::new(contents).size(material_type::BODY_MEDIUM).wrap()
}

fn navigate_lyrics(forward: bool) {
    let step = if forward {
        material_space::XL
    } else {
        -material_space::XL
    };
    if lyrics_browser::scroll(step) {
        return;
    }
    let media = Media::read();
    let Some(player) = media.active() else {
        return;
    };
    let key = lyrics_key(player.title(), player.artist());
    let (position, track) = Playback::timeline(player.name(), player.title(), player.position());
    drop(media);
    let extras = TrackExtras::read();
    if extras.lyrics_key != key {
        return;
    }
    let lines = parse_lyrics(&extras.lyrics);
    let mut times = lines.iter().filter_map(|line| line.at);
    if lines.iter().any(|line| line.at.is_some()) {
        if let Some(track) = track {
            let time = if forward {
                times.find(|&at| at > position)
            } else {
                let mut previous = None;
                for at in times.take_while(|&at| at <= position) {
                    if at < position.saturating_sub(Duration::from_millis(350)) {
                        previous = Some(at);
                    }
                }
                previous
            };
            if let Some(time) = time {
                Playback::seek(&track, time);
            }
        }
        return;
    }
    let farthest =
        (plain_lyrics_text(&lines).height_in(LYRICS_TEXT_WIDTH) - LYRICS_VIEWPORT_HEIGHT).max(0.0);
    let current = ScrollArea::offset(LYRICS_SCROLL_ID).min(farthest);
    ScrollArea::set_offset(LYRICS_SCROLL_ID, (current + step).clamp(0.0, farthest));
}

#[derive(Default)]
struct TrackExtras {
    enabled: bool,
    track_key: String,
    lyrics_key: String,
    artwork: Option<PathBuf>,
    album: String,
    lyrics: String,
    lyrics_source: String,
}

impl Service for TrackExtras {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        loop {
            if !Self::read().enabled {
                thread::sleep(Duration::from_millis(800));
                continue;
            }

            let active = {
                let media = Media::read();
                media.active().map(|player| {
                    (
                        player.name().to_owned(),
                        player.title().to_owned(),
                        player.artist().to_owned(),
                        player.art_url().to_owned(),
                        player.length(),
                    )
                })
            };

            let Some((player, title, artist, art_url, duration)) = active else {
                let previous_key = Self::read().track_key.clone();
                if !previous_key.is_empty() {
                    let mut state = Self::write();
                    state.track_key.clear();
                    state.lyrics_key.clear();
                    state.artwork = None;
                    state.album.clear();
                    state.lyrics.clear();
                    state.lyrics_source.clear();
                }
                thread::sleep(Duration::from_secs(2));
                continue;
            };

            let key = format!("{player}\n{title}\n{artist}\n{art_url}");
            let current_key = Self::read().track_key.clone();
            if key != current_key {
                // Resolve artwork and metadata before taking the service write lock.
                let artwork = resolve_artwork(&art_url);
                let (album, lyrics, lyrics_source) =
                    fetch_track_extras(&player, &title, &artist, duration);

                let mut state = Self::write();
                state.track_key = key;
                state.lyrics_key = lyrics_key(&title, &artist);
                state.artwork = artwork;
                state.album = album;
                state.lyrics = lyrics;
                state.lyrics_source = lyrics_source;
            }

            thread::sleep(Duration::from_secs(2));
        }
    }
}

pub(super) fn set_enabled(enabled: bool) {
    let current = TrackExtras::read().enabled;
    if current != enabled {
        TrackExtras::write().enabled = enabled;
    }
}

pub(super) fn disable() {
    lyrics_browser::reset();
    LYRICS_MOTION.with_borrow_mut(|motion| {
        if motion.session.is_some() {
            *motion = LyricsMotion::default();
        }
    });
    Playback::enable(false);
    set_enabled(false);
    visualizer::clear();
}

struct PlayerSnapshot {
    name: String,
    title: String,
    artist: String,
    identity: String,
    playing: bool,
    position: Duration,
    length: Duration,
}

pub(super) fn content_size() -> (f32, f32) {
    if Media::read().active().is_some() {
        (CONTENT_WIDTH, CONTENT_HEIGHT)
    } else {
        // Keep the empty state compact.
        (EMPTY_WIDTH, EMPTY_HEIGHT)
    }
}

pub(super) fn view(theme: ThemeColors, focus: Option<Control>, navigation_width: f32) -> Rectangle {
    Playback::enable(true);
    let snapshot = {
        let media = Media::read();
        media.active().map(|player| PlayerSnapshot {
            name: player.name().to_owned(),
            title: player.title().to_owned(),
            artist: player.artist().to_owned(),
            identity: player.identity().to_owned(),
            playing: player.playing(),
            position: player.position(),
            length: player.length(),
        })
    };

    let Some(player) = snapshot else {
        set_enabled(true);
        visualizer::clear();
        return no_player_view(theme, navigation_width);
    };

    set_enabled(true);
    let playing = Playback::playing(&player.name, player.playing);
    let (position, seek_target) = Playback::timeline(&player.name, &player.title, player.position);
    visualizer::set_enabled(playing);

    let extras = TrackExtras::read();
    let extras_match = extras.lyrics_key == lyrics_key(&player.title, &player.artist);
    let lyrics = extras_match
        .then(|| extras.lyrics.clone())
        .unwrap_or_default();
    let lyrics_source = extras_match
        .then(|| extras.lyrics_source.clone())
        .unwrap_or_default();
    let loading_lyrics = !extras_match;
    let album = if !extras_match || extras.album.trim().is_empty() {
        "Álbum não informado".to_owned()
    } else {
        extras.album.clone()
    };
    let artwork_path = extras_match.then(|| extras.artwork.clone()).flatten();
    drop(extras);

    let spectrum = visualizer::snapshot();
    let art = artwork_view(theme, artwork_path, spectrum);
    let inner_details_width = PLAYER_WIDTH - 2.0 * material_space::LG;
    let progress_bar = seek_bar(
        inner_details_width,
        position,
        player.length,
        seek_target.clone(),
        theme,
    );

    let time_row = Row::new(vec![
        Box::new(
            Text::new(format_duration(position))
                .size(material::type_size::LABEL_SMALL)
                .color(theme.muted),
        ),
        Box::new(
            Text::new(format_duration(player.length))
                .size(material::type_size::LABEL_SMALL)
                .color(theme.muted),
        ),
    ])
    .width(inner_details_width)
    .height(16.0)
    .gap(material_space::SM)
    .align(Center)
    .justify(amane::SpaceBetween);

    let play_pause_icon = if playing {
        material::icon::PAUSE
    } else {
        material::icon::PLAY
    };
    let controls = Row::new(vec![
        Box::new(control_button(
            material::icon::SKIP_PREVIOUS,
            theme,
            Control::Previous,
            focus,
            material::component::ICON_BUTTON,
        )),
        Box::new(control_button(
            play_pause_icon,
            theme,
            Control::PlayPause,
            focus,
            48.0,
        )),
        Box::new(control_button(
            material::icon::SKIP_NEXT,
            theme,
            Control::Next,
            focus,
            material::component::ICON_BUTTON,
        )),
    ])
    .width(inner_details_width)
    .height(48.0)
    .gap(material_space::LG)
    .align(Center)
    .justify(Center);

    let details = Column::new(vec![
        Box::new(
            Text::new(player.identity)
                .elide()
                .size(material::type_size::LABEL_SMALL)
                .color(theme.accent),
        ),
        Box::new(
            Text::new(player.title.clone())
                .size(material_type::HEADLINE_SMALL)
                .color(theme.text)
                .elide(),
        ),
        Box::new(
            Text::new(player.artist.clone())
                .size(material::type_size::BODY_LARGE)
                .color(theme.muted)
                .elide(),
        ),
        Box::new(
            Text::new(album)
                .size(material::type_size::BODY_SMALL)
                .color(theme.accent)
                .elide(),
        ),
        Box::new(progress_bar),
        Box::new(time_row),
        Box::new(controls),
    ])
    .width(Parent)
    .height(DETAILS_HEIGHT)
    .gap((material_space::SM + material_space::XS) * 0.5)
    .align(Start)
    .justify(Center);

    let player_panel = Rectangle::new()
        .width(PLAYER_WIDTH)
        .height(CONTENT_HEIGHT)
        .radius(material_shape::CARD)
        .fill(theme.surface(SurfaceLayer::DashboardMediaCard))
        .padding(material_space::LG)
        .child(
            Column::new(vec![Box::new(art), Box::new(details)])
                .width(Parent)
                .height(Parent)
                .gap(material_space::SM)
                .align(Center)
                .justify(Start),
        );

    let lyric_session = {
        let mut key = DefaultHasher::new();
        (&player.name, &player.title, &player.artist, &lyrics).hash(&mut key);
        key.finish()
    };
    let lyrics_panel = lyrics_panel(
        lyric_session,
        &lyrics,
        &lyrics_source,
        loading_lyrics,
        position,
        seek_target.as_ref(),
        theme,
    );

    Rectangle::new()
        .width(CONTENT_WIDTH)
        .height(CONTENT_HEIGHT)
        .fill(Color::TRANSPARENT)
        .child(
            Row::new(vec![Box::new(player_panel), Box::new(lyrics_panel)])
                .width(CONTENT_WIDTH)
                .height(CONTENT_HEIGHT)
                .gap(COLUMN_GAP)
                .align(Start)
                .justify(Start),
        )
}

fn no_player_view(theme: ThemeColors, navigation_width: f32) -> Rectangle {
    let emblem = Stack::new(vec![
        Box::new(crate::material_shapes::cookie_canvas(
            72.0,
            6,
            theme.secondary_container,
        )),
        Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .align_child(Center, Center)
                .child(material_icon(
                    material::icon::ALBUM,
                    material::component::ICON_LARGE,
                    theme.on_secondary_container,
                )),
        ),
    ])
    .width(72.0)
    .height(72.0);
    let message = Column::new(vec![
        Box::new(emblem),
        Box::new(
            Text::new("Nenhum player ativo")
                .size(material_type::TITLE_LARGE)
                .color(theme.text),
        ),
        Box::new(
            Text::new("Abra um player compatível com MPRIS.")
                .size(material_type::BODY_MEDIUM)
                .color(theme.muted),
        ),
    ])
    .width(Parent)
    .gap(material_space::MD)
    .align(Center);
    Rectangle::new()
        .width(Parent)
        .height(Parent)
        // Balance the navigation slot on the right to center on the full panel.
        .padding(Padding {
            left: navigation_width,
            ..Default::default()
        })
        .align_child(Center, Center)
        .child(message)
}

fn artwork_view(
    theme: ThemeColors,
    artwork: Option<PathBuf>,
    (bands, gain): (visualizer::BandLevels, f32),
) -> Rectangle {
    let disc = Rectangle::new()
        .width(COVER_DIAMETER)
        .height(COVER_DIAMETER)
        .radius(material_shape::FULL)
        .fill(theme.workspace_group_surface)
        .align_child(Center, Center)
        .clip();
    let cover = if let Some(path) = artwork.filter(|path| path.is_file()) {
        disc.child(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .radius(material_shape::FULL)
                .fill(crate::image_preview::thumbnail(
                    Image::cover(path),
                    COVER_DIAMETER,
                    COVER_DIAMETER,
                )),
        )
    } else {
        disc.child(material_icon(material::icon::ALBUM, 54.0, theme.muted))
    };

    let cover_center = Rectangle::new()
        .width(COVER_SIZE)
        .height(COVER_SIZE)
        .align_child(Center, Center)
        .child(cover);

    let bars = spectrum_bars(&bands, gain)
        .stroke(SPECTRUM_BAR_WIDTH, theme.accent)
        .cap(Cap::Round);
    let spectrum = Canvas::new()
        .width(COVER_SIZE)
        .height(COVER_SIZE)
        .shapes(vec![Box::new(bars)]);

    Rectangle::new().width(COVER_SIZE).height(COVER_SIZE).child(
        Stack::new(vec![Box::new(spectrum), Box::new(cover_center)])
            .width(Parent)
            .height(Parent),
    )
}

fn spectrum_bars(bands: &visualizer::BandLevels, gain: f32) -> Path {
    let center = COVER_SIZE * 0.5;
    let angle_step = std::f32::consts::TAU / bands.len() as f32;
    let mut bars = Path::new();
    for (index, level) in bands.iter().copied().enumerate() {
        let angle = index as f32 * angle_step;
        let (sin, cos) = angle.sin_cos();
        let radius = spectrum_radius(level, gain);
        bars = bars
            .move_to(
                center + sin * SPECTRUM_INNER_RADIUS,
                center - cos * SPECTRUM_INNER_RADIUS,
            )
            .line_to(center + sin * radius, center - cos * radius);
    }
    bars
}

fn spectrum_radius(level: u8, gain: f32) -> f32 {
    let minimum = SPECTRUM_INNER_RADIUS + SPECTRUM_MIN_LENGTH;
    let intensity = f32::from(level) / 100.0 * gain;
    f32::blend(minimum, SPECTRUM_OUTER_RADIUS, intensity)
}

fn seek_bar(
    width: f32,
    position: Duration,
    length: Duration,
    seek: Option<Track>,
    theme: ThemeColors,
) -> Rectangle {
    use material::component;
    let length = seek.as_ref().map_or(length, |track| track.length);
    let fraction = if length.is_zero() {
        0.0
    } else {
        (position.as_secs_f32() / length.as_secs_f32()).clamp(0.0, 1.0)
    };
    let handle_width = component::SLIDER_HANDLE_WIDTH;
    let travel = width - handle_width;
    let handle_x = travel * fraction;
    let track = |start: f32, end: f32, color| {
        Rectangle::new()
            .width((end - start).max(0.0))
            .height(material_space::SM)
            .radius(material_shape::EXTRA_SMALL)
            .fill(color)
            .translate(start, (24.0 - material_space::SM) * 0.5)
    };
    let gap = material_space::XS;
    let bar = Rectangle::new().width(width).height(24.0).child(
        Stack::new(vec![
            Box::new(track(0.0, handle_x - gap, theme.accent)),
            Box::new(track(
                (handle_x + handle_width + gap).min(width),
                width,
                theme.divider,
            )),
            Box::new(
                Rectangle::new()
                    .width(handle_width)
                    .height(20.0)
                    .radius(material_shape::FULL)
                    .fill(theme.accent)
                    .translate(handle_x, 2.0),
            ),
        ])
        .width(Parent)
        .height(Parent),
    );
    if let Some(seek) = seek {
        bar.cursor(Pointer).on_drag(move |point| {
            let ratio = ((point.x - handle_width * 0.5) / travel).clamp(0.0, 1.0);
            Playback::seek(&seek, seek.length.mul_f64(f64::from(ratio)));
        })
    } else {
        bar
    }
}

fn control_button(
    icon: &'static str,
    theme: ThemeColors,
    action: Control,
    focus: Option<Control>,
    size: f32,
) -> Rectangle {
    let primary = action == Control::PlayPause;
    let (fill, ink) = if primary {
        (theme.accent, theme.on_accent)
    } else {
        (theme.secondary_container, theme.on_secondary_container)
    };
    let width = if primary {
        size + material_space::XL
    } else {
        size
    };
    let mut button = Rectangle::new()
        .width(Parent)
        .height(size)
        .radius(material_shape::FULL)
        .fill(fill)
        .align_child(Center, Center)
        .child(material_icon(icon, material::component::ICON, ink));
    if focus == Some(action) {
        button = button.border(2.0, if primary { ink } else { theme.accent });
    }
    Rectangle::new()
        .width(width)
        .height(size)
        .child(material::interaction::action(
            button,
            size,
            action.key().to_owned(),
            material::interaction::StateLayer {
                color: ink,
                radius: material_shape::FULL.into(),
            },
            move || action.activate(),
        ))
}

fn format_duration(duration: Duration) -> String {
    let total = duration.as_secs();
    format!("{}:{:02}", total / 60, total % 60)
}

struct LyricLine {
    at: Option<Duration>,
    text: String,
}

fn parse_lyrics(raw: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    for raw_line in raw.lines() {
        let mut rest = raw_line.trim();
        let mut timestamps = Vec::new();
        while let Some(tag) = rest.strip_prefix('[') {
            let Some((value, tail)) = tag.split_once(']') else {
                break;
            };
            if let Some(timestamp) = parse_lyric_timestamp(value) {
                timestamps.push(timestamp);
                rest = tail.trim_start();
            } else if value.contains(':') {
                // Ignore LRC metadata tags such as [ar:], [ti:] and [offset:].
                rest = tail.trim_start();
            } else {
                break;
            }
        }

        let text = rest.trim();
        if text.is_empty() {
            continue;
        }
        if timestamps.is_empty() {
            lines.push(LyricLine {
                at: None,
                text: text.to_owned(),
            });
        } else {
            lines.extend(timestamps.into_iter().map(|at| LyricLine {
                at: Some(at),
                text: text.to_owned(),
            }));
        }
    }
    lines.sort_by_key(|line| line.at);
    lines
}

fn parse_lyric_timestamp(value: &str) -> Option<Duration> {
    let (minutes, seconds) = value.split_once(':')?;
    let minutes = minutes.parse::<u64>().ok()?;
    let seconds = seconds.parse::<f64>().ok()?;
    if !seconds.is_finite() || !(0.0..60.0).contains(&seconds) {
        return None;
    }
    let millis = minutes
        .saturating_mul(60_000)
        .saturating_add((seconds * 1_000.0).round() as u64);
    Some(Duration::from_millis(millis))
}

fn lyrics_panel(
    session: u64,
    raw: &str,
    source: &str,
    loading: bool,
    position: Duration,
    seek: Option<&Track>,
    theme: ThemeColors,
) -> Rectangle {
    lyrics_browser::set_session(session);
    let lines = parse_lyrics(raw);
    let timed_start = lines.partition_point(|line| line.at.is_none());
    let mut browsing = false;
    let content: Box<dyn Widget> = if loading {
        Box::new(super::loading_state(
            "Buscando a letra…",
            LYRICS_VIEWPORT_HEIGHT,
            theme,
        ))
    } else if raw.trim().is_empty() {
        Box::new(
            Column::new(vec![
                Box::new(material_icon(
                    material::icon::LYRICS,
                    material::component::ICON_LARGE,
                    theme.muted,
                )),
                Box::new(
                    Text::new("Nenhuma letra encontrada para esta faixa.")
                        .size(material_type::BODY_MEDIUM)
                        .color(theme.muted),
                ),
            ])
            .width(Parent)
            .height(LYRICS_VIEWPORT_HEIGHT)
            .align(Center)
            .justify(Center)
            .gap(material_space::MD),
        )
    } else if timed_start < lines.len() {
        let timed = &lines[timed_start..];
        let active = timed
            .partition_point(|line| line.at.is_some_and(|at| at <= position))
            .saturating_sub(1);
        let active_in_song = timed_start + active;
        if let Some(reader) = lyrics_browser::view(session, &lines, active_in_song, seek, theme) {
            browsing = true;
            Box::new(reader)
        } else {
            let following = synced_lyrics(session, timed, active, seek, theme);
            Box::new(following.on_scroll(move |scroll| {
                lyrics_browser::begin(session, &lines, active_in_song, scroll.y);
            }))
        }
    } else {
        let text = plain_lyrics_text(&lines).color(theme.text);
        let text_height = text.height_in(LYRICS_TEXT_WIDTH);
        Box::new(
            ScrollArea::new(
                LYRICS_SCROLL_ID,
                Rectangle::new()
                    .width(Parent)
                    .height(text_height)
                    .child(text),
            )
            .width(Parent)
            .height(LYRICS_VIEWPORT_HEIGHT),
        )
    };

    let mut header: Vec<Box<dyn Widget>> = vec![
        Box::new(material_icon(
            material::icon::LYRICS,
            material::component::ICON,
            theme.accent,
        )),
        Box::new(
            Text::new("Letra")
                .size(material_type::TITLE_LARGE)
                .color(theme.text),
        ),
        Box::new(
            Text::new(source)
                .size(material::type_size::LABEL_SMALL)
                .color(theme.muted)
                .elide(),
        ),
    ];
    if browsing {
        header.push(Box::new(lyrics_browser::follow_button(theme)));
    }
    Rectangle::new()
        .width(LYRICS_WIDTH)
        .height(CONTENT_HEIGHT)
        .radius(material_shape::CARD)
        .fill(theme.surface(SurfaceLayer::DashboardMediaCard))
        .padding(material_space::LG)
        .child(
            Column::new(vec![
                Box::new(
                    Row::new(header)
                        .width(Parent)
                        .height(LYRICS_HEADER_HEIGHT)
                        .gap(material_space::SM)
                        .align(Center)
                        .justify(Start),
                ),
                content,
            ])
            .width(Parent)
            .height(Parent)
            .gap(material_space::MD)
            .align(Start)
            .justify(Start),
        )
}

#[derive(Clone, Copy)]
struct LyricPlacement {
    index: usize,
    center: f32,
    emphasized: bool,
}

struct LyricMotion {
    center: Animation<f32>,
    opacity: Animation<f32>,
    emphasis: Animation<f32>,
    exiting: bool,
}

#[derive(Default)]
struct LyricsMotion {
    session: Option<u64>,
    active: usize,
    rows: BTreeMap<usize, LyricMotion>,
}

thread_local! {
    static LYRICS_MOTION: RefCell<LyricsMotion> = RefCell::default();
}

impl LyricsMotion {
    fn retarget(&mut self, session: u64, active: usize, placements: &[LyricPlacement]) {
        let new_song = self.session != Some(session);
        if new_song {
            self.rows.clear();
            self.session = Some(session);
        }
        let shift = match active.cmp(&self.active) {
            std::cmp::Ordering::Less => -material_space::XL,
            std::cmp::Ordering::Greater => material_space::XL,
            std::cmp::Ordering::Equal => 0.0,
        };
        for (&index, motion) in &mut self.rows {
            if !motion.exiting && !placements.iter().any(|row| row.index == index) {
                motion.exiting = true;
                motion.center.to(motion.center.value() - shift);
                motion.opacity.to(0.0);
            }
        }

        for row in placements {
            let emphasis = if row.emphasized { 1.0 } else { 0.0 };
            let motion = self.rows.entry(row.index).or_insert_with(|| {
                let center = if new_song {
                    row.center
                } else {
                    row.center + shift
                };
                LyricMotion {
                    center: Animation::new(center)
                        .duration(material::motion::SPATIAL_FAST)
                        .easing(amane::Easing::InOut),
                    opacity: Animation::new(if new_song { 1.0 } else { 0.0 })
                        .duration(material::motion::EFFECTS_FAST),
                    emphasis: Animation::new(emphasis)
                        .duration(material::motion::EFFECTS_FAST)
                        .easing(amane::Easing::InOut),
                    exiting: false,
                }
            });
            motion.center.to(row.center);
            motion.opacity.to(1.0);
            motion.emphasis.to(emphasis);
            motion.exiting = false;
        }
        self.active = active;
    }
}

fn lyric_text(line: &LyricLine, emphasis: f32, theme: ThemeColors) -> (Text, f32, amane::Align) {
    let font_size = f32::blend(
        material_type::BODY_LARGE,
        material_type::HEADLINE_MEDIUM,
        emphasis,
    );
    let color = Color::blend(theme.muted, theme.accent, emphasis);
    let text = Text::new(line.text.clone()).size(font_size).color(color);
    let text_width = LYRICS_TEXT_WIDTH - 2.0 * material_space::MD;
    let single_line = matches!(text.width(), amane::Size::Fixed(width) if width <= text_width);
    let (text, align) = if single_line {
        (text, amane::Align::Center)
    } else {
        (text.wrap().elide().max_lines(3), amane::Align::Start)
    };
    let height = text.height_in(text_width) + 2.0 * material_space::SM;
    (text, height, align)
}

fn lyric_placements(lines: &[LyricLine], active: usize, theme: ThemeColors) -> Vec<LyricPlacement> {
    // Place the emphasized line at the midpoint of the full card, accounting
    // for the title and gap above this viewport.
    let center = (LYRICS_VIEWPORT_HEIGHT - LYRICS_HEADER_HEIGHT - material_space::MD) / 2.0;
    let (_, height, _) = lyric_text(&lines[active], 1.0, theme);
    let mut above = center - height / 2.0;
    let mut below = center + height / 2.0;
    let mut rows = vec![LyricPlacement {
        index: active,
        center,
        emphasized: true,
    }];
    for index in (active.saturating_sub(3)..active).rev() {
        let (_, height, _) = lyric_text(&lines[index], 0.0, theme);
        above -= material_space::MD + height;
        if above < 0.0 {
            break;
        }
        rows.push(LyricPlacement {
            index,
            center: above + height / 2.0,
            emphasized: false,
        });
    }
    for index in active + 1..(active + 4).min(lines.len()) {
        let (_, height, _) = lyric_text(&lines[index], 0.0, theme);
        below += material_space::MD;
        if below + height > LYRICS_VIEWPORT_HEIGHT {
            break;
        }
        rows.push(LyricPlacement {
            index,
            center: below + height / 2.0,
            emphasized: false,
        });
        below += height;
    }
    rows
}

fn synced_lyrics(
    session: u64,
    lines: &[LyricLine],
    active: usize,
    seek: Option<&Track>,
    theme: ThemeColors,
) -> Rectangle {
    let positions = lyric_placements(lines, active, theme);
    let rows = LYRICS_MOTION.with_borrow_mut(|motion| {
        motion.retarget(session, active, &positions);
        let mut items: Vec<Box<dyn Widget>> = Vec::new();
        motion.rows.retain(|&index, row| {
            let opacity = row.opacity.value();
            if row.exiting && opacity <= 0.0 {
                return false;
            }
            let line = &lines[index];
            let (text, height, align) = lyric_text(line, row.emphasis.value(), theme);
            let content = Rectangle::new()
                .width(Parent)
                .height(height)
                .padding(amane::Padding {
                    left: material_space::MD,
                    right: material_space::MD,
                    top: material_space::SM,
                    bottom: material_space::SM,
                })
                .align_child(align, Start)
                .child(text);
            let item = if !row.exiting
                && let (Some(track), Some(time)) = (seek.cloned(), line.at)
            {
                material::interaction::action(
                    content,
                    height,
                    format!("lyric-{session}-{index}"),
                    material::interaction::StateLayer {
                        color: theme.accent,
                        radius: material_shape::SMALL.into(),
                    },
                    move || Playback::seek(&track, time),
                )
            } else {
                content
            };
            items.push(Box::new(
                item.translate(0.0, row.center.value() - height / 2.0)
                    .opacity(opacity),
            ));
            true
        });
        items
    });
    Rectangle::new()
        .width(Parent)
        .height(LYRICS_VIEWPORT_HEIGHT)
        .clip()
        .child(Stack::new(rows).width(Parent).height(Parent))
}

fn fetch_track_extras(
    player: &str,
    title: &str,
    artist: &str,
    duration: Duration,
) -> (String, String, String) {
    let arguments = [Argument::from("org.mpris.MediaPlayer2.Player")];
    let properties = Bus::session().call(
        player,
        "/org/mpris/MediaPlayer2",
        "org.freedesktop.DBus.Properties",
        "GetAll",
        &arguments,
    );
    let metadata = properties.get("Metadata");
    let album = metadata.get("xesam:album").text().to_owned();
    let mpris_lyrics = metadata.get("xesam:asText").text().trim().to_owned();
    if !mpris_lyrics.is_empty() {
        return (album, mpris_lyrics, "MPRIS".to_owned());
    }

    let track_url = metadata.get("xesam:url").text().to_owned();
    if let Some(lyrics) = local_lyrics(&track_url, artist, title) {
        return (album, lyrics, "ARQUIVO LOCAL".to_owned());
    }
    if let Some(lyrics) = fetch_lrclib_lyrics(artist, title, &album, duration) {
        return (album, lyrics, "LRCLIB".to_owned());
    }
    if let Some(lyrics) = fetch_netease_lyrics(artist, title) {
        return (album, lyrics, "NETEASE".to_owned());
    }

    (album, String::new(), String::new())
}

fn lyrics_key(title: &str, artist: &str) -> String {
    format!("{}\n{}", artist.trim(), title.trim())
}

fn curl_json(
    url: &str,
    query: &[(&str, String)],
    headers: &[(&str, &str)],
) -> Option<serde_json::Value> {
    let mut command = Command::new("curl");
    command.args([
        "--fail",
        "--location",
        "--silent",
        "--show-error",
        "--max-time",
        "6",
        "--max-filesize",
        "1048576",
        "--get",
        url,
    ]);
    for (name, value) in headers {
        command.arg("--header").arg(format!("{name}: {value}"));
    }
    for (name, value) in query {
        command
            .arg("--data-urlencode")
            .arg(format!("{name}={value}"));
    }

    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

fn fetch_lrclib_lyrics(
    artist: &str,
    title: &str,
    album: &str,
    duration: Duration,
) -> Option<String> {
    if artist.trim().is_empty() || title.trim().is_empty() {
        return None;
    }
    let mut query = vec![
        ("track_name", title.to_owned()),
        ("artist_name", artist.to_owned()),
    ];
    if !album.trim().is_empty() {
        query.push(("album_name", album.to_owned()));
    }
    if !duration.is_zero() {
        query.push(("duration", duration.as_secs().to_string()));
    }
    let response = curl_json(
        "https://lrclib.net/api/get",
        &query,
        &[(
            "User-Agent",
            "V-Shell (https://github.com/GustavoCarmo11/V-Shell)",
        )],
    )?;
    response
        .get("syncedLyrics")
        .and_then(serde_json::Value::as_str)
        .filter(|lyrics| !lyrics.trim().is_empty())
        .or_else(|| {
            response
                .get("plainLyrics")
                .and_then(serde_json::Value::as_str)
                .filter(|lyrics| !lyrics.trim().is_empty())
        })
        .map(str::to_owned)
}

fn fetch_netease_lyrics(artist: &str, title: &str) -> Option<String> {
    if artist.trim().is_empty() || title.trim().is_empty() {
        return None;
    }
    let headers = [
        (
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64; rv:120.0) Gecko/20100101 Firefox/120.0",
        ),
        ("Referer", "https://music.163.com/"),
    ];
    let search = curl_json(
        "https://music.163.com/api/search/get",
        &[
            ("s", format!("{title} {artist}")),
            ("type", "1".to_owned()),
            ("limit", "5".to_owned()),
        ],
        &headers,
    )?;
    let songs = search.get("result")?.get("songs")?.as_array()?;
    let normalized_title = normalize_track_text(title);
    let normalized_artist = normalize_track_text(artist);
    let song = songs.iter().find(|song| {
        let candidate_title = song
            .get("name")
            .and_then(serde_json::Value::as_str)
            .map(normalize_track_text)
            .unwrap_or_default();
        if candidate_title != normalized_title {
            return false;
        }
        song.get("artists")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|artists| {
                artists.iter().any(|candidate| {
                    candidate
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .map(normalize_track_text)
                        .is_some_and(|candidate_artist| {
                            candidate_artist == normalized_artist
                                || candidate_artist.contains(&normalized_artist)
                                || normalized_artist.contains(&candidate_artist)
                        })
                })
            })
    })?;
    let id = song.get("id")?.as_i64()?.to_string();
    let response = curl_json(
        "https://music.163.com/api/song/lyric",
        &[
            ("id", id),
            ("lv", "1".to_owned()),
            ("kv", "1".to_owned()),
            ("tv", "-1".to_owned()),
        ],
        &headers,
    )?;
    response
        .get("lrc")?
        .get("lyric")?
        .as_str()
        .filter(|lyrics| !lyrics.trim().is_empty())
        .map(str::to_owned)
}

fn normalize_track_text(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn local_lyrics(track_url: &str, artist: &str, title: &str) -> Option<String> {
    let mut candidates = Vec::new();
    if let Some(path) = track_url.strip_prefix("file://") {
        let path = path.strip_prefix("localhost").unwrap_or(path);
        let path = PathBuf::from(percent_decode(path));
        if path.is_file() {
            candidates.push(path.with_extension("lrc"));
        }
    }

    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        let directory = home.join("Music").join("lyrics");
        let artist = safe_filename_part(artist);
        let title = safe_filename_part(title);
        candidates.push(directory.join(format!("{artist} - {title}.lrc")));
        candidates.push(directory.join(artist).join(format!("{title}.lrc")));
    }

    candidates.into_iter().find_map(|path| {
        let metadata = fs::metadata(&path).ok()?;
        if metadata.len() > 512 * 1024 {
            return None;
        }
        let lyrics = fs::read_to_string(path).ok()?;
        (!lyrics.trim().is_empty()).then_some(lyrics)
    })
}

fn safe_filename_part(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if matches!(character, '/' | '\\' | '\0') {
                '_'
            } else {
                character
            }
        })
        .collect()
}

fn resolve_artwork(source: &str) -> Option<PathBuf> {
    if source.is_empty() {
        return None;
    }

    if let Some(path) = source.strip_prefix("file://") {
        let path = path.strip_prefix("localhost").unwrap_or(path);
        let decoded = percent_decode(path);
        let path = PathBuf::from(decoded);
        return path.is_file().then_some(path);
    }

    if source.starts_with('/') {
        let path = PathBuf::from(source);
        return path.is_file().then_some(path);
    }

    if !(source.starts_with("https://") || source.starts_with("http://")) {
        let path = PathBuf::from(source);
        return path.is_file().then_some(path);
    }

    let cache_dir = cache_dir()?.join("vshell").join("media");
    fs::create_dir_all(&cache_dir).ok()?;

    let mut hasher = DefaultHasher::new();
    source.hash(&mut hasher);
    let hash = hasher.finish();
    let extension = source
        .split('?')
        .next()
        .and_then(|url| url.rsplit('.').next())
        .filter(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "webp"
            )
        })
        .unwrap_or("jpg");
    let destination = cache_dir.join(format!("{hash:016x}.{extension}"));

    if destination.is_file() {
        return Some(destination);
    }

    let status = Command::new("curl")
        .args([
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--max-time",
            "8",
            "-o",
        ])
        .arg(&destination)
        .arg(source)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;

    if status.success() && destination.is_file() {
        Some(destination)
    } else {
        let _ = fs::remove_file(destination);
        None
    }
}

fn cache_dir() -> Option<PathBuf> {
    env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or_default();
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                decoded.push(byte);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod motion_tests {
    use super::*;

    #[test]
    fn spectrum_bars_keep_a_minimum_when_silent_or_paused() {
        let minimum = SPECTRUM_INNER_RADIUS + SPECTRUM_MIN_LENGTH;
        assert_eq!(spectrum_radius(0, 1.0), minimum);
        assert_eq!(spectrum_radius(100, 0.0), minimum);
        assert_eq!(
            spectrum_radius(100, 0.5),
            (minimum + SPECTRUM_OUTER_RADIUS) * 0.5
        );
        assert_eq!(spectrum_radius(100, 1.0), SPECTRUM_OUTER_RADIUS);
    }

    #[test]
    fn lyric_changes_keep_outgoing_rows_and_reset_on_a_new_song() {
        let mut motion = LyricsMotion::default();
        let row = |index| LyricPlacement {
            index,
            center: 220.0,
            emphasized: true,
        };
        motion.retarget(1, 0, &[row(0)]);
        motion.retarget(1, 1, &[row(1)]);
        assert!(motion.rows[&0].exiting);
        assert!(!motion.rows[&1].exiting);
        motion.retarget(2, 0, &[row(0)]);
        assert_eq!(motion.rows.len(), 1);
        assert!(!motion.rows[&0].exiting);
    }
}
