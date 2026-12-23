use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, thread};

use amane::{Animation, Easing, Service};
use serde_json::Value;

const IPC_TIMEOUT: Duration = Duration::from_millis(150);
const RETRY_DELAY: Duration = Duration::from_millis(250);

/// Hides the rail until Hyprland reports the visible workspaces on startup.
pub struct Fullscreen {
    outputs: Option<HashSet<String>>,
}

impl Fullscreen {
    pub fn on(output: &str) -> bool {
        Self::read()
            .outputs
            .as_ref()
            .is_none_or(|outputs| outputs.contains(output))
    }

    pub fn rail_visibility(output: &str) -> (f32, bool) {
        thread_local! {
            static REVEALS: RefCell<HashMap<String, Animation<f32>>> = RefCell::default();
        }
        let fullscreen = Self::on(output);
        let target = if fullscreen { 0.0 } else { 1.0 };
        let progress = REVEALS.with_borrow_mut(|reveals| {
            let animation = reveals.entry(output.to_owned()).or_insert_with(|| {
                // A shell starting in fullscreen must never show a closing frame.
                Animation::new(target)
                    .duration(crate::material::motion::EFFECTS_MEDIUM)
                    .easing(Easing::InOut)
            });
            animation.to(target);
            animation.value()
        });
        (progress, fullscreen)
    }

    fn refresh(socket: &Path) -> bool {
        let Some(next) = request(socket, "j/monitors")
            .zip(request(socket, "j/clients"))
            .and_then(|(monitors, clients)| fullscreen_outputs(&monitors, &clients))
        else {
            return false;
        };
        if Self::read().outputs.as_ref() != Some(&next) {
            Self::write().outputs = Some(next);
        }
        true
    }
}

impl Service for Fullscreen {
    fn new() -> Self {
        Self {
            outputs: socket_directory().is_none().then(HashSet::new),
        }
    }

    fn listen() {
        let Some(directory) = socket_directory() else {
            return;
        };
        let command = directory.join(".socket.sock");
        let events = directory.join(".socket2.sock");
        loop {
            // Subscribe before taking the snapshot so a change made during
            // startup is queued and applied after the initial state.
            if let Ok(stream) = UnixStream::connect(&events)
                && Self::refresh(&command)
            {
                for event in BufReader::new(stream).lines().map_while(Result::ok) {
                    if affects_fullscreen(&event) && !Self::refresh(&command) {
                        break;
                    }
                }
            }
            thread::sleep(RETRY_DELAY);
        }
    }
}

fn socket_directory() -> Option<PathBuf> {
    let runtime = env::var_os("XDG_RUNTIME_DIR")?;
    let signature = env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|value| !value.is_empty())?;
    Some(PathBuf::from(runtime).join("hypr").join(signature))
}

fn request(socket: &Path, command: &str) -> Option<Value> {
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(Some(IPC_TIMEOUT)).ok()?;
    stream.set_write_timeout(Some(IPC_TIMEOUT)).ok()?;
    stream.write_all(command.as_bytes()).ok()?;
    let mut response = Vec::new();
    stream
        .take(8 * 1024 * 1024)
        .read_to_end(&mut response)
        .ok()?;
    serde_json::from_slice(&response).ok()
}

fn fullscreen_outputs(monitors: &Value, clients: &Value) -> Option<HashSet<String>> {
    let fullscreen_workspaces: HashSet<_> = clients
        .as_array()?
        .iter()
        .filter(|client| {
            // Hyprland's internal modes are 0 for normal, 1 for maximized,
            // and 2 for a window occupying the whole display.
            client["fullscreen"].as_u64().is_some_and(|mode| mode >= 2)
                && client["mapped"].as_bool() == Some(true)
                && client["hidden"].as_bool() != Some(true)
        })
        .filter_map(|client| workspace_name(&client["workspace"]))
        .collect();

    Some(
        monitors
            .as_array()?
            .iter()
            .filter_map(|monitor| {
                let workspace = workspace_name(&monitor["specialWorkspace"])
                    .or_else(|| workspace_name(&monitor["activeWorkspace"]))?;
                if !fullscreen_workspaces.contains(&workspace) {
                    return None;
                }
                monitor["name"].as_str().map(str::to_owned)
            })
            .collect(),
    )
}

fn workspace_name(workspace: &Value) -> Option<&str> {
    workspace["name"].as_str().filter(|name| !name.is_empty())
}

fn affects_fullscreen(event: &str) -> bool {
    let Some((kind, _)) = event.split_once(">>") else {
        return false;
    };
    matches!(
        kind,
        "fullscreen"
            | "workspacev2"
            | "activespecialv2"
            | "focusedmon"
            | "moveworkspacev2"
            | "movewindowv2"
            | "openwindow"
            | "closewindow"
            | "monitoraddedv2"
            | "monitorremoved"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_visible_fullscreen_workspaces_hide_their_own_output() {
        let mut monitors = json!([
            {"name": "eDP-1", "activeWorkspace": {"name": "1"}, "specialWorkspace": {"name": ""}},
            {"name": "DP-1", "activeWorkspace": {"name": "2"}, "specialWorkspace": {"name": ""}}
        ]);
        let clients = json!([
            {"fullscreen": 2, "mapped": true, "workspace": {"name": "1"}},
            {"fullscreen": 1, "fullscreenClient": 2, "mapped": true, "workspace": {"name": "2"}},
            {"fullscreen": 2, "mapped": true, "hidden": true, "workspace": {"name": "2"}},
            {"fullscreen": 2, "mapped": false, "workspace": {"name": "2"}},
            {"fullscreen": 2, "mapped": true, "workspace": {"name": "3"}},
            {"fullscreen": 2, "mapped": true, "workspace": {"name": "special:video"}}
        ]);
        assert_eq!(
            fullscreen_outputs(&monitors, &clients).unwrap(),
            HashSet::from(["eDP-1".to_owned()])
        );
        monitors[0]["specialWorkspace"]["name"] = json!("special:tools");
        monitors[1]["specialWorkspace"]["name"] = json!("special:video");
        assert_eq!(
            fullscreen_outputs(&monitors, &clients).unwrap(),
            HashSet::from(["DP-1".to_owned()])
        );
        assert!(
            fullscreen_outputs(&monitors, &json!([]))
                .unwrap()
                .is_empty()
        );
        assert!(fullscreen_outputs(&monitors, &Value::Null).is_none());
    }
}
