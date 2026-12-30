use std::collections::hash_map::DefaultHasher;
use std::env;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use amane::{
    Argument, Blend, Bus, Canvas, Cap, Center, Color, Column, Image, Key, Media, Padding, Parent,
    Path, Pointer, Rectangle, Row, ScrollArea, Service, Shape, Stack, Start, Text, Widget,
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
const SPECTRUM_OUTER_RADIUS: f32 = (COVER_SIZE - SPECTRUM_BAR_WIDTH - material_space::XS) * 0.5;
const SPECTRUM_MIN_LENGTH: f32 = 0.5;
const PLAYER_WIDTH: f32 = 452.0;
const MIN_LYRICS_WIDTH: f32 = 480.0;
const MAX_LYRICS_WIDTH: f32 = 626.0;
const COLUMN_GAP: f32 = material_space::LG;
pub(super) const CONTENT_HEIGHT: f32 = 528.0;
const EMPTY_WIDTH: f32 = 832.0;
const EMPTY_HEIGHT: f32 = 424.0;
const EMPTY_EMBLEM_SIZE: f32 = 88.0;
const DETAILS_HEIGHT: f32 =
    CONTENT_HEIGHT - COVER_SIZE - 2.0 * material_space::LG - material_space::SM;
const LYRICS_HEADER_HEIGHT: f32 = 32.0;
const LYRICS_SCROLL_ID: &str = "vshell-dashboard-media-lyrics";
const LYRICS_VIEWPORT_HEIGHT: f32 =
    CONTENT_HEIGHT - 2.0 * material_space::LG - LYRICS_HEADER_HEIGHT - material_space::MD;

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

pub(super) fn handle_key(
    key: Key,
    focus: Option<Control>,
    available_width: f32,
) -> Option<Control> {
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
            material::interaction::expressive_press(current.key());
            current.activate();
            Some(current)
        }
        Key::Up | Key::Down => {
            navigate_lyrics(key == Key::Down, lyrics_width(available_width));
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

fn navigate_lyrics(forward: bool, width: f32) {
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
    let key = track_key(player);
    let (position, track) = Playback::timeline(player.name(), player.title(), player.position());
    drop(media);
    let extras = TrackExtras::read();
    if extras.track_key != key {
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
    let text_width = width - 2.0 * material_space::LG;
    let farthest =
        (plain_lyrics_text(&lines).height_in(text_width) - LYRICS_VIEWPORT_HEIGHT).max(0.0);
    let current = ScrollArea::offset(LYRICS_SCROLL_ID).min(farthest);
    ScrollArea::set_offset(LYRICS_SCROLL_ID, (current + step).clamp(0.0, farthest));
}

#[derive(Default)]
struct TrackExtras {
    enabled: bool,
    track_key: String,
    lyrics: String,
    lyrics_source: String,
}

impl Service for TrackExtras {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        const POLL_INTERVAL: Duration = Duration::from_millis(120);
        loop {
            if Self::read().enabled {
                let loaded_key = Self::read().track_key.clone();
                let active = Media::read().active().and_then(|player| {
                    let key = track_key(player);
                    (key != loaded_key).then(|| {
                        (
                            key,
                            player.name().to_owned(),
                            player.title().to_owned(),
                            player.artist().to_owned(),
                            player.album().to_owned(),
                            player.length(),
                        )
                    })
                });

                if let Some((key, player, title, artist, album, duration)) = active {
                    let current = || {
                        Self::read().enabled
                            && Media::read()
                                .active()
                                .is_some_and(|player| track_key(player) == key)
                    };
                    let (lyrics, lyrics_source) =
                        fetch_lyrics(&player, &title, &artist, &album, duration, &current);
                    if current() {
                        let mut state = Self::write();
                        state.track_key = key;
                        state.lyrics = lyrics;
                        state.lyrics_source = lyrics_source;
                    }
                }
            }
            thread::sleep(POLL_INTERVAL);
        }
    }
}

#[derive(Default)]
struct TrackArtwork {
    source: String,
    path: Option<PathBuf>,
}

impl Service for TrackArtwork {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        const POLL_INTERVAL: Duration = Duration::from_millis(120);
        const RETRY_INTERVAL: Duration = Duration::from_secs(3);
        let mut retry_at = Instant::now();

        loop {
            if TrackExtras::read().enabled {
                let source = Media::read().art_url().to_owned();
                let (source_changed, artwork_missing) = {
                    let state = Self::read();
                    (source != state.source, state.path.is_none())
                };
                if source_changed
                    || (artwork_missing && !source.is_empty() && Instant::now() >= retry_at)
                {
                    let path = resolve_artwork(&source);
                    retry_at = Instant::now() + RETRY_INTERVAL;
                    if (source_changed || path.is_some()) && source == Media::read().art_url() {
                        *Self::write() = Self { source, path };
                    }
                }
            }
            thread::sleep(POLL_INTERVAL);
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
    Playback::enable(false);
    set_enabled(false);
    visualizer::clear();
}

struct PlayerSnapshot {
    key: String,
    name: String,
    title: String,
    artist: String,
    identity: String,
    album: String,
    art_url: String,
    playing: bool,
    position: Duration,
    length: Duration,
}

fn lyrics_width(available_width: f32) -> f32 {
    (available_width - PLAYER_WIDTH - COLUMN_GAP).clamp(MIN_LYRICS_WIDTH, MAX_LYRICS_WIDTH)
}

pub(super) fn content_size(available_width: f32) -> (f32, f32) {
    if Media::read().active().is_some() {
        (
            PLAYER_WIDTH + COLUMN_GAP + lyrics_width(available_width),
            CONTENT_HEIGHT,
        )
    } else {
        (EMPTY_WIDTH.min(available_width.max(1.0)), EMPTY_HEIGHT)
    }
}

pub(super) fn view(
    theme: ThemeColors,
    focus: Option<Control>,
    navigation_width: f32,
    available_width: f32,
) -> Rectangle {
    Playback::enable(true);
    let snapshot = {
        let media = Media::read();
        media.active().map(|player| PlayerSnapshot {
            key: track_key(player),
            name: player.name().to_owned(),
            title: player.title().to_owned(),
            artist: player.artist().to_owned(),
            identity: player.identity().to_owned(),
            album: player.album().to_owned(),
            art_url: player.art_url().to_owned(),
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
    let extras_match = extras.track_key == player.key;
    let lyrics = extras_match
        .then(|| extras.lyrics.clone())
        .unwrap_or_default();
    let lyrics_source = extras_match
        .then(|| extras.lyrics_source.clone())
        .unwrap_or_default();
    let loading_lyrics = !extras_match;
    let album = if player.album.trim().is_empty() {
        "Álbum não informado".to_owned()
    } else {
        player.album
    };
    drop(extras);

    let artwork_path = {
        let artwork = TrackArtwork::read();
        (artwork.source == player.art_url)
            .then(|| artwork.path.clone())
            .flatten()
    };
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

    let controls = Row::new(
        [Control::Previous, Control::PlayPause, Control::Next]
            .into_iter()
            .map(|action| {
                Box::new(control_button(theme, action, focus, playing)) as Box<dyn Widget>
            })
            .collect(),
    )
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
    let lyrics_width = lyrics_width(available_width);
    let content_width = PLAYER_WIDTH + COLUMN_GAP + lyrics_width;
    let lyrics_panel = lyrics_panel(
        lyrics_width,
        lyric_session,
        &lyrics,
        &lyrics_source,
        loading_lyrics,
        position,
        seek_target.as_ref(),
        theme,
    );

    Rectangle::new()
        .width(content_width)
        .height(CONTENT_HEIGHT)
        .fill(Color::TRANSPARENT)
        .child(
            Row::new(vec![Box::new(player_panel), Box::new(lyrics_panel)])
                .width(content_width)
                .height(CONTENT_HEIGHT)
                .gap(COLUMN_GAP)
                .align(Start)
                .justify(Start),
        )
}

fn no_player_view(theme: ThemeColors, navigation_width: f32) -> Rectangle {
    let emblem = Stack::new(vec![
        Box::new(crate::material_shapes::cookie_canvas(
            EMPTY_EMBLEM_SIZE,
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
                    material::component::ICON_LARGE + material_space::XS,
                    theme.on_secondary_container,
                )),
        ),
    ])
    .width(EMPTY_EMBLEM_SIZE)
    .height(EMPTY_EMBLEM_SIZE);
    let message = Column::new(vec![
        Box::new(emblem),
        Box::new(
            Text::new("Nenhum player ativo")
                .size(material_type::HEADLINE_SMALL)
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
    theme: ThemeColors,
    action: Control,
    focus: Option<Control>,
    playing: bool,
) -> Rectangle {
    let primary = action == Control::PlayPause;
    let icon = match action {
        Control::Previous => material::icon::SKIP_PREVIOUS,
        Control::PlayPause if playing => material::icon::PLAY,
        Control::PlayPause => material::icon::PAUSE,
        Control::Next => material::icon::SKIP_NEXT,
    };
    let size = if primary {
        48.0
    } else {
        material::component::ICON_BUTTON
    };
    let radius = if primary {
        let progress = material::interaction::expressive_shape(action.key(), playing);
        f32::blend(size * 0.5, material_shape::MEDIUM, progress)
            .clamp(material_shape::SMALL, size * 0.5)
    } else {
        size * 0.5
    };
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
        .radius(radius)
        .fill(fill)
        .align_child(Center, Center)
        .child(material_icon(icon, material::component::ICON, ink));
    if focus == Some(action) {
        button = button.border(2.0, if primary { ink } else { theme.accent });
    }
    Rectangle::new()
        .width(width)
        .height(size)
        .child(material::interaction::expressive_action(
            button,
            size,
            action.key().to_owned(),
            material::interaction::StateLayer {
                color: ink,
                radius: radius.into(),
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
    width: f32,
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
        let (reader, manual_scroll) = lyrics_browser::view(
            session,
            &lines,
            active_in_song,
            width - 2.0 * material_space::LG,
            seek,
            theme,
        );
        browsing = manual_scroll;
        Box::new(reader)
    } else {
        let text = plain_lyrics_text(&lines).color(theme.text);
        let text_height = text.height_in(width - 2.0 * material_space::LG);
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
        .width(width)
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

fn fetch_lyrics(
    player: &str,
    title: &str,
    artist: &str,
    album: &str,
    duration: Duration,
    current: &impl Fn() -> bool,
) -> (String, String) {
    let arguments = [Argument::from("org.mpris.MediaPlayer2.Player")];
    let properties = Bus::session().call(
        player,
        "/org/mpris/MediaPlayer2",
        "org.freedesktop.DBus.Properties",
        "GetAll",
        &arguments,
    );
    let metadata = properties.get("Metadata");
    let mpris_lyrics = metadata.get("xesam:asText").text().trim().to_owned();
    if !mpris_lyrics.is_empty() {
        return (mpris_lyrics, "MPRIS".to_owned());
    }

    let track_url = metadata.get("xesam:url").text().to_owned();
    if let Some(lyrics) = local_lyrics(&track_url, artist, title) {
        return (lyrics, "ARQUIVO LOCAL".to_owned());
    }
    if current()
        && let Some(lyrics) = fetch_lrclib_lyrics(artist, title, album, duration)
    {
        return (lyrics, "LRCLIB".to_owned());
    }
    if current()
        && let Some(lyrics) = fetch_netease_lyrics(artist, title, current)
    {
        return (lyrics, "NETEASE".to_owned());
    }

    (String::new(), String::new())
}

fn track_key(player: &amane::MediaPlayer) -> String {
    format!(
        "{}\n{}\n{}\n{}\n{}",
        player.name(),
        player.title(),
        player.artist(),
        player.album(),
        player.art_url()
    )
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

fn fetch_netease_lyrics(artist: &str, title: &str, current: &impl Fn() -> bool) -> Option<String> {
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
    if !current() {
        return None;
    }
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
        let path = path
            .strip_prefix("localhost")
            .filter(|local| local.starts_with('/'))
            .unwrap_or(path);
        let decoded = percent_decode(path);
        let path = PathBuf::from(decoded);
        return (path.is_absolute() && artwork_file_exists(&path)).then_some(path);
    }

    if source.starts_with('/') {
        let path = PathBuf::from(source);
        return artwork_file_exists(&path).then_some(path);
    }

    if !(source.starts_with("https://") || source.starts_with("http://")) {
        return None;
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

    if artwork_file_exists(&destination) {
        return Some(destination);
    }

    static NEXT_DOWNLOAD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = NEXT_DOWNLOAD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temporary = destination.with_extension(format!("{}-{id}.part", std::process::id()));
    let status = Command::new("curl")
        .args([
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--max-time",
            "8",
            "--max-filesize",
            "8388608",
            "--proto",
            "=http,https",
            "--proto-redir",
            "=http,https",
            "-o",
        ])
        .arg(&temporary)
        .arg("--")
        .arg(source)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    if status.is_ok_and(|status| status.success())
        && fs::metadata(&temporary).is_ok_and(|file| (1..=8 * 1024 * 1024).contains(&file.len()))
        && fs::rename(&temporary, &destination).is_ok()
    {
        Some(destination)
    } else {
        let _ = fs::remove_file(temporary);
        None
    }
}

fn artwork_file_exists(path: &std::path::Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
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
}
