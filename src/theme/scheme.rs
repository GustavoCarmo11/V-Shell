use std::process::{ChildStdin, Command, Stdio};
use std::{env, fs, io, path::PathBuf, thread};

use amane::Color;
use serde_json::{Map, Value, json};

use super::{ThemeColors, ThemeMode, palette_color, palette_entry};

pub(crate) fn watch() -> Option<ChildStdin> {
    let program = crate::project_dir().join("scripts/v-shell-scheme-watch");
    if !program.is_file() {
        return None;
    }
    match Command::new(program)
        .arg("--session")
        .stdin(Stdio::piped())
        .spawn()
    {
        Ok(mut child) => {
            let session = child.stdin.take();
            thread::spawn(move || match child.wait() {
                Ok(status) if status.success() => {}
                Ok(status) => eprintln!("V-Shell: monitor de cores encerrado ({status})"),
                Err(error) => eprintln!("V-Shell: erro no monitor de cores: {error}"),
            });
            session
        }
        Err(error) => {
            eprintln!("V-Shell: erro ao iniciar o monitor de cores: {error}");
            None
        }
    }
}

pub(super) fn publish(mode: ThemeMode, palette: &str) -> io::Result<()> {
    let state_directory = env::var_os("XDG_STATE_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")));
    let Some(directory) = state_directory.map(|path| path.join("v-shell")) else {
        return Ok(());
    };

    let path = directory.join("scheme.json");
    let data = format!("{}\n", scheme(mode, palette));
    if fs::read_to_string(&path).is_ok_and(|existing| existing == data) {
        return Ok(());
    }

    fs::create_dir_all(&directory)?;
    let temporary = directory.join(format!("scheme.{}.tmp", std::process::id()));
    let result = fs::write(&temporary, data).and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn scheme(mode: ThemeMode, palette: &str) -> Value {
    let fallback = ThemeColors::fallback(mode);
    let mode = match mode {
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
    };
    let roles = [
        ("primary", fallback.accent),
        ("on_primary", fallback.on_accent),
        ("primary_container", fallback.active_surface),
        ("on_primary_container", fallback.active_text),
        ("tertiary", fallback.secondary),
        ("background", fallback.bar_surface),
        ("surface", fallback.bar_surface),
        ("surface_container", fallback.layer_surface),
        ("surface_container_high", fallback.layer_surface),
        ("surface_container_low", fallback.button_surface),
        ("on_surface", fallback.text),
        ("outline", fallback.outline),
        ("outline_variant", fallback.divider),
        ("error", fallback.error),
    ];
    let mut colours: Map<_, _> = roles
        .into_iter()
        .map(|(role, fallback)| {
            let color = palette_color(palette, &format!("{mode}.{role}"), fallback, 255);
            (role.to_owned(), hex_color(color))
        })
        .collect();
    for index in 0..16 {
        let role = format!("term{index}");
        if let Some(color) = palette_entry(palette, &format!("{mode}.{role}"), 255) {
            colours.insert(role, hex_color(color));
        }
    }
    json!({ "version": 1, "mode": mode, "colours": colours })
}

fn hex_color(color: Color) -> Value {
    Value::String(format!(
        "#{:02x}{:02x}{:02x}",
        color.red(),
        color.green(),
        color.blue()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_the_active_mode_even_when_the_wallpaper_suggests_another() {
        let palette = "suggested_mode=light\nlight.primary=#101020\ndark.primary=#d0d0e0\n\
                       dark.background=#111213\ndark.surface_container=#212223\n\
                       light.term1=#123456\ndark.term1=#789abc";
        let scheme = scheme(ThemeMode::Dark, palette);
        assert_eq!(scheme["mode"], "dark");
        assert_eq!(scheme["colours"]["primary"], "#d0d0e0");
        assert_eq!(scheme["colours"]["background"], "#111213");
        assert_eq!(scheme["colours"]["surface_container"], "#212223");
        assert_eq!(scheme["colours"]["term1"], "#789abc");
        assert!(scheme["colours"].get("term0").is_none());
        assert_eq!(scheme["colours"]["surface"].as_str().unwrap().len(), 7);
    }
}
