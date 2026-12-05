use std::{
    cell::RefCell,
    env,
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
};

use amane::{Animation, Easing, Service};
use serde_json::Value;

use crate::material::motion::{EFFECTS_DEFAULT, EFFECTS_SHORT};

thread_local! {
    static TITLE_LAYERS: RefCell<Vec<TitleLayer>> = const { RefCell::new(Vec::new()) };
}

struct TitleLayer {
    title: String,
    opacity: Animation<f32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveWindowInfo {
    class: String,
    title: String,
}

#[derive(Default)]
pub struct ActiveWindow {
    current: Option<ActiveWindowInfo>,
}

impl ActiveWindow {
    /// Starts the fade on the first frame showing a title change.
    pub fn title_layers() -> Vec<(String, f32)> {
        let active = Self::read();
        let title = Self::display_title(active.current.as_ref());
        TITLE_LAYERS.with_borrow_mut(|layers| {
            let mut has_current = false;
            let mut visible = Vec::new();
            layers.retain_mut(|layer| {
                let selected = layer.title == title;
                has_current |= selected;
                layer.opacity.to(if selected { 1.0 } else { 0.0 });
                let opacity = layer.opacity.value();
                if opacity > 0.0 {
                    visible.push((layer.title.clone(), opacity));
                }
                selected || opacity > 0.0
            });
            if !has_current {
                let initial = if visible.is_empty() { 1.0 } else { 0.0 };
                let mut opacity = Animation::new(initial)
                    .duration(EFFECTS_DEFAULT + EFFECTS_SHORT)
                    .easing(Easing::InOut);
                opacity.to(1.0);
                visible.push((title.to_owned(), opacity.value()));
                layers.push(TitleLayer {
                    title: title.to_owned(),
                    opacity,
                });
            }
            visible
        })
    }

    fn socket_path(name: &str) -> Option<PathBuf> {
        let runtime = env::var_os("XDG_RUNTIME_DIR")?;
        let instance = env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;

        Some(
            PathBuf::from(runtime)
                .join("hypr")
                .join(instance)
                .join(name),
        )
    }

    fn request(command: &str) -> Option<String> {
        let path = Self::socket_path(".socket.sock")?;
        let mut stream = UnixStream::connect(path).ok()?;

        stream.write_all(command.as_bytes()).ok()?;

        let mut response = String::new();
        stream.read_to_string(&mut response).ok()?;

        Some(response)
    }

    fn initial_window() -> Option<ActiveWindowInfo> {
        let response = Self::request("j/activewindow")?;
        let value: Value = serde_json::from_str(&response).ok()?;

        let class = value
            .get("class")
            .or_else(|| value.get("initialClass"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();

        let title = value
            .get("title")
            .or_else(|| value.get("initialTitle"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();

        if class.is_empty() && title.is_empty() {
            None
        } else {
            Some(ActiveWindowInfo { class, title })
        }
    }

    fn set_current(next: Option<ActiveWindowInfo>) {
        if Self::read().current == next {
            return;
        }

        let mut active = Self::write();

        if active.current == next {
            return;
        }

        active.current = next;
    }

    fn display_title(window: Option<&ActiveWindowInfo>) -> &str {
        window
            .map(|window| window.title.as_str())
            .filter(|title| !title.trim().is_empty())
            .unwrap_or("Desktop")
    }

    fn apply_event(event: &str) {
        let Some((kind, payload)) = event.split_once(">>") else {
            return;
        };

        match kind {
            // The activewindow event contains both the app class and title.
            "activewindow" => {
                let (class, title) = payload.split_once(',').unwrap_or((payload, ""));
                let class = class.trim().to_owned();
                let title = title.trim().to_owned();

                if class.is_empty() && title.is_empty() {
                    Self::set_current(None);
                } else {
                    Self::set_current(Some(ActiveWindowInfo { class, title }));
                }
            }
            // Hyprland sends windowtitle with only the address. Query the
            // active window to refresh its title without polling.
            "windowtitle" | "windowtitlev2" | "activewindowv2" => {
                if let Some(window) = Self::initial_window() {
                    Self::set_current(Some(window));
                }
            }
            _ => {}
        }
    }
}

impl Service for ActiveWindow {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let Some(path) = Self::socket_path(".socket2.sock") else {
            return;
        };

        let Ok(stream) = UnixStream::connect(path) else {
            return;
        };

        let events = BufReader::new(stream).lines();

        // Subscribe primeiro e depois consulta o estado inicial.
        {
            let mut service = Self::write();
            service.current = Self::initial_window();
        }

        for event in events {
            let Ok(event) = event else {
                break;
            };

            Self::apply_event(&event);
        }
    }
}
