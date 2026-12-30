use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, mpsc};
use std::{env, fs, io, thread};

use amane::{DesktopApp, Service};

#[derive(Default)]
pub(super) struct Usage(HashMap<String, u64>);

impl Service for Usage {
    fn new() -> Self {
        state_file()
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .map(Self)
            .unwrap_or_default()
    }

    fn listen() {}
}

impl Usage {
    pub(super) fn count(&self, app: &DesktopApp) -> u64 {
        self.0.get(&app_key(app)).copied().unwrap_or_default()
    }

    pub(super) fn record(app: &DesktopApp) {
        {
            let mut usage = Self::write();
            let count = usage.0.entry(app_key(app)).or_default();
            *count = count.saturating_add(1);
        }
        if let Some(writer) = writer() {
            let _ = writer.try_send(());
        }
    }
}

fn app_key(app: &DesktopApp) -> String {
    // Amane exposes the name and parsed command, including arguments.
    format!("{}\n{}", app.name(), app.exec())
}

fn state_file() -> Option<PathBuf> {
    env::var_os("XDG_STATE_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .map(|directory| directory.join("v-shell/launcher-usage.json"))
}

fn writer() -> Option<&'static mpsc::SyncSender<()>> {
    static WRITER: OnceLock<Option<mpsc::SyncSender<()>>> = OnceLock::new();
    WRITER
        .get_or_init(|| {
            let path = state_file()?;
            let (sender, pending) = mpsc::sync_channel(1);
            thread::spawn(move || {
                for () in pending {
                    let counts = Usage::read().0.clone();
                    if let Err(error) = save(&path, &counts) {
                        eprintln!(
                            "V-Shell: não foi possível salvar o histórico do launcher: {error}"
                        );
                    }
                }
            });
            Some(sender)
        })
        .as_ref()
}

fn save(path: &Path, counts: &HashMap<String, u64>) -> io::Result<()> {
    fs::create_dir_all(path.parent().expect("launcher state has a directory"))?;
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let bytes = serde_json::to_vec(counts)?;
    let result = fs::write(&temporary, bytes).and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}
