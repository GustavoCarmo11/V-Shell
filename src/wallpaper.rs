use std::{
    collections::{HashMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, OnceLock, mpsc},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use amane::{Animation, Easing, Image, Lock, Service};

mod video;

use crate::theme::Theme;

// --------------------------------------------------
// CONFIGURATION
// --------------------------------------------------

const MAX_CACHE_ENTRIES: usize = 3;
const CROSSFADE_DURATION: Duration = crate::material::motion::EFFECTS_SLOW;
const PALETTE_VERSION: &str = "version=8";
static PALETTE_PREPARATION: Mutex<()> = Mutex::new(());

// --------------------------------------------------
// WALLPAPER SERVICE
// --------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewStatus {
    Loading,
    Ready,
    Failed,
    SaveFailed,
}

#[derive(Debug)]
struct Preview {
    id: u64,
    path: PathBuf,
    status: PreviewStatus,
    apply_when_ready: bool,
}

pub struct WallpaperService {
    files: Arc<[PathBuf]>,
    optimized: HashMap<PathBuf, PathBuf>,
    video_sources: HashMap<PathBuf, video::ThumbnailSource>,
    current: Option<PathBuf>,
    displayed: Option<PathBuf>,
    previous: Option<PathBuf>,
    preview: Option<Preview>,
    next_preview: u64,
    state_file: PathBuf,

    fade: Animation<f32>,
    transition_pending: bool,
}

impl Service for WallpaperService {
    fn new() -> Self {
        let directory = wallpaper_directory();
        let state_file = wallpaper_state_file();

        // Caelestia-style discovery: scan the wallpaper directory recursively,
        // so category folders can be used without losing nested images.
        let mut files = collect_wallpapers(&directory);
        files.sort();
        let (optimized, video_sources) = index_wallpapers(&files);

        println!("Wallpaper: {} arquivos encontrados", files.len());

        // Recupera a última imagem selecionada.
        let current = stored_wallpaper(&state_file).filter(|path| files.contains(path));

        // Atualiza a utilização do cache atual.
        if let Some(path) = current.as_ref() {
            if optimized.contains_key(path) {
                mark_cache_used(path);
            }
        }

        Self {
            files: files.into(),
            optimized,
            video_sources,
            displayed: current.clone(),
            current,
            previous: None,
            preview: None,
            next_preview: 0,
            state_file,

            fade: Animation::new(1.0)
                .duration(CROSSFADE_DURATION)
                .easing(Easing::Out),

            transition_pending: false,
        }
    }

    fn listen() {
        let Some(path) = Self::current() else {
            return;
        };
        if cache_is_valid(&path)
            && fs::read_to_string(cached_palette_path(&path))
                .is_ok_and(|data| current_palette(&data))
        {
            return;
        }

        match prepare_palette(&path) {
            Ok(contents) => {
                let mut service = Self::write();
                if service.current.as_ref() == Some(&path) {
                    service
                        .optimized
                        .insert(path.clone(), optimized_wallpaper_path(&path));
                    Theme::refresh_applied_palette(contents);
                    if let Err(error) = persist_palette(&path) {
                        eprintln!("Wallpaper: erro salvando a paleta ativa: {error}");
                    }
                }
            }
            Err(error) => eprintln!("Wallpaper: {error}"),
        }
    }
}

// --------------------------------------------------
// WALLPAPER METHODS
// --------------------------------------------------

impl WallpaperService {
    // --------------------------------------------------
    // CROSSFADE
    // --------------------------------------------------

    pub fn transition_snapshot() -> (Option<Image>, Option<Image>, f32) {
        let (previous, displayed, previous_path, display_path, progress, pending) = {
            let service = Self::read();
            (
                service.previous.clone(),
                service.displayed.clone(),
                service
                    .previous
                    .as_deref()
                    .and_then(|path| service.display_path(path)),
                service
                    .displayed
                    .as_deref()
                    .and_then(|path| service.display_path(path)),
                service.fade.value().clamp(0.0, 1.0),
                service.transition_pending,
            )
        };
        if !Lock::read().active() {
            video::select(displayed.as_deref());
        }
        let frame = displayed.as_deref().and_then(video::frame);
        if pending && (frame.is_some() || display_path.as_ref().is_some_and(Image::loaded)) {
            let mut service = Self::write();
            if service.displayed == displayed && service.transition_pending {
                service.transition_pending = false;
                service.fade.to(1.0);
            }
        }
        let display = frame.or_else(|| display_path.map(Image::cover));
        if progress >= 1.0 && previous.is_some() {
            let mut service = Self::write();
            if service.displayed == displayed && service.previous == previous {
                service.previous = None;
            }
            return (None, display, 1.0);
        }

        (
            previous
                .as_deref()
                .and_then(video::frame)
                .or_else(|| previous_path.map(Image::cover)),
            display,
            progress,
        )
    }

