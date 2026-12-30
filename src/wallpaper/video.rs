use std::collections::VecDeque;
use std::fs;
use std::io::{self, BufRead, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use amane::{Image, Service};

const FRAME_LIMIT: usize = 4 * 1024 * 1024;
const PLAYBACK_WIDTH: u32 = 1920;
const PLAYBACK_HEIGHT: u32 = 1200;
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const THUMBNAIL_LIMIT: usize = 8;
const PNG_HEADER: [u8; 8] = *b"\x89PNG\r\n\x1a\n";

fn demuxer(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "mp4" | "m4v" | "mov" => Some("mov"),
        "webm" | "mkv" => Some("matroska"),
        "gif" => Some("gif"),
        _ => None,
    }
}

pub(super) fn supported(path: &Path) -> bool {
    demuxer(path).is_some()
}

fn decode(command: &mut Command, path: &Path, looping: bool, filter: &str) -> io::Result<()> {
    let format = demuxer(path).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "formato de vídeo não suportado",
        )
    })?;
    let path = fs::canonicalize(path)?;
    if !fs::metadata(&path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "vídeo precisa ser um arquivo",
        ));
    }

    command.args([
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-protocol_whitelist",
        "file,pipe",
        "-f",
        format,
        "-threads",
        "2",
        "-max_pixels",
        "33554432",
    ]);
    if looping {
        command.args(["-stream_loop", "-1", "-re"]);
    }
    command.arg("-i").arg(path).args([
        "-map",
        "0:V:0",
        "-an",
        "-sn",
        "-dn",
        "-filter_threads",
        "1",
        "-vf",
        filter,
        "-threads",
        "1",
    ]);
    if !looping {
        command.args(["-frames:v", "1"]);
    }
    command.stdin(Stdio::null()).stderr(Stdio::null());
    Ok(())
}

fn png_output(command: &mut Command) -> &mut Command {
    command.args([
        "-c:v",
        "png",
        "-pix_fmt",
        "rgb24",
        "-compression_level",
        "0",
    ])
}

fn pam_output(command: &mut Command) -> &mut Command {
    command.args(["-c:v", "pam", "-pix_fmt", "rgb24", "-f", "image2pipe"])
}

const POSTER_FILTER: &str =
    "scale=w=min(iw\\,1280):h=min(ih\\,720):force_original_aspect_ratio=decrease,setsar=1";

fn playback_filter() -> String {
    format!(
        "fps=24,scale=w=min(iw\\,{PLAYBACK_WIDTH}):h=min(ih\\,{PLAYBACK_HEIGHT}):force_original_aspect_ratio=decrease:flags=lanczos,setsar=1"
    )
}

pub(super) fn prepare_poster(path: &Path, output: &Path) -> io::Result<()> {
    let mut command = Command::new("timeout");
    command.args(["--kill-after=1s", "12s", "ffmpeg"]);
    decode(&mut command, path, false, POSTER_FILTER)?;
    let status = png_output(&mut command)
        .args(["-y", "-f", "image2", "-update", "1"])
        .arg(output)
        .stdout(Stdio::null())
        .status()?;
    if status.success() && output.metadata().is_ok_and(|meta| meta.len() > 0) {
        Ok(())
    } else {
        Err(io::Error::other("FFmpeg não conseguiu extrair um quadro"))
    }
}

fn read_frame(input: &mut impl Read, frame: &mut Vec<u8>) -> io::Result<Image> {
    let mut signature = [0; 8];
    input.read_exact(&mut signature)?;
    if signature != PNG_HEADER {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "assinatura PNG inválida",
        ));
    }
    frame.clear();
    frame.extend_from_slice(&signature);
    loop {
        let mut chunk = [0; 8];
        input.read_exact(&mut chunk)?;
        let len = u32::from_be_bytes(chunk[..4].try_into().unwrap()) as usize;
        // A chunk is length, type, data and CRC. Bound allocations before reading data.
        if len > FRAME_LIMIT - 12 || frame.len() > FRAME_LIMIT - 12 - len {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "quadro excedeu o limite",
            ));
        }
        frame.extend_from_slice(&chunk);
        let start = frame.len();
        frame.resize(start + len + 4, 0);
        input.read_exact(&mut frame[start..])?;
        if &chunk[4..] == b"IEND" {
            return Image::cover_blurred_png(frame, 0)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "quadro PNG inválido"));
        }
    }
}

