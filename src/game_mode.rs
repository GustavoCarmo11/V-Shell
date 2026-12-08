use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

use amane::Service;
use serde_json::Value;

type Effects = [bool; 3];
const OPTIONS: [&str; 3] = [
    "animations.enabled",
    "decoration.blur.enabled",
    "decoration.shadow.enabled",
];

#[derive(Clone, Copy)]
pub struct Status {
    pub enabled: bool,
    pub busy: bool,
    pub failed: bool,
}

pub struct GameMode {
    path: Option<PathBuf>,
    previous: Option<Effects>,
    busy: bool,
    failed: bool,
}

impl Service for GameMode {
    fn new() -> Self {
        let path = runtime_path();
        let previous = path
            .as_deref()
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        crate::motion::set_reduced(previous.is_some());
        Self {
            path,
            previous,
            busy: false,
            failed: false,
        }
    }

    fn listen() {}
}

impl GameMode {
    pub fn status() -> Status {
        let state = Self::read();
        Status {
            enabled: state.previous.is_some(),
            busy: state.busy,
            failed: state.failed,
        }
    }

    pub fn toggle() {
        let mut state = Self::write();
        if state.busy {
            return;
        }
        let Some(path) = state.path.clone() else {
            state.failed = true;
            return;
        };
        let mut previous = state.previous;
        state.busy = true;
        state.failed = false;
        drop(state);

        thread::spawn(move || {
            let result = toggle_effects(&path, &mut previous, read_effects, write_effects);
            if let Err(error) = &result {
                eprintln!("Modo gamer: {error}");
            }
            let mut state = Self::write();
            state.previous = previous;
            state.busy = false;
            state.failed = result.is_err();
            crate::motion::set_reduced(previous.is_some());
        });
    }
}

fn toggle_effects(
    path: &Path,
    previous: &mut Option<Effects>,
    read: impl FnOnce() -> Result<Effects, String>,
    mut apply: impl FnMut(Effects) -> Result<(), String>,
) -> Result<(), String> {
    if let Some(effects) = *previous {
        restore(path, effects, apply)?;
        *previous = None;
        return Ok(());
    }

    let effects = read()?;
    save_effects(path, effects)
        .map_err(|error| format!("Não foi possível guardar os efeitos: {error}"))?;
    *previous = Some(effects);
    if let Err(error) = apply([false; 3]) {
        return match restore(path, effects, apply) {
            Ok(()) => {
                *previous = None;
                Err(error)
            }
            Err(rollback) => Err(format!("{error}. A restauração também falhou: {rollback}")),
        };
    }
    Ok(())
}

fn save_effects(path: &Path, effects: Effects) -> io::Result<()> {
    let bytes = serde_json::to_vec(&effects)?;
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = file.write_all(&bytes).and_then(|()| file.sync_all());
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

fn restore(
    path: &Path,
    effects: Effects,
    mut apply: impl FnMut(Effects) -> Result<(), String>,
) -> Result<(), String> {
    apply(effects)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Não foi possível limpar o estado salvo: {error}")),
    }
}

fn runtime_path() -> Option<PathBuf> {
    let directory = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
    let instance = env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    if !directory.is_absolute()
        || instance.is_empty()
        || !instance
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return None;
    }
    Some(directory.join(format!("v-shell-gamemode-{instance}.json")))
}

fn read_effects() -> Result<Effects, String> {
    let mut values = [false; 3];
    for (value, option) in values.iter_mut().zip(OPTIONS) {
        let response = hyprctl(&["-j", "getoption", option])?;
        *value = parse_option(&response, option)
            .ok_or_else(|| format!("Resposta inválida para {option}"))?;
    }
    Ok(values)
}

fn parse_option(response: &str, option: &str) -> Option<bool> {
    let response: Value = serde_json::from_str(response).ok()?;
    (response["option"].as_str()? == option).then_some(())?;
    response["bool"].as_bool()
}

fn effects_config([animations, blur, shadow]: Effects) -> String {
    format!(
        "hl.config({{ animations = {{ enabled = {animations} }}, decoration = {{ blur = {{ enabled = {blur} }}, shadow = {{ enabled = {shadow} }} }} }})"
    )
}

fn write_effects(effects: Effects) -> Result<(), String> {
    let response = hyprctl(&["eval", &effects_config(effects)])?;
    if response.trim() != "ok" {
        return Err(format!("Hyprland recusou os efeitos: {}", response.trim()));
    }
    if read_effects()? != effects {
        return Err("O Hyprland retornou valores diferentes dos solicitados".into());
    }
    Ok(())
}

fn hyprctl(args: &[&str]) -> Result<String, String> {
    let output = Command::new("timeout")
        .args(["2s", "hyprctl"])
        .args(args)
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "hyprctl terminou com {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    #[test]
    fn hyprland_boolean_values_are_read_for_the_requested_option() {
        let response = r#"{"option":"decoration.blur.enabled","bool":false,"set":true}"#;
        assert_eq!(
            parse_option(response, "decoration.blur.enabled"),
            Some(false)
        );
        assert_eq!(parse_option(response, "decoration.shadow.enabled"), None);
    }

    #[test]
    fn restoration_uses_each_saved_value() {
        assert_eq!(
            effects_config([true, false, true]),
            "hl.config({ animations = { enabled = true }, decoration = { blur = { enabled = false }, shadow = { enabled = true } } })",
        );
    }

    fn test_path() -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        env::temp_dir().join(format!(
            "v-shell-effects-{}-{unique}.json",
            std::process::id()
        ))
    }

    #[test]
    fn game_mode_restores_a_mixed_compositor_configuration() {
        let path = test_path();
        let original = [true, false, true];
        let live = Cell::new(original);
        let apply = |effects| {
            live.set(effects);
            Ok(())
        };
        let mut previous = None;
        toggle_effects(&path, &mut previous, || Ok(live.get()), apply).unwrap();
        assert_eq!(live.get(), [false; 3]);

        let mut previous = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        toggle_effects(
            &path,
            &mut previous,
            || panic!("restoration must use the saved snapshot"),
            apply,
        )
        .unwrap();
        assert_eq!(live.get(), original);
        assert_eq!(previous, None);
        assert!(!path.exists());
    }

    #[test]
    fn a_partial_enable_restores_settings_before_discarding_the_snapshot() {
        let path = test_path();
        let original = [true, true, false];
        let live = Cell::new(original);
        let mut previous = None;
        let result = toggle_effects(
            &path,
            &mut previous,
            || Ok(live.get()),
            |effects| {
                live.set(effects);
                if effects == original {
                    Ok(())
                } else {
                    Err("partial update".into())
                }
            },
        );
        assert!(result.is_err());
        assert_eq!(live.get(), original);
        assert_eq!(previous, None);
        assert!(!path.exists());
    }
}