    fn show(&mut self, next: Option<PathBuf>) {
        if self.displayed == next {
            return;
        }
        let progress = self.fade.value().clamp(0.0, 1.0);
        let start = if self.previous == next {
            std::mem::swap(&mut self.previous, &mut self.displayed);
            1.0 - progress
        } else {
            if progress >= 0.5 {
                self.previous = self.displayed.take();
            }
            self.displayed = next;
            0.0
        };
        if start >= 1.0 {
            self.previous = None;
        }
        self.fade = Animation::new(start)
            .duration(CROSSFADE_DURATION)
            .easing(Easing::Out);
        self.transition_pending = start == 0.0 && self.displayed.is_some();
        if !self.transition_pending {
            self.fade.to(1.0);
        }
    }

    // --------------------------------------------------
    // WALLPAPER LIBRARY
    // --------------------------------------------------

    /// Returns the sorted wallpaper library used by the Dashboard picker.
    pub fn wallpapers() -> Arc<[PathBuf]> {
        Self::read().files.clone()
    }

    /// Returns the currently applied source image, if one has been selected.
    pub fn current() -> Option<PathBuf> {
        Self::read().current.clone()
    }

    /// Returns the applied image for display, independent of dashboard previews.
    pub fn applied_display_path() -> Option<PathBuf> {
        let service = Self::read();
        service
            .current
            .as_deref()
            .and_then(|path| service.display_path(path))
    }

    pub fn pause_video() {
        video::select(None);
    }

    pub fn thumbnail(path: &Path, width: f32, height: f32, play: bool) -> Option<Image> {
        // Preparing a desktop preview can add or prune optimized display files
        // during the carousel slide. Keep its thumbnail on the original source.
        if !video::supported(path) {
            return Some(crate::image_preview::thumbnail(
                Image::cover(path),
                width,
                height,
            ));
        }
        // Warm the poster even if the picker opens on an already playing video,
        // so it can slide to the side without an empty frame.
        let source = Self::read().video_sources.get(path).cloned()?;
        let poster = video::thumbnail(&source);
        // Share the desktop's decoded bitmap only for the focused preview.
        if play && let Some(frame) = video::live_frame(path) {
            return Some(frame);
        }
        poster
    }

    fn display_path(&self, source: &Path) -> Option<PathBuf> {
        self.optimized
            .get(source)
            .cloned()
            .or_else(|| (!video::supported(source)).then(|| source.to_owned()))
    }

    /// Returns the configured wallpaper directory.
    pub fn directory() -> PathBuf {
        wallpaper_directory()
    }

    /// Refresh the library after the user adds or removes wallpaper files.
    pub fn refresh() -> usize {
        let directory = wallpaper_directory();
        let mut files = collect_wallpapers(&directory);
        files.sort();

        let mut service = Self::write();
        let (optimized, video_sources) = index_wallpapers(&files);
        service.files = files.into();
        service.optimized = optimized;
        service.video_sources = video_sources;
        service.files.len()
    }

    pub fn preview_status() -> Option<PreviewStatus> {
        Self::read().preview.as_ref().map(|preview| preview.status)
    }

    pub fn request_preview(path: &Path) {
        Self::write().prepare_preview(path, false);
    }

    pub fn preview_initial_video() {
        let first_video = {
            let state = Self::read();
            if state
                .current
                .as_ref()
                .is_some_and(|path| state.files.contains(path))
            {
                return;
            }
            state
                .files
                .first()
                .filter(|path| video::supported(path))
                .cloned()
        };
        if let Some(path) = first_video {
            Self::request_preview(&path);
        }
    }

    pub fn confirm(path: &Path) {
        Self::write().prepare_preview(path, true);
    }