fn read_rgb_frame(input: &mut impl BufRead, pixels: &mut Vec<u8>) -> io::Result<Image> {
    fn invalid_header() -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, "cabeçalho RGB inválido")
    }

    let (width, height) = {
        // FFmpeg's PAM encoder emits this header before each tightly packed frame.
        let mut header = input.by_ref().take(256).lines();
        let mut line = || header.next().ok_or_else(invalid_header)?;
        if line()? != "P7" {
            return Err(invalid_header());
        }
        let width = line()?
            .strip_prefix("WIDTH ")
            .and_then(|n| n.parse::<u32>().ok());
        let height = line()?
            .strip_prefix("HEIGHT ")
            .and_then(|n| n.parse::<u32>().ok());
        let (Some(width @ 1..=PLAYBACK_WIDTH), Some(height @ 1..=PLAYBACK_HEIGHT)) =
            (width, height)
        else {
            return Err(invalid_header());
        };
        if line()? != "DEPTH 3"
            || line()? != "MAXVAL 255"
            || line()? != "TUPLTYPE RGB"
            || line()? != "ENDHDR"
        {
            return Err(invalid_header());
        }
        (width, height)
    };
    pixels.resize((width * height * 3) as usize, 0);
    input.read_exact(pixels)?;
    Image::cover_rgb(width, height, pixels).ok_or_else(invalid_header)
}

#[derive(Default)]
struct Playback {
    path: Option<PathBuf>,
    generation: u64,
    frame: Option<Image>,
    previous: Option<(PathBuf, Image)>,
}

impl Service for Playback {
    fn new() -> Self {
        Self::default()
    }
    fn listen() {}
}

pub(super) fn select(path: Option<&Path>) {
    let path = path.filter(|path| supported(path));
    if Playback::read().path.as_deref() == path {
        return;
    }
    let mut state = Playback::write();
    if let Some(previous) = state.path.take().zip(state.frame.take()) {
        state.previous = Some(previous);
    }
    state.path = path.map(Path::to_owned);
    state.generation = state.generation.wrapping_add(1);
    drop(state);
    let _ = playback_worker().try_send(());
}

impl Playback {
    fn live_frame(&self, path: &Path) -> Option<Image> {
        self.frame
            .as_ref()
            .filter(|_| self.path.as_deref() == Some(path))
            .cloned()
    }
}

pub(super) fn live_frame(path: &Path) -> Option<Image> {
    Playback::read().live_frame(path)
}

pub(super) fn frame(path: &Path) -> Option<Image> {
    if !supported(path) {
        return None;
    }
    let state = Playback::read();
    if let Some(frame) = state.live_frame(path) {
        return Some(frame);
    }
    state
        .previous
        .as_ref()
        .filter(|(previous, _)| previous == path)
        .map(|(_, image)| image.clone())
}

fn playback_worker() -> &'static mpsc::SyncSender<()> {
    static WAKE: OnceLock<mpsc::SyncSender<()>> = OnceLock::new();
    WAKE.get_or_init(|| {
        let (sender, wake) = mpsc::sync_channel(1);
        thread::spawn(move || {
            while wake.recv().is_ok() {
                loop {
                    wake.try_iter().for_each(drop);
                    let (path, generation) = {
                        let state = Playback::read();
                        (state.path.clone(), state.generation)
                    };
                    let Some(path) = path else { break };
                    if let Err(error) = play(&path, generation)
                        && Playback::read().generation == generation
                    {
                        eprintln!(
                            "Wallpaper: não foi possível reproduzir {}: {error}",
                            path.display()
                        );
                    }
                    if Playback::read().generation == generation {
                        break;
                    }
                }
            }
        });
        sender
    })
}

