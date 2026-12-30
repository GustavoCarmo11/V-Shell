# Repository Guidelines

## Project Overview and Technologies

V-Shell is a Rust Wayland shell built with Amane, Vello/WGPU and GLSL. It integrates with Hyprland IPC and follows Material Design 3. Caelestia is a reference for behavior, while V-Shell defines its own layouts and interactions. Amane supplies desktop, media, D-Bus and audio services. `color-worker/` uses `image` and `material-color-utils` for wallpaper palettes. `cava` supplies the bands for the optional radial bar audio visualizer. `curl` fetches remote artwork and lyrics. Lyrics can come from MPRIS, local LRC files, LRCLIB or NetEase.

## Structure and Architecture

`src/main.rs` composes per-monitor windows. `src/modules/dashboard/` contains Dashboard pages; `src/motion/` contains spring and deformation logic. Other `src/` modules implement launcher, theme, wallpapers and system indicators. `shaders/shell-frame.frag` draws the frame; `color-worker/` is a separate binary. Motion tests live beside their code in `src/motion/`.

The status and tray pop-outs use the geometry in `src/rail_popout.rs`. Keep its animated bounds and deformation consistent with the uniforms in `src/main.rs` and `shaders/shell-frame.frag` so the pop-outs remain joined to the shell surface.

The CPU card toggles game mode through `src/game_mode.rs`. Capture the current Hyprland animation, blur and shadow options before changing them, and restore those values when game mode ends. Keep the snapshot scoped to the current Hyprland instance. Game mode preserves V-Shell animations and disables the shell contour shadow and lockscreen blur.

`src/notification_popout.rs` displays notifications from Amane's session D-Bus service. Keep the visible height, input region and top-right shape in sync with the shared shader. The notification slides down from the top with easing.

`src/lockscreen.rs` renders per-monitor Wayland session-lock surfaces through Amane's `App::lock`. `src/lockscreen/desktop.rs` captures and blurs each output in memory and falls back to the applied wallpaper. Keep capture time bounded and release images after unlocking. The fork must create the surfaces as soon as the lock is requested. `src/lockscreen/transition.rs` defines the emblem, form and background phases. After PAM succeeds, `Lock::unlock_with_transition` holds the lock until the closing phases end. Keep credentials inside the masked input and PAM submission callback. The `v-shell-lock` IPC action only starts the lock.

`src/wallpaper/video.rs` uses FFmpeg to decode the selected local video and make still thumbnails. Keep the resolution, frame queue and subprocess lifetime bounded. Use a still frame for palette extraction and lock fallback. The picker shows paths relative to the wallpaper directory and preserves source paths for selection and persistence.

Add V-Shell shortcuts in the V-Shell section of `hyprland.lua`.

`src/right_panels.rs` builds the power menu opened by the rail button or IPC and the volume/brightness controls. Keep their input regions aligned with the shared shader. `src/monitor_brightness.rs` uses `brightnessctl` or logind for internal backlights and optional DDC/CI for external displays. `src/rail_locks.rs` reads Caps Lock and Num Lock from Linux keyboard LEDs. Hyprland blurs the translucent `caelestia-rs-bar` layer.

Use `ThemeColors::surface` for backgrounds with their own alpha. The workspace, tray and status capsules share the rail opacity token in `src/material.rs`. The shell and dashboard have their own opacity tokens. The backgrounds are composited in the shared Wayland layer. Apply alpha to the fill so foreground text, icons and controls retain their contrast.

Use Amane widgets for UI and `Service` implementations for reactive state. Keep state updates distinct from rendering. Hyprland events use Unix sockets.

## Amane Fork

The framework fork is [GustavoCarmo11/amane](https://github.com/GustavoCarmo11/amane). Dashboard keyboard navigation requires the fork’s `Key::BackTab` mapping for XKB `ISO_Left_Tab`. The tray uses Amane’s `Method::sender()` to register StatusNotifierItems by object path. The launcher uses `TextInput::animated` for its caret and placeholder and `TextInput::repeat_vertical_arrows` for keyboard navigation. Rebuild the Amane CLI after changing its library because it embeds the sources.

## Build, Test, and Run

Amane generates ignored Cargo manifests with local paths. From the repository root, configure the target if needed, then run:

```sh
amane target "$PWD"  # only if V-Shell is not already the configured target
amane dev             # build, run, and rebuild when Rust sources change
amane compile         # build without starting the shell
```

After Amane generates the root manifest, run `cargo fmt`, `cargo fmt --check`, or `cargo test --manifest-path Cargo.toml`. Install or update the worker with `cargo install --path color-worker --force`. Run `cargo test --manifest-path color-worker/Cargo.toml` for color extraction tests. Do not commit ignored root manifests.

## Code Style and Naming

Follow `rustfmt` defaults. Use `snake_case` for functions, modules and files; `UpperCamelCase` for types and traits; and `UPPER_SNAKE_CASE` for constants. Material Design 3 is the shell-wide UI baseline: use shared color roles, shape, spacing, typography, component metrics, Material Symbols and motion tokens from `src/material.rs`. Prefer existing M3 buttons, cards, lists, segmented controls, switches and sliders; avoid one-off style values or raw icon glyphs. Use surface-container color roles for tonal elevation in the merged GLSL shell rather than adding unrelated shadows. Keep layout geometry local when it describes content sizing, and keep state changes separate from rendering. Retarget spatial motion with shared springs; use non-overshooting effects motion for color and opacity. Keep changes within the relevant module and reuse shared theme and motion behavior.

## Security and Change Practices

Pass external values as `Command` arguments and set timeouts. Validate wallpaper paths and MPRIS URLs; cap downloads. Online lyric lookup sends track title, artist and album metadata to the selected service. Do not commit secrets or generated manifests, and preserve XDG paths and user data.

Tests use Rust's built-in `#[test]` framework. Add focused tests beside the logic, particularly for motion math, parsers and state transitions. Existing tests cover motion and wallpaper color selection. No coverage threshold is defined.

## Commits and Pull Requests

Recent commit subjects are concise, mostly Portuguese, sometimes scoped (e.g. `style(bar):`). Use action-oriented subjects. PRs should explain behavior, list commands run, include screenshots for visual changes, and note compositor or hardware requirements.