    fn prepare_preview(&mut self, path: &Path, apply_when_ready: bool) {
        if !self.files.iter().any(|file| file == path) {
            return;
        }
        if self.current.as_deref() == Some(path) {
            self.clear_preview();
            return;
        }
        if let Some(preview) = self
            .preview
            .as_mut()
            .filter(|preview| preview.path == path && preview.status != PreviewStatus::Failed)
        {
            if apply_when_ready {
                if preview.status == PreviewStatus::Loading {
                    preview.apply_when_ready = true;
                } else {
                    self.apply_preview();
                }
            }
            return;
        }
        self.next_preview = self.next_preview.wrapping_add(1);
        let id = self.next_preview;
        self.preview = Some(Preview {
            id,
            path: path.to_owned(),
            status: PreviewStatus::Loading,
            apply_when_ready,
        });
        if preview_worker().send((id, path.to_owned())).is_err() {
            self.finish_preview(id, Err("Worker de prévia indisponível".into()));
        }
    }

    pub fn cancel_preview() {
        if Self::read().preview.is_some() {
            Self::write().clear_preview();
        }
    }

    fn clear_preview(&mut self) {
        if self.preview.take().is_some() {
            self.show(self.current.clone());
            Theme::finish_wallpaper_preview(false);
        }
    }

    fn apply_preview(&mut self) {
        let Some(preview) = self.preview.as_ref().filter(|preview| {
            matches!(
                preview.status,
                PreviewStatus::Ready | PreviewStatus::SaveFailed
            )
        }) else {
            return;
        };
        let id = preview.id;
        let path = preview.path.clone();
        if !cache_is_valid(&path) {
            self.finish_preview(id, Err("A imagem mudou após preparar a prévia".into()));
            return;
        }
        if let Err(error) = save_wallpaper(&self.state_file, &path) {
            if let Some(preview) = self.preview.as_mut() {
                preview.status = PreviewStatus::SaveFailed;
            }
            eprintln!("Wallpaper: erro salvando seleção: {error}");
            return;
        }

        self.current = Some(path.clone());
        self.preview = None;
        Theme::finish_wallpaper_preview(true);
        // Keep the existing active palette file for consumers of the cache.
        if let Err(error) = persist_palette(&path) {
            eprintln!("Wallpaper: erro salvando a paleta ativa: {error}");
        }
    }

    fn finish_preview(&mut self, id: u64, result: Result<String, String>) {
        let Some(preview) = self.preview.as_mut().filter(|preview| preview.id == id) else {
            return;
        };
        match result {
            Ok(contents) => {
                preview.status = PreviewStatus::Ready;
                let path = preview.path.clone();
                let apply_when_ready = preview.apply_when_ready;
                self.optimized
                    .insert(path.clone(), optimized_wallpaper_path(&path));
                Theme::show_wallpaper_preview(contents);
                self.show(Some(path));
                if apply_when_ready {
                    self.apply_preview();
                }
            }
            Err(error) => {
                preview.status = PreviewStatus::Failed;
                self.show(self.current.clone());
                Theme::finish_wallpaper_preview(false);
                eprintln!("Wallpaper: {error}");
            }
        }
    }
}

fn preview_worker() -> &'static mpsc::Sender<(u64, PathBuf)> {
    static QUEUE: OnceLock<mpsc::Sender<(u64, PathBuf)>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<(u64, PathBuf)>();
        thread::spawn(move || {
            while let Ok(first) = receiver.recv() {
                let (id, path) = receiver.try_iter().last().unwrap_or(first);
                if !WallpaperService::read()
                    .preview
                    .as_ref()
                    .is_some_and(|preview| preview.id == id)
                {
                    continue;
                }
                let result = prepare_palette(&path);
                let mut service = WallpaperService::write();
                service.finish_preview(id, result);
                let protected: Vec<_> = [
                    service.current.clone(),
                    service.displayed.clone(),
                    service.previous.clone(),
                    service.preview.as_ref().map(|preview| preview.path.clone()),
                ]
                .into_iter()
                .flatten()
                .collect();
                drop(service);
                let removed = prune_wallpaper_cache(&protected);
                if !removed.is_empty() {
                    WallpaperService::write().optimized.retain(|_, display| {
                        display
                            .parent()
                            .is_none_or(|entry| !removed.contains(entry))
                    });
                }
            }
        });
        sender
    })
}

fn wallpaper_state_file() -> PathBuf {
    env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("caelestia-rs/wallpaper")
}

fn stored_wallpaper(state_file: &Path) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;

    let mut value = fs::read(state_file).ok()?;
    while value
        .last()
        .is_some_and(|byte| matches!(byte, b'\n' | b'\r'))
    {
        value.pop();
    }
    (!value.is_empty()).then(|| PathBuf::from(std::ffi::OsString::from_vec(value)))
}