fn play(path: &Path, generation: u64) -> io::Result<()> {
    let mut command = Command::new("ffmpeg");
    decode(&mut command, path, true, &playback_filter())?;
    let mut child = pam_output(&mut command)
        .arg("pipe:1")
        .stdout(Stdio::piped())
        .spawn()?;
    let mut stdout = io::BufReader::new(child.stdout.take().expect("FFmpeg stdout is piped"));
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::scope(|scope| {
        scope.spawn(move || {
            let mut buffer = Vec::new();
            while let Ok(frame) = read_rgb_frame(&mut stdout, &mut buffer) {
                if sender.send(frame).is_err() {
                    break;
                }
            }
        });
        let mut latest = Instant::now();
        let result = loop {
            if Playback::read().generation != generation {
                break Ok(());
            }
            match receiver.recv_timeout(Duration::from_millis(80)) {
                Ok(frame) => {
                    latest = Instant::now();
                    let mut state = Playback::write();
                    if state.generation != generation {
                        break Ok(());
                    }
                    state.frame = Some(frame);
                }
                Err(mpsc::RecvTimeoutError::Timeout) if latest.elapsed() < FRAME_TIMEOUT => {}
                Err(_) => break Err(io::Error::other("fluxo de quadros interrompido")),
            }
        };
        drop(receiver);
        let _ = child.kill();
        let _ = child.wait();
        result
    })
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct ThumbnailSource {
    path: PathBuf,
    modified: Option<SystemTime>,
    length: u64,
}

impl ThumbnailSource {
    pub(super) fn new(path: &Path) -> Option<Self> {
        supported(path).then_some(())?;
        let metadata = fs::metadata(path).ok()?;
        Some(Self {
            path: path.to_owned(),
            modified: metadata.modified().ok(),
            length: metadata.len(),
        })
    }
}

enum Thumbnail {
    Loading,
    Ready(Option<Image>),
}

#[derive(Default)]
struct Thumbnails(VecDeque<(ThumbnailSource, Thumbnail)>);

impl Service for Thumbnails {
    fn new() -> Self {
        Self::default()
    }
    fn listen() {}
}

pub(super) fn thumbnail(key: &ThumbnailSource) -> Option<Image> {
    if let Some((_, entry)) = Thumbnails::read().0.iter().find(|(saved, _)| saved == key) {
        return match entry {
            Thumbnail::Loading => None,
            Thumbnail::Ready(image) => image.clone(),
        };
    }
    let mut state = Thumbnails::write();
    if thumbnails_worker().try_send(key.clone()).is_err() {
        // The outstanding requests will wake the selector before it queues more work.
        return None;
    }
    state.0.push_back((key.clone(), Thumbnail::Loading));
    None
}

fn thumbnails_worker() -> &'static mpsc::SyncSender<ThumbnailSource> {
    static WORK: OnceLock<mpsc::SyncSender<ThumbnailSource>> = OnceLock::new();
    WORK.get_or_init(|| {
        let (sender, jobs) = mpsc::sync_channel::<ThumbnailSource>(8);
        thread::spawn(move || {
            while let Ok(key) = jobs.recv() {
                let image = extract_thumbnail(&key.path);
                let mut state = Thumbnails::write();
                if let Some((_, entry)) = state.0.iter_mut().find(|(saved, _)| saved == &key) {
                    *entry = Thumbnail::Ready(image);
                }
                if state
                    .0
                    .iter()
                    .filter(|(_, entry)| matches!(entry, Thumbnail::Ready(_)))
                    .count()
                    > THUMBNAIL_LIMIT
                    && let Some(oldest) = state
                        .0
                        .iter()
                        .position(|(_, entry)| matches!(entry, Thumbnail::Ready(_)))
                {
                    state.0.remove(oldest);
                }
            }
        });
        sender
    })
}

