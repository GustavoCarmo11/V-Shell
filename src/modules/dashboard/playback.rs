use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use amane::{Argument, Bus, Media, Service, Value};

const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const POLL: Duration = Duration::from_millis(180);
const CONFIRM: Duration = Duration::from_millis(800);
const SCRUB_INTERVAL: Duration = Duration::from_millis(45);

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Track {
    player: String,
    id: String,
    pub length: Duration,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Live {
    player: String,
    title: String,
    position: Duration,
    playing: bool,
    track: Option<Track>,
}

struct Pending<T> {
    target: T,
    until: Instant,
    sent: bool,
}

impl<T> Pending<T> {
    fn new(target: T) -> Self {
        Self {
            target,
            until: Instant::now() + CONFIRM,
            sent: false,
        }
    }
}

enum Operation {
    Transport(String, &'static str, Option<Instant>),
    Seek,
}

pub(super) struct Playback {
    enabled: bool,
    live: Live,
    playing: Option<Pending<(String, bool)>>,
    seek: Option<Pending<(Track, Duration)>>,
    seek_queued: bool,
    commands: mpsc::Sender<Operation>,
    receiver: Mutex<Option<mpsc::Receiver<Operation>>>,
}

impl Service for Playback {
    fn new() -> Self {
        let (commands, receiver) = mpsc::channel();
        Self {
            commands,
            receiver: Mutex::new(Some(receiver)),
            enabled: false,
            live: Live::default(),
            playing: None,
            seek: None,
            seek_queued: false,
        }
    }

    fn listen() {
        let receiver = Self::read()
            .receiver
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .expect("playback service starts one worker");
        let mut next_seek = Instant::now();
        let bus = Bus::session();
        loop {
            match receiver.recv_timeout(POLL) {
                Ok(Operation::Transport(player, method, until)) => {
                    bus.call(&player, PATH, PLAYER, method, &[]);
                    if let Some(until) = until
                        && let Some(pending) =
                            Self::write().playing.as_mut().filter(|p| p.until == until)
                    {
                        pending.sent = true;
                    }
                }
                Ok(Operation::Seek) => {
                    // Drag updates the preview immediately. A single queued seek
                    // samples the latest target when the player can accept it.
                    thread::sleep(next_seek.saturating_duration_since(Instant::now()));
                    let desired = {
                        let mut state = Self::write();
                        state.seek_queued = false;
                        state
                            .seek
                            .as_ref()
                            .map(|seek| (seek.target.clone(), seek.until))
                    };
                    if let Some(((track, position), until)) = desired {
                        let micros = position.as_micros().min(i64::MAX as u128) as i64;
                        bus.call(
                            &track.player,
                            PATH,
                            PLAYER,
                            "SetPosition",
                            &[Argument::Path(track.id), Argument::Long(micros)],
                        );
                        if let Some(seek) = Self::write()
                            .seek
                            .as_mut()
                            .filter(|seek| seek.until == until)
                        {
                            seek.sent = true;
                        }
                        next_seek = Instant::now() + SCRUB_INTERVAL;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            if Self::read().enabled {
                refresh(bus);
            }
        }
    }
}

impl Playback {
    pub fn enable(enabled: bool) {
        if Self::read().enabled != enabled {
            let mut state = Self::write();
            state.enabled = enabled;
            if !enabled {
                state.live = Live::default();
                state.playing = None;
                state.seek = None;
            }
        }
    }

    pub fn playing(player: &str, fallback: bool) -> bool {
        let state = Self::read();
        if let Some(pending) = &state.playing
            && pending.target.0 == player
            && Instant::now() < pending.until
        {
            return pending.target.1;
        }
        if state.live.player == player {
            state.live.playing
        } else {
            fallback
        }
    }

    pub fn timeline(player: &str, title: &str, fallback: Duration) -> (Duration, Option<Track>) {
        let state = Self::read();
        if state.live.player != player || state.live.title != title {
            return (fallback, None);
        }
        let track = state.live.track.clone();
        let position = state
            .seek
            .as_ref()
            .filter(|seek| Some(&seek.target.0) == track.as_ref() && Instant::now() < seek.until)
            .map_or(state.live.position, |seek| seek.target.1);
        (position, track)
    }

    pub fn transport(method: &'static str) {
        let Some((player, playing)) = Media::read()
            .active()
            .map(|player| (player.name().to_owned(), player.playing()))
        else {
            return;
        };
        let (method, until) = if method == "PlayPause" {
            let desired = !Self::playing(&player, playing);
            let pending = Pending::new((player.clone(), desired));
            let until = pending.until;
            Self::write().playing = Some(pending);
            (if desired { "Play" } else { "Pause" }, Some(until))
        } else {
            (method, None)
        };
        let _ = Self::read()
            .commands
            .send(Operation::Transport(player, method, until));
    }

    pub fn seek(track: &Track, position: Duration) {
        let mut state = Self::write();
        if state.live.track.as_ref() != Some(track) {
            return;
        }
        state.seek = Some(Pending::new((track.clone(), position.min(track.length))));
        if !state.seek_queued {
            state.seek_queued = state.commands.send(Operation::Seek).is_ok();
        }
    }
}

fn refresh(bus: Bus) {
    let active = Media::read()
        .active()
        .map(|player| player.name().to_owned());
    let live = active
        .and_then(|name| read_live(bus, name))
        .unwrap_or_default();
    let now = Instant::now();
    let state = Playback::read();
    let play_confirmed = |pending: &Pending<(String, bool)>| {
        pending.target.0 != live.player
            || now >= pending.until
            || (pending.sent && pending.target.1 == live.playing)
    };
    let seek_confirmed = |pending: &Pending<(Track, Duration)>| {
        Some(&pending.target.0) != live.track.as_ref()
            || now >= pending.until
            || (pending.sent
                && pending.target.1.abs_diff(live.position) <= Duration::from_millis(220))
    };
    if state.live == live
        && !state.playing.as_ref().is_some_and(play_confirmed)
        && !state.seek.as_ref().is_some_and(seek_confirmed)
    {
        return;
    }
    drop(state);
    let mut state = Playback::write();
    if !state.enabled {
        return;
    }
    if state.playing.as_ref().is_some_and(play_confirmed) {
        state.playing = None;
    }
    if state.seek.as_ref().is_some_and(seek_confirmed) {
        state.seek = None;
    }
    state.live = live;
}

fn read_live(bus: Bus, player: String) -> Option<Live> {
    let properties = bus.call(
        &player,
        PATH,
        "org.freedesktop.DBus.Properties",
        "GetAll",
        &[PLAYER.into()],
    );
    if matches!(properties, Value::Nothing) {
        return None;
    }
    let metadata = properties.get("Metadata");
    let id = metadata.get("mpris:trackid").text();
    let length = Duration::from_micros(metadata.get("mpris:length").number() as u64);
    let seekable = properties.get("CanSeek").bool()
        && !length.is_zero()
        && id.starts_with('/')
        && id != "/org/mpris/MediaPlayer2/TrackList/NoTrack"
        && id[1..].split('/').all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        });
    Some(Live {
        track: seekable.then(|| Track {
            player: player.clone(),
            id: id.to_owned(),
            length,
        }),
        player,
        title: metadata.get("xesam:title").text().to_owned(),
        playing: properties.get("PlaybackStatus").text() == "Playing",
        position: Duration::from_micros(properties.get("Position").number() as u64),
    })
}