fn save_wallpaper(state_file: &Path, path: &Path) -> std::io::Result<()> {
    if let Some(parent) = state_file.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = state_file.with_extension("tmp");
    fs::write(&temporary, path.as_os_str().as_encoded_bytes())?;
    fs::rename(temporary, state_file)
}

pub fn applied_palette() -> String {
    stored_wallpaper(&wallpaper_state_file())
        .and_then(|path| fs::read_to_string(cached_palette_path(&path)).ok())
        .or_else(|| fs::read_to_string(cache_directory().join("palette.txt")).ok())
        .unwrap_or_default()
}

fn persist_palette(path: &Path) -> std::io::Result<()> {
    let active_palette = cache_directory().join("palette.txt");
    let temporary = active_palette.with_extension("tmp");
    fs::copy(cached_palette_path(path), &temporary)?;
    fs::rename(temporary, active_palette)
}

// --------------------------------------------------
// WALLPAPER DISCOVERY
// --------------------------------------------------

fn wallpaper_directory() -> PathBuf {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));

    env::var_os("CAELESTIA_RS_WALLPAPER_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join("Pictures/Wallpapers"))
}

fn collect_wallpapers(directory: &Path) -> Vec<PathBuf> {
    fn visit(directory: &Path, files: &mut Vec<PathBuf>) {
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) => {
                if directory.exists() {
                    eprintln!("Wallpaper: erro lendo {:?}: {}", directory, error);
                }
                return;
            }
        };

        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(_) => continue,
            };

            // Do not follow symlinked directories: that avoids recursive loops.
            if file_type.is_dir() {
                visit(&path, files);
            } else if (file_type.is_file() || (file_type.is_symlink() && path.is_file()))
                && (supported_image(&path) || video::supported(&path))
            {
                // File symlinks are common in wallpaper libraries; follow those,
                // but never recurse into symlinked directories.
                files.push(path);
            }
        }
    }

    let mut files = Vec::new();
    visit(directory, &mut files);
    files
}

// --------------------------------------------------
// CACHE PATHS
// --------------------------------------------------

fn cache_directory() -> PathBuf {
    let cache_home = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .unwrap_or_else(|| PathBuf::from("."));

    cache_home.join("caelestia-rs")
}

fn wallpaper_cache_root() -> PathBuf {
    cache_directory().join("wallpapers")
}

// Cria um identificador estável baseado no caminho original.
fn wallpaper_cache_key(original: &Path) -> String {
    let path = original.to_string_lossy();

    // FNV-1a.
    let mut hash: u64 = 0xcbf29ce484222325;

    for byte in path.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }

    let stem = original.file_stem().unwrap_or_default().to_string_lossy();

    let stem: String = stem
        .chars()
        .take(40)
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '-'
            }
        })
        .collect();

    let stem = if stem.is_empty() { "wallpaper" } else { &stem };

    format!("{stem}-{hash:016x}")
}

fn wallpaper_cache_entry(original: &Path) -> PathBuf {
    wallpaper_cache_root().join(wallpaper_cache_key(original))
}

fn optimized_wallpaper_path(original: &Path) -> PathBuf {
    wallpaper_cache_entry(original).join("display.png")
}

fn cached_palette_path(original: &Path) -> PathBuf {
    wallpaper_cache_entry(original).join("palette.txt")
}

fn index_wallpapers(
    files: &[PathBuf],
) -> (
    HashMap<PathBuf, PathBuf>,
    HashMap<PathBuf, video::ThumbnailSource>,
) {
    let mut optimized = HashMap::new();
    let mut video_sources = HashMap::new();
    for path in files {
        if cache_is_valid(path) {
            optimized.insert(path.clone(), optimized_wallpaper_path(path));
        }
        if let Some(source) = video::ThumbnailSource::new(path) {
            video_sources.insert(path.clone(), source);
        }
    }
    (optimized, video_sources)
}

// --------------------------------------------------
// CACHE VALIDATION
// --------------------------------------------------

fn source_signature(original: &Path) -> Result<String, String> {
    let metadata = fs::metadata(original).map_err(|error| error.to_string())?;

    let modified = metadata.modified().map_err(|error| error.to_string())?;

    let modified_ns = modified
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_nanos();

    Ok(format!(
        "{}|{}|{}",
        original.display(),
        metadata.len(),
        modified_ns,
    ))
}