fn extract_thumbnail(path: &Path) -> Option<Image> {
    let mut command = Command::new("timeout");
    command.args(["--kill-after=1s", "8s", "ffmpeg"]);
    let filter =
        "scale=w=min(iw\\,680):h=min(ih\\,480):force_original_aspect_ratio=decrease,setsar=1";
    decode(&mut command, path, false, filter).ok()?;
    let mut child = png_output(&mut command)
        .args(["-f", "image2pipe", "pipe:1"])
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let frame = read_frame(&mut child.stdout.take()?, &mut Vec::new());
    let successful = child.wait().ok()?.success();
    if successful { frame.ok() } else { None }
}

#[cfg(test)]
#[test]
fn live_preview_never_reuses_the_previous_wallpaper() {
    let current = Path::new("current.mp4");
    let previous = Path::new("previous.mp4");
    let frame = Image::cover_rgb(1, 1, &[12, 34, 56]).unwrap();
    let mut playback = Playback {
        path: Some(current.to_path_buf()),
        previous: Some((previous.to_path_buf(), frame.clone())),
        ..Default::default()
    };
    assert!(playback.live_frame(current).is_none());
    assert!(playback.live_frame(previous).is_none());
    playback.frame = Some(frame);
    assert!(playback.live_frame(current).is_some());
    assert!(playback.live_frame(previous).is_none());
}

#[cfg(test)]
#[test]
fn oversized_png_chunks_are_rejected_before_reading_the_payload() {
    let mut data = PNG_HEADER.to_vec();
    data.extend_from_slice(&u32::MAX.to_be_bytes());
    data.extend_from_slice(b"IDAT");
    let error = read_frame(&mut data.as_slice(), &mut Vec::new())
        .err()
        .expect("oversized frame");
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

#[cfg(test)]
#[test]
fn oversized_rgb_frames_are_rejected_before_reading_pixels() {
    let mut frame =
        &b"P7\nWIDTH 1921\nHEIGHT 1200\nDEPTH 3\nMAXVAL 255\nTUPLTYPE RGB\nENDHDR\n"[..];
    let mut pixels = Vec::new();
    assert!(read_rgb_frame(&mut frame, &mut pixels).is_err());
    assert!(pixels.is_empty());
}

#[cfg(test)]
#[test]
#[ignore = "requires FFmpeg"]
fn ffmpeg_generates_a_poster_and_loops_a_nested_video() {
    let directory = std::env::temp_dir().join(format!("v-shell-video-test-{}", std::process::id()));
    fs::create_dir_all(directory.join("Anim")).unwrap();
    let source = directory.join("Anim/wallpaper.mp4");
    let poster = directory.join("poster.png");
    let status = Command::new("timeout")
        .args([
            "5s",
            "ffmpeg",
            "-nostdin",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=64x48:rate=24:duration=0.3",
            "-c:v",
            "mpeg4",
        ])
        .arg(&source)
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(super::collect_wallpapers(&directory), [source.clone()]);
    prepare_poster(&source, &poster).unwrap();
    let mut buffer = Vec::new();
    assert!(read_frame(&mut fs::File::open(&poster).unwrap(), &mut buffer).is_ok());
    assert!(extract_thumbnail(&source).is_some());

    let mut command = Command::new("timeout");
    command.args(["--kill-after=1s", "5s", "ffmpeg"]);
    decode(&mut command, &source, true, &playback_filter()).unwrap();
    let mut child = pam_output(&mut command)
        .args(["-frames:v", "15", "pipe:1"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stream = io::BufReader::new(child.stdout.take().unwrap());
    let frames = (0..15)
        .map_while(|_| read_rgb_frame(&mut stream, &mut buffer).ok())
        .count();
    drop(stream);
    let status = child.wait().unwrap();
    fs::remove_dir_all(directory).unwrap();
    assert!(status.success());
    assert_eq!(frames, 15, "the source contains fewer than 15 frames");
}