fn cache_is_valid(original: &Path) -> bool {
    let entry = wallpaper_cache_entry(original);

    let Ok(saved_signature) = fs::read_to_string(entry.join("source.meta")) else {
        return false;
    };

    let Ok(signature) = source_signature(original) else {
        return false;
    };

    saved_signature == signature
        && optimized_wallpaper_path(original).is_file()
        && cached_palette_path(original).is_file()
}

fn current_palette(contents: &str) -> bool {
    contents.lines().next() == Some(PALETTE_VERSION)
}

// --------------------------------------------------
// CACHE ACCESS TIME
// --------------------------------------------------

fn mark_cache_used(original: &Path) {
    let entry = wallpaper_cache_entry(original);

    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        .to_string();

    if let Err(error) = fs::write(entry.join(".used"), timestamp) {
        eprintln!("Wallpaper cache: erro atualizando utilização: {error}");
    }
}

// --------------------------------------------------
// LRU CACHE CLEANUP
// --------------------------------------------------

fn prune_wallpaper_cache(protected: &[PathBuf]) -> HashSet<PathBuf> {
    let root = wallpaper_cache_root();

    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(_) => return HashSet::new(),
    };

    let protected_dirs: HashSet<PathBuf> = protected
        .iter()
        .map(|path| wallpaper_cache_entry(path))
        .collect();

    let mut cached: Vec<(PathBuf, SystemTime)> = Vec::new();

    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();

        if !path.is_dir() {
            continue;
        }

        let used_time = fs::metadata(path.join(".used"))
            .and_then(|metadata| metadata.modified())
            .or_else(|_| fs::metadata(&path).and_then(|metadata| metadata.modified()))
            .unwrap_or(UNIX_EPOCH);

        cached.push((path, used_time));
    }

    // Mais recentemente utilizados primeiro.
    cached.sort_by(|a, b| b.1.cmp(&a.1));

    let existing: HashSet<PathBuf> = cached.iter().map(|(path, _)| path.clone()).collect();

    // Protege o wallpaper atual e o anterior.
    let mut keep: HashSet<PathBuf> = protected_dirs.intersection(&existing).cloned().collect();

    // Completa o cache com os mais recentes.
    for (path, _) in &cached {
        if keep.len() >= MAX_CACHE_ENTRIES {
            break;
        }

        keep.insert(path.clone());
    }

    // Descarta os demais.
    let mut removed = HashSet::new();
    for (path, _) in cached {
        if !keep.contains(&path) {
            match fs::remove_dir_all(&path) {
                Ok(()) => {
                    println!("Wallpaper cache: removido {:?}", path.file_name());
                    removed.insert(path);
                }

                Err(error) => {
                    eprintln!("Wallpaper cache: erro removendo {:?}: {}", path, error);
                }
            }
        }
    }
    removed
}

// --------------------------------------------------
// COLOR WORKER
// --------------------------------------------------

fn prepare_palette(original: &Path) -> Result<String, String> {
    let _preparation = PALETTE_PREPARATION
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let entry = wallpaper_cache_entry(original);
    fs::create_dir_all(&entry).map_err(|error| error.to_string())?;

    let display_file = optimized_wallpaper_path(original);
    let entry_palette = cached_palette_path(original);
    let cached_display = cache_is_valid(original);
    if cached_display
        && let Ok(contents) = fs::read_to_string(&entry_palette)
        && current_palette(&contents)
    {
        mark_cache_used(original);
        return Ok(contents);
    }

    let worker = env::var_os("CAELESTIA_RS_COLOR_WORKER")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
            home.join(".cargo/bin/caelestia-color-worker")
        });
    if !worker.is_file() {
        return Err(format!(
            "Worker não encontrado em {worker:?}. Execute cargo install --path color-worker"
        ));
    }

    let signature = source_signature(original)?;
    let is_video = video::supported(original);
    if is_video && !cached_display {
        let staged_frame = entry.join("pending-frame.png");
        if let Err(error) = video::prepare_poster(original, &staged_frame) {
            let _ = fs::remove_file(&staged_frame);
            return Err(format!(
                "Falha preparando o vídeo {}: {error}",
                original.display()
            ));
        }
        fs::rename(staged_frame, &display_file).map_err(|error| error.to_string())?;
    }
    let worker_input = if is_video { &display_file } else { original };
    let staged_palette = entry.join("pending-palette.txt");
    let mut command = Command::new("timeout");
    command
        .args(["--kill-after=2s", "30s"])
        .arg(worker)
        .arg(worker_input)
        .arg(&staged_palette);
    // Reuse the existing display image during a palette-only upgrade.
    if !cached_display && !is_video {
        command.arg(&display_file);
    }
    let output = command
        .output()
        .map_err(|error| format!("Não foi possível executar o worker: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "Worker falhou: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    if !display_file.is_file() {
        return Err("Worker terminou sem gerar a imagem otimizada".into());
    }
    let contents = fs::read_to_string(&staged_palette).map_err(|error| error.to_string())?;
    if !current_palette(&contents) {
        return Err(
            "Versão antiga do extrator. Execute cargo install --path color-worker --force".into(),
        );
    }
    if source_signature(original)? != signature {
        return Err("A imagem mudou durante a preparação da prévia".into());
    }
    fs::rename(staged_palette, entry_palette).map_err(|error| error.to_string())?;
    fs::write(entry.join("source.meta"), signature).map_err(|error| error.to_string())?;
    mark_cache_used(original);
    Ok(contents)
}

// --------------------------------------------------
// IMAGE FILTER
// --------------------------------------------------

fn supported_image(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase())
            .as_deref(),
        Some("png" | "jpg" | "jpeg" | "webp")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_from_older_extractors_are_regenerated() {
        assert!(!current_palette("version=4\nsource=#000000\n"));
        assert!(!current_palette(
            "version=5\nwhite_edges=true\nsource=#000000\n"
        ));
        assert!(!current_palette("version=6\ndark.term1=#123456\n"));
        assert!(!current_palette("version=7\ndark.term1=#123456\n"));
        assert!(current_palette("version=8\ndark.term1=#123456\n"));
    }

    fn with_wallpaper(path: &Path) -> WallpaperService {
        WallpaperService {
            files: Arc::from([path.to_owned()]),
            optimized: HashMap::new(),
            video_sources: HashMap::new(),
            state_file: PathBuf::new(),
            current: Some(path.to_owned()),
            displayed: Some(path.to_owned()),
            previous: None,
            preview: None,
            next_preview: 0,
            fade: Animation::new(1.0),
            transition_pending: false,
        }
    }

    #[test]
    fn confirmation_during_loading_is_bound_to_the_current_request() {
        let applied = Path::new("applied.png");
        let candidate = Path::new("candidate.png");
        let mut service = with_wallpaper(applied);
        service.files = Arc::from([applied.to_owned(), candidate.to_owned()]);
        service.preview = Some(Preview {
            id: 2,
            path: candidate.to_owned(),
            status: PreviewStatus::Loading,
            apply_when_ready: false,
        });

        service.prepare_preview(candidate, false);
        assert!(!service.preview.as_ref().unwrap().apply_when_ready);
        service.prepare_preview(candidate, true);
        let preview = service.preview.as_ref().unwrap();
        assert!(preview.apply_when_ready);
        assert_eq!(preview.id, 2);
        assert_eq!(service.current.as_deref(), Some(applied));
    }

    #[test]
    fn stale_worker_results_leave_the_current_wallpaper_and_request_intact() {
        let applied = Path::new("applied.png");
        let mut service = with_wallpaper(applied);
        service.preview = Some(Preview {
            id: 2,
            path: PathBuf::from("latest.png"),
            status: PreviewStatus::Loading,
            apply_when_ready: true,
        });

        service.finish_preview(1, Ok(String::new()));
        assert_eq!(service.displayed.as_deref(), Some(applied));
        assert_eq!(
            service.preview.as_ref().unwrap().status,
            PreviewStatus::Loading
        );

        service.preview = None;
        service.finish_preview(2, Ok(String::new()));
        assert_eq!(service.displayed.as_deref(), Some(applied));
        assert!(service.preview.is_none());
    }

    #[test]
    fn returning_before_the_preview_loads_keeps_the_applied_image_visible() {
        let applied = Path::new("applied.png");
        let mut service = with_wallpaper(applied);

        service.show(Some(PathBuf::from("preview.png")));
        assert!(service.transition_pending);
        assert_eq!(service.previous.as_deref(), Some(applied));

        service.show(Some(applied.to_owned()));
        assert!(!service.transition_pending);
        assert_eq!(service.displayed.as_deref(), Some(applied));
        assert!(service.previous.is_none());
        assert_eq!(service.fade.value(), 1.0);
    }
}
