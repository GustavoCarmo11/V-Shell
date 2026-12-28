mod active_window;
mod drawer;
mod fullscreen;
mod game_mode;
mod image_preview;
mod launcher;
mod lockscreen;
mod material;
mod material_shapes;
mod modules;
mod monitor_brightness;
mod motion;
mod notification_popout;
mod rail_battery;
mod rail_clock;
mod rail_icons;
mod rail_locks;
mod rail_popout;
mod right_panels;
mod special_workspace;
mod status_popouts;
mod theme;
mod tray;
mod wallpaper;
mod workspace_motion;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use amane::{
    App, Apps, Audio, Bluetooth, Center, Color, Column, End, Full, Horizontal, InputArea, Key,
    Keyboard, Layer, LayerWindow, Monitor, Network, Parent, Pointer, Rectangle, Service,
    SpaceBetween, Stack, Start, Text, Vertical, Widget, Workspace, Workspaces, Zone,
};

use active_window::ActiveWindow;
use drawer::DrawerState;
use launcher::{LauncherState, PANEL_BOTTOM_GAP, PANEL_WIDTH as LAUNCHER_WIDTH};
use material::{shape as material_shape, space as material_space};
use modules::dashboard::{
    dashboard_dimensions, dashboard_key, dashboard_panel, dashboard_size_sample,
    set_dashboard_size_target,
};
use motion::{Motion, PanelId};
use rail_battery::RailBattery;
use rail_clock::RailClock;
use rail_icons::Slot as RailIconSlot;
use rail_locks::{ICON_SIZE as LOCK_ICON_SIZE, KeyLock, LockIndicator, RailLocks};
use special_workspace::SpecialWorkspace;
use status_popouts::{StatusSection, active_section, status_popout, status_trigger};
use theme::{SurfaceLayer, Theme, ThemeColors, ThemeMode};
use wallpaper::WallpaperService;
use workspace_motion::WorkspaceMotion;

const RAIL_WIDTH: f32 = 64.0;
const WINDOW_TITLE_MAX_CHARS: usize = 48;
const UI_FONT: &str = material::FONT_BODY;
const WORKSPACE_INDICATOR_SIZE: f32 = 44.0;
const WORKSPACE_PILL_HEIGHT: f32 = 23.0;
const WORKSPACE_ACTIVE_EXTRA_HEIGHT: f32 = 10.0;
// Spacing between adjacent workspace pills, in logical pixels.
const WORKSPACE_GAP: f32 = material_space::SM;
// Extra vertical room belongs to the outer background only, not between icons.
const WORKSPACE_GROUP_VERTICAL_PADDING: f32 = 16.0;
const BOTTOM_ACTIONS_HEIGHT: f32 = 240.0;
const BOTTOM_CLOCK_HEIGHT: f32 = 56.0;
const BOTTOM_CLOCK_FONT_INCREMENT: f32 = 1.0;
const BOTTOM_CLOCK_GAP: f32 = material_space::XL;
const BOTTOM_SECTION_HEIGHT: f32 = BOTTOM_ACTIONS_HEIGHT + BOTTOM_CLOCK_HEIGHT + BOTTOM_CLOCK_GAP;
const BORDER_SIZE: f32 = 14.0;
const BORDER_RADIUS: f32 = material_shape::PANEL;
const INNER_LEFT_RADIUS: f32 = material_shape::PANEL;
const INNER_RIGHT_RADIUS: f32 = material_shape::PANEL;
const DASHBOARD_TOP: f32 = BORDER_SIZE;
const DASHBOARD_MERGE_RADIUS: f32 = material_shape::CARD;

fn project_dir() -> &'static Path {
    static PROJECT: OnceLock<PathBuf> = OnceLock::new();
    PROJECT.get_or_init(|| {
        // Amane builds from a generated manifest, so resolve relative to the
        // entry point, which Cargo reports relative to the manifest or absolute.
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(file!())
            .parent()
            .and_then(Path::parent)
            .expect("src/main.rs must be inside the V-Shell project")
            .to_path_buf()
    })
}

fn shell_frame_shader() -> &'static Path {
    static SHADER: OnceLock<PathBuf> = OnceLock::new();
    SHADER.get_or_init(|| project_dir().join("shaders/shell-frame.frag"))
}

// Hover targets are placed on the monitor edges where each panel emerges.
const ORIGIN_HOVER_DEPTH: f32 = BORDER_SIZE + 28.0;
// --------------------------------------------------
// MAIN
// --------------------------------------------------

fn main() {
    let shader = shell_frame_shader();
    if !shader.is_file() {
        eprintln!(
            "V-Shell: shader da moldura indisponível em {}",
            shader.display()
        );
        std::process::exit(1);
    }

    // Subscribe to Hyprland's active-window events before the first frame.
    let _ = ActiveWindow::current();

    // Start Amane's desktop-entry scan before the Launcher is first opened.
    // Apps::listen scans XDG application and icon directories asynchronously.
    let _ = Apps::read().list().len();
    let _ = amane::Notifications::read().running();
    let _ = amane::Media::read().players().len();
    Theme::read().export_scheme();
    let _scheme_watch = theme::scheme::watch();

    App::new()
        .font(UI_FONT)
        .ipc("v-shell-toggle-launcher", |_| {
            if LauncherState::is_open() {
                LauncherState::close();
            } else {
                LauncherState::open();
            }
            String::new()
        })
        .ipc("v-shell-toggle-dashboard", |_| {
            if DrawerState::is_open() {
                DrawerState::close();
            } else {
                DrawerState::open();
            }
            String::new()
        })
        .ipc("v-shell-toggle-power-menu", |_| {
            right_panels::toggle_power();
            String::new()
        })
        .ipc("v-shell-media-feedback", right_panels::media_feedback)
        .ipc("v-shell-reload-profile", |_| {
            std::thread::spawn(image_preview::reload_profile);
            String::new()
        })
        .ipc("v-shell-lock", |_| {
            lockscreen::start();
            String::new()
        })
        .lock(lockscreen::view)
        .window_per_monitor(background)
        // Quatro exclusões invisíveis: esquerda (rail), topo, direita e base.
        .window_per_monitor(exclusion_left)
        .window_per_monitor(exclusion_top)
        .window_per_monitor(exclusion_right)
        .window_per_monitor(exclusion_bottom)
        // Uma única janela reúne moldura, rail, Dashboard e Launcher.
        .window_per_monitor(content_window)
        .run();
}

// --------------------------------------------------
// BACKGROUND
// --------------------------------------------------

fn background(_monitor: &Monitor) -> LayerWindow {
    lockscreen::desktop::clear_if_unlocked();
    let (previous, current, progress) = WallpaperService::transition_snapshot();

    let mut layers: Vec<Box<dyn Widget>> = Vec::new();

    if let Some(image) = previous {
        layers.push(Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .fill(image)
                .opacity(1.0 - progress),
        ));
    }

    if let Some(image) = current {
        layers.push(Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .fill(image)
                .opacity(progress),
        ));
    }

    if layers.is_empty() {
        layers.push(Box::new(Rectangle::new().width(Parent).height(Parent)));
    }

    LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Background)
        .space(Zone::Ignore)
        .namespace("caelestia-rs-background")
        .click_through()
        .child(Stack::new(layers))
}

// --------------------------------------------------
// EXCLUSIONS
// --------------------------------------------------

fn exclusion_left(monitor: &Monitor) -> LayerWindow {
    LayerWindow::new()
        .width(RAIL_WIDTH)
        .height(Full)
        .anchor_horizontal(Horizontal::Left)
        .layer(Layer::Top)
        .space(Zone::Reserve)
        .namespace("caelestia-rs-exclusion-left")
        .visible(!fullscreen::Fullscreen::on(&monitor.name))
        .click_through()
        .child(Rectangle::new().width(Parent).height(Parent))
}

fn exclusion_top(monitor: &Monitor) -> LayerWindow {
    LayerWindow::new()
        .width(Full)
        .height(BORDER_SIZE)
        .anchor_vertical(Vertical::Top)
        .layer(Layer::Top)
        .space(Zone::Reserve)
        .namespace("caelestia-rs-exclusion-top")
        .visible(!fullscreen::Fullscreen::on(&monitor.name))
        .click_through()
        .child(Rectangle::new().width(Parent).height(Parent))
}

fn exclusion_right(monitor: &Monitor) -> LayerWindow {
    LayerWindow::new()
        .width(BORDER_SIZE)
        .height(Full)
        .anchor_horizontal(Horizontal::Right)
        .layer(Layer::Top)
        .space(Zone::Reserve)
        .namespace("caelestia-rs-exclusion-right")
        .visible(!fullscreen::Fullscreen::on(&monitor.name))
        .click_through()
        .child(Rectangle::new().width(Parent).height(Parent))
}

fn exclusion_bottom(monitor: &Monitor) -> LayerWindow {
    LayerWindow::new()
        .width(Full)
        .height(BORDER_SIZE)
        .anchor_vertical(Vertical::Bottom)
        .layer(Layer::Top)
        .space(Zone::Reserve)
        .namespace("caelestia-rs-exclusion-bottom")
        .visible(!fullscreen::Fullscreen::on(&monitor.name))
        .click_through()
        .child(Rectangle::new().width(Parent).height(Parent))
}

// --------------------------------------------------
// UNIFIED CONTENT WINDOW
// --------------------------------------------------

fn anchored_dashboard_top(
    width: f32,
    height: f32,
    progress: f32,
    deformation: amane::Transform,
) -> f32 {
    // Keep the entire transformed upper edge inside the frame during the opening spring.
    let lowest_corner = (1.0 - deformation.sy) * height * 0.5 + deformation.ky.abs() * width * 0.5;
    // Progress already contains the shared braking curve. Follow the deformed
    // attachment point without clipping or easing the same trajectory twice.
    -height + (height + DASHBOARD_TOP - lowest_corner) * progress.clamp(0.0, 1.0)
}

#[cfg(test)]
#[test]
fn the_dashboard_top_stays_joined_during_overshoot() {
    let (width, height) = (928.0, 592.0);
    let deformation = amane::Transform::from_row(1.04, 0.02, 0.02, 0.96, 0.0, 0.0);
    let top = anchored_dashboard_top(width, height, 1.05, deformation);
    for x in [-width * 0.5, width * 0.5] {
        let edge = top + height * 0.5 + deformation.map(x, -height * 0.5).1;
        assert!(edge <= DASHBOARD_TOP + 0.001);
    }
    assert_eq!(
        anchored_dashboard_top(width, height, 0.0, amane::Transform::IDENTITY),
        -height
    );
}

fn content_window(monitor: &Monitor) -> LayerWindow {
    motion::with_frame(&monitor.name, || content_frame(monitor))
}

fn content_frame(monitor: &Monitor) -> LayerWindow {
    let window = LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Top)
        .space(Zone::Ignore)
        .namespace("caelestia-rs-bar");
    let (rail_reveal, fullscreen) = fullscreen::Fullscreen::rail_visibility(&monitor.name);
    if fullscreen && rail_reveal == 0.0 {
        return window
            .visible(false)
            .click_through()
            .child(Rectangle::new().width(Parent).height(Parent));
    }
    // Keep the closing animation visible when Hyprland has already lowered
    // top-layer surfaces behind the fullscreen window.
    let window = if fullscreen {
        window.layer(Layer::Overlay)
    } else {
        window
    };
    let retract = 1.0 - rail_reveal;
    let game_mode = game_mode::GameMode::status().enabled;
    let theme = Theme::snapshot();

    // BlobRect follows the Dashboard's actual scene-space velocity.
    // The same affine deformation is applied to its widget and to its SDF.
    let dashboard_available_width = monitor.width as f32 - 2.0 * RAIL_WIDTH;
    let dashboard_target = dashboard_dimensions(dashboard_available_width);
    set_dashboard_size_target(
        &monitor.name,
        dashboard_target.panel_width,
        dashboard_target.panel_height,
    );
    let (panel_width, panel_height, size_settled) = dashboard_size_sample(&monitor.name);
    let travel_y = panel_height + DASHBOARD_TOP;
    let motion = DrawerState::sample(travel_y);

    let motion_progress = motion.progress;
    let deformation = motion.deformation;

    let panel_left = ((monitor.width as f32 - panel_width) / 2.0).max(0.0);
    let panel_top = anchored_dashboard_top(panel_width, panel_height, motion_progress, deformation);

    // The Launcher uses the shared spring and BlobRect deformation engine,
    // but travels upward from the bottom-center origin.
    let launcher_height = LauncherState::height();
    let launcher_travel = launcher_height + PANEL_BOTTOM_GAP;
    let launcher_motion = LauncherState::sample(-launcher_travel);
    let launcher_progress = launcher_motion.progress;
    let launcher_offset = launcher_travel * launcher_progress;
    let launcher_deformation = launcher_motion.deformation;
    // The panel is bottom-aligned. When open, its lower edge meets the inner
    // edge of the bottom frame; when closed, it is fully below the monitor.
    let launcher_panel_top = monitor.height as f32 - launcher_offset;
    let launcher_translate_y = launcher_height - launcher_offset;
    let launcher_panel_left = ((monitor.width as f32 - LAUNCHER_WIDTH) / 2.0).max(0.0);

    let status_panel = status_popout(
        theme,
        monitor.width as f32,
        monitor.height as f32,
        BORDER_SIZE,
    );
    let power_open = right_panels::power_is_open();
    let power_panel = right_panels::power_panel(theme, monitor);
    let power_visible = power_open || power_panel.progress > 0.001;
    let controls_panel = right_panels::controls_panel(theme, monitor, power_visible);
    let (controls_hover, controls_input) =
        right_panels::controls_hover_area(monitor, BORDER_SIZE, &controls_panel, power_visible);
    let notification = notification_popout::panel(theme, monitor);

    // Keep origin hover targets independent of the panel animation, so
    // dismissing a panel under a stationary pointer does not re-enter it.
    let launcher_origin_y = monitor.height as f32 - ORIGIN_HOVER_DEPTH;

    // Pointer input covers the rail and the two panel-origin areas, then
    // expands to the lower-left status-panel area while a pop-out is active.
    // Dashboard emerges from the top-center edge; Launcher emerges from bottom-center.
    // These source regions remain interactive even when the panels are hidden.
    let tray_items = tray::items();
    let tray_icons = tray::icons(&tray_items);
    let tray_popout = tray::popout(
        monitor,
        &tray_items,
        theme,
        launcher_motion.is_open || power_open,
    );
    let (tray_widget, tray_geometry) = tray_popout.unzip();
    let mut input_areas = vec![
        InputArea {
            x: 0,
            y: 0,
            width: RAIL_WIDTH as i32,
            height: monitor.height as i32,
        },
        InputArea {
            x: panel_left.floor() as i32,
            y: 0,
            width: panel_width.ceil() as i32,
            height: ORIGIN_HOVER_DEPTH.ceil() as i32,
        },
        InputArea {
            x: launcher_panel_left.floor() as i32,
            y: (monitor.height as f32 - ORIGIN_HOVER_DEPTH).floor() as i32,
            width: LAUNCHER_WIDTH.ceil() as i32,
            height: ORIGIN_HOVER_DEPTH.ceil() as i32,
        },
    ];
    input_areas.extend(controls_input);
    input_areas.extend(power_panel.input_area(monitor));
    input_areas.extend(notification.as_ref().and_then(|panel| panel.input));
    for geometry in [status_panel.geometry, tray_geometry].into_iter().flatten() {
        input_areas.extend(geometry.input(monitor.width as f32, monitor.height as f32));
    }

    let mut dashboard_hover_left = panel_left;
    let mut dashboard_hover_right = panel_left + panel_width;
    let mut dashboard_hover_bottom = ORIGIN_HOVER_DEPTH;
    if motion_progress > 0.001 {
        // The transformed panel can extend beyond its layout rectangle. Expand
        // the layer-shell input area to the exact axis-aligned bounds of its
        // centered affine transform so pointer interaction follows the shape.
        let half_width = panel_width * 0.5;
        let half_height = panel_height * 0.5;
        let extent_x = deformation.sx.abs() * half_width + deformation.kx.abs() * half_height;
        let extent_y = deformation.ky.abs() * half_width + deformation.sy.abs() * half_height;
        let center_x = panel_left + half_width;
        let center_y = panel_top + half_height;

        let input_left = (center_x - extent_x).max(0.0);
        let input_right = (center_x + extent_x).min(monitor.width as f32);
        let input_top = (center_y - extent_y).max(0.0);
        let input_bottom = (center_y + extent_y).min(monitor.height as f32);
        dashboard_hover_left = dashboard_hover_left.min(input_left);
        dashboard_hover_right = dashboard_hover_right.max(input_right);
        dashboard_hover_bottom = dashboard_hover_bottom.max(input_bottom);

        if input_right > input_left && input_bottom > input_top {
            input_areas.push(InputArea {
                x: input_left.floor() as i32,
                y: input_top.floor() as i32,
                width: (input_right - input_left).ceil() as i32,
                height: (input_bottom - input_top).ceil() as i32,
            });
        }
    }

    if launcher_motion.is_open {
        // While the Launcher is active, keep the whole monitor in the input
        // region so clicks outside the panel can dismiss it.
        input_areas.clear();
        input_areas.push(InputArea {
            x: 0,
            y: 0,
            width: monitor.width as i32,
            height: monitor.height as i32,
        });
    }

    if launcher_progress > 0.001 && !launcher_motion.is_open {
        // During the closing animation, keep only the panel bounds interactive.
        // While open, the full-monitor area above already covers this rectangle.
        let half_width = LAUNCHER_WIDTH * 0.5;
        let half_height = launcher_height * 0.5;
        let extent_x = launcher_deformation.sx.abs() * half_width
            + launcher_deformation.kx.abs() * half_height;
        let extent_y = launcher_deformation.ky.abs() * half_width
            + launcher_deformation.sy.abs() * half_height;
        let center_x = monitor.width as f32 * 0.5;
        let center_y = launcher_panel_top + half_height;

        let input_left = (center_x - extent_x).max(0.0);
        let input_right = (center_x + extent_x).min(monitor.width as f32);
        let input_top = (center_y - extent_y).max(0.0);
        let input_bottom = (center_y + extent_y).min(monitor.height as f32);

        if input_right > input_left && input_bottom > input_top {
            input_areas.push(InputArea {
                x: input_left.floor() as i32,
                y: input_top.floor() as i32,
                width: (input_right - input_left).ceil() as i32,
                height: (input_bottom - input_top).ceil() as i32,
            });
        }
    }

    let surface = theme.surface(SurfaceLayer::Shell);

    // Slide the rail and any open panels toward the edges they emerge from.
    // The frame itself contracts toward those edges with its normal fill.
    let rail_x = -RAIL_WIDTH * retract;
    let dashboard_y = -travel_y * retract;
    let launcher_y = launcher_travel * retract;
    let left_slide = |geometry: Option<rail_popout::Geometry>| {
        geometry.map_or(0.0, |geometry| {
            -((geometry.bounds[0] + geometry.bounds[2]) * retract)
        })
    };
    let status_x = left_slide(status_panel.geometry);
    let tray_x = left_slide(tray_geometry);
    let power_x = (monitor.width as f32 - power_panel.bounds[0]) * retract;
    let controls_x = (monitor.width as f32 - controls_panel.bounds[0]) * retract;
    let notification_height = notification
        .as_ref()
        .map_or(0.0, |panel| panel.visible_height);
    let slide_bounds = |mut bounds: [f32; 4], slide: f32| {
        bounds[0] += slide;
        bounds
    };
    let slide_widget = |widget, x, y| {
        if x == 0.0 && y == 0.0 {
            widget
        } else {
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .translate(x, y)
                .child(widget)
        }
    };

    let dashboard_bottom = panel_top
        + (panel_height + deformation.sy.abs() * panel_height + deformation.ky.abs() * panel_width)
            * 0.5;
    let launcher_top = launcher_panel_top
        + (launcher_height
            - launcher_deformation.sy.abs() * launcher_height
            - launcher_deformation.ky.abs() * LAUNCHER_WIDTH)
            * 0.5;
    let shader_values = vec![
        // Rail width, frame thickness, inner-left radius, inner-right radius.
        [
            RAIL_WIDTH * rail_reveal,
            BORDER_SIZE * rail_reveal,
            INNER_LEFT_RADIUS * rail_reveal,
            INNER_RIGHT_RADIUS * rail_reveal,
        ],
        // Shared surface RGBA. A negative alpha disables the contour shadow.
        [
            surface.red() as f32 / 255.0,
            surface.green() as f32 / 255.0,
            surface.blue() as f32 / 255.0,
            if game_mode {
                -material::opacity::SHELL
            } else {
                material::opacity::SHELL
            },
        ],
        // Dashboard geometry in full-window coordinates.
        [
            panel_left,
            panel_top + dashboard_y,
            panel_width,
            panel_height,
        ],
        // Dashboard style and notification width.
        [
            BORDER_RADIUS,
            motion.surface_signal(
                BORDER_SIZE - dashboard_bottom,
                BORDER_SIZE,
                DASHBOARD_MERGE_RADIUS,
            ),
            DASHBOARD_MERGE_RADIUS,
            notification.as_ref().map_or(0.0, |panel| panel.width),
        ],
        // Same centered 2D deformation matrix used by the Dashboard widget.
        [
            deformation.sx,
            deformation.kx,
            deformation.ky,
            deformation.sy,
        ],
        // Launcher geometry in full-window coordinates.
        [
            launcher_panel_left,
            launcher_panel_top + launcher_y,
            LAUNCHER_WIDTH,
            launcher_height,
        ],
        // Launcher style and visible notification height.
        [
            material_shape::PANEL,
            launcher_motion.surface_signal(
                launcher_top - (monitor.height as f32 - BORDER_SIZE),
                BORDER_SIZE,
                material_shape::CARD,
            ),
            material_shape::CARD,
            notification_height * rail_reveal,
        ],
        // Same centered 2D deformation matrix used by the Launcher clip.
        [
            launcher_deformation.sx,
            launcher_deformation.kx,
            launcher_deformation.ky,
            launcher_deformation.sy,
        ],
        status_panel
            .geometry
            .map_or([0.0; 4], |geometry| slide_bounds(geometry.bounds, status_x)),
        [
            rail_popout::RADIUS,
            status_panel
                .geometry
                .map_or(0.0, |geometry| geometry.surface_signal),
            rail_popout::MERGE_RADIUS,
            tray_geometry.map_or(0.0, |geometry| geometry.surface_signal),
        ],
        status_panel
            .geometry
            .map_or([0.0; 4], rail_popout::Geometry::matrix),
        slide_bounds(power_panel.bounds, power_x),
        slide_bounds(controls_panel.bounds, controls_x),
        [
            power_panel.surface_signal,
            controls_panel.progress,
            power_panel.stretch,
            material_shape::CONTROL,
        ],
        tray_geometry.map_or([0.0; 4], |geometry| slide_bounds(geometry.bounds, tray_x)),
        tray_geometry.map_or([0.0; 4], rail_popout::Geometry::matrix),
    ];

    let surface_layer = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .fill(Color::TRANSPARENT)
        .shader(shell_frame_shader())
        .shader_values(shader_values);

    // The rail contains controls only. Its background is supplied by the SDF.
    let rail_layer = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .translate(rail_x, 0.0)
        .align_child(Start, Start)
        .child(rail(
            theme,
            monitor.height as f32,
            &monitor.name,
            &tray_icons,
        ));

    // The Dashboard shares the same SDF surface and retains its centered top anchor.
    let dashboard_layer = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .align_child(Center, Start)
        .child(
            // Keep the selected page alive throughout the closing spring; the
            // open target flips as soon as hover ends, while progress reaches
            // zero only after the panel has finished leaving the screen.
            dashboard_panel(
                theme,
                motion_progress > 0.0,
                motion.settled && size_settled,
                panel_width,
                panel_height,
                dashboard_available_width,
                motion::panel_screen_rows(
                    panel_top + dashboard_y,
                    panel_width,
                    panel_height,
                    monitor.height as f32,
                    deformation,
                ),
            )
            .opacity(motion.content_opacity)
            .transform_matrix(deformation)
            .translate(0.0, panel_top + dashboard_y),
        );

    // The Launcher shares the fullscreen SDF with the rail and bottom frame.
    // Its bottom edge meets the inner edge of the bottom frame, so the bottom
    // perimeter visually connects the panel back to the left rail.
    let launcher_pointer = if launcher_motion.is_open {
        LauncherState::pointer(&monitor.name).and_then(|(x, y)| {
            let inverse = launcher_deformation.invert()?;
            Some(inverse.map(
                x - monitor.width as f32 * 0.5,
                y - launcher_panel_top - launcher_height * 0.5,
            ))
        })
    } else {
        None
    };
    let launcher_screen_bottom = motion::panel_screen_rows(
        launcher_panel_top + launcher_y,
        LAUNCHER_WIDTH,
        launcher_height,
        monitor.height as f32,
        launcher_deformation,
    )
    .end;
    let launcher_layer = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .align_child(Center, End)
        .child(
            LauncherState::panel(
                theme,
                launcher_motion,
                launcher_height,
                launcher_screen_bottom,
                launcher_pointer,
            )
            .transform_matrix(launcher_deformation)
            .translate(0.0, launcher_translate_y + launcher_y),
        );

    // Hover is detected at each module's origin in the perimeter, not on rail icons.
    // Dashboard starts at the top-center edge.
    // One stable hit target bridges the trigger and the animated panel.
    let dashboard_hover = DrawerState::hover_area(
        Rectangle::new()
            .width(dashboard_hover_right - dashboard_hover_left)
            .height(dashboard_hover_bottom)
            .translate(dashboard_hover_left, 0.0),
    );

    // Launcher starts at the bottom-center edge.
    let launcher_origin_hover = Rectangle::new()
        .width(LAUNCHER_WIDTH)
        .height(ORIGIN_HOVER_DEPTH)
        .fill(Color::TRANSPARENT)
        .cursor(Pointer)
        .translate(launcher_panel_left, launcher_origin_y)
        .on_hover(|inside| {
            if inside && !right_panels::power_is_open() {
                LauncherState::open();
            }
        });

    let status_geometry = status_panel.geometry;
    let output = monitor.name.clone();
    let leave_output = output.clone();
    let root = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .on_move(move |point| {
            tray::set_pointer(&output, point);
            // Status icons handle their own motion events. The remaining
            // coordinates either belong to the popout itself or start its close.
            status_popouts::update_pointer(
                status_geometry.is_some_and(|panel| panel.contains(point)),
            );
            if launcher_motion.is_open {
                LauncherState::set_pointer(&output, Some((point.x, point.y)));
            }
        })
        .on_hover(move |inside| {
            if !inside {
                tray::clear_pointer();
                status_popouts::update_pointer(false);
                LauncherState::set_pointer(&leave_output, None);
            }
        });
    let accepts_input = rail_reveal == 1.0 && !fullscreen;
    window
        // Exclusive gives the open panel keyboard focus without a click.
        .keyboard(
            if accepts_input
                && (power_open
                    || LauncherState::is_open()
                    || DrawerState::is_open()
                    || (Motion::is_open(PanelId::QuickSettings)
                        && active_section() == StatusSection::Wifi))
            {
                Keyboard::Exclusive
            } else {
                Keyboard::None
            },
        )
        .on_key(move |key| {
            if right_panels::power_is_open() {
                right_panels::power_key(key);
            } else if LauncherState::is_open() {
                if key == Key::Escape {
                    LauncherState::close();
                }
            } else if DrawerState::is_open() {
                if key == Key::Escape {
                    DrawerState::close();
                } else {
                    dashboard_key(key, dashboard_available_width);
                }
            }
        })
        .input_region(if accepts_input {
            input_areas
        } else {
            Vec::new()
        })
        .child(
            root
                // The full-screen input region is enabled only while the
                // Launcher is open. A click not handled by a panel/control
                // therefore dismisses it, even after the pointer left the panel.
                .on_click(|_| {
                    if LauncherState::is_open() {
                        LauncherState::close();
                    }
                })
                .child(
                    Stack::new(vec![
                        Box::new(surface_layer),
                        // Stable target order while the panel content changes.
                        Box::new(dashboard_hover),
                        Box::new(controls_hover),
                        Box::new(launcher_origin_hover),
                        Box::new(rail_layer),
                        Box::new(dashboard_layer),
                        Box::new(launcher_layer),
                        Box::new(slide_widget(
                            tray_widget.unwrap_or_else(|| Rectangle::new().width(0.0).height(0.0)),
                            tray_x,
                            0.0,
                        )),
                        Box::new(slide_widget(status_panel.widget, status_x, 0.0)),
                        Box::new(controls_panel.widget.translate(controls_x, 0.0)),
                        Box::new(power_panel.widget.translate(power_x, 0.0)),
                        Box::new(slide_widget(
                            notification.map_or_else(
                                || Rectangle::new().width(0.0).height(0.0),
                                |panel| panel.widget,
                            ),
                            0.0,
                            -notification_height * retract,
                        )),
                    ])
                    .width(Parent)
                    .height(Parent),
                ),
        )
}

// --------------------------------------------------
// RAIL CONTENT
// --------------------------------------------------

fn rail(theme: ThemeColors, height: f32, output: &str, tray_items: &[tray::Icon]) -> Rectangle {
    let special_active = SpecialWorkspace::active_on(output);

    let workspaces = Workspaces::read();
    let workspace_list = workspaces.list();
    let workspace_count = workspace_list.len();

    // Track animations by stable Hyprland workspace ID, not by their current
    // position in the filtered list. Positions can shift when a workspace is
    // created or removed, but the animation must stay attached to the same ID.
    let workspace_ids: Vec<String> = workspace_list
        .iter()
        .map(|workspace| workspace.id().to_string())
        .collect();
    let active_workspace_id = workspace_list
        .iter()
        .find(|workspace| workspace.active())
        .map(|workspace| workspace.id().to_string());

    // The group target follows the real pill heights, reserving the active
    // pill's extra height while keeping adjacent shapes tightly packed.
    let regular_target_height = if workspace_count == 0 {
        WORKSPACE_INDICATOR_SIZE
    } else {
        workspace_count as f32 * WORKSPACE_PILL_HEIGHT
            + workspace_count.saturating_sub(1) as f32 * WORKSPACE_GAP
            + WORKSPACE_ACTIVE_EXTRA_HEIGHT * u8::from(active_workspace_id.is_some()) as f32
    };

    let workspace_group_target_height = regular_target_height + WORKSPACE_GROUP_VERTICAL_PADDING;

    WorkspaceMotion::set_target(
        output,
        active_workspace_id.as_deref(),
        &workspace_ids,
        special_active,
        workspace_group_target_height,
    );

    let workspace_motion = WorkspaceMotion::sample(output);
    let workspace_group_height =
        WorkspaceMotion::group_height(output, workspace_group_target_height);
    let special_progress = workspace_motion.special_progress;
    let regular_opacity = 1.0 - special_progress;

    let workspace_progresses: Vec<f32> = workspace_list
        .iter()
        .map(|workspace| {
            let workspace_id = workspace.id().to_string();
            WorkspaceMotion::workspace_progress(output, &workspace_id)
        })
        .collect();

    let regular_height = if workspace_count == 0 {
        WORKSPACE_INDICATOR_SIZE
    } else {
        workspace_progresses
            .iter()
            .map(|progress| workspace_pill_height(*progress))
            .sum::<f32>()
            + workspace_count.saturating_sub(1) as f32 * WORKSPACE_GAP
    };

    let mut workspace_buttons: Vec<Box<dyn Widget>> = Vec::new();
    // Keep existing pills anchored at a fixed top inset while the group surface
    // grows or shrinks. Recentering the column would move every pill on count changes.
    let workspace_content_offset_y = WORKSPACE_GROUP_VERTICAL_PADDING * 0.5;

    if special_progress < 0.999 {
        for (workspace, active_progress) in
            workspace_list.iter().zip(workspace_progresses.into_iter())
        {
            workspace_buttons.push(Box::new(workspace_button(
                workspace,
                theme,
                active_progress,
            )));
        }
    }

    let workspace_column = Column::new(workspace_buttons)
        .width(Parent)
        .height(regular_height)
        .gap(WORKSPACE_GAP)
        .align(Center)
        .justify(Start);

    let mut workspace_layers: Vec<Box<dyn Widget>> = Vec::new();

    // The opaque capsule is independent of the special-workspace crossfade.
    workspace_layers.push(Box::new(
        Rectangle::new()
            .width(Parent)
            .height(workspace_group_height)
            .align_child(Center, Center)
            .child(
                Rectangle::new()
                    .width(material::component::ICON_BUTTON)
                    .height(Parent)
                    .radius(material_shape::FULL)
                    .fill(theme.surface(SurfaceLayer::Workspaces)),
            ),
    ));

    workspace_layers.push(Box::new(
        Rectangle::new()
            .width(Parent)
            .height(regular_height)
            .align_child(Center, Center)
            .opacity(regular_opacity)
            .child(workspace_column)
            .translate(0.0, workspace_content_offset_y),
    ));

    // Keep the special-workspace star centered in the full group, without
    // collapsing the group's height.
    if special_progress > 0.001 {
        workspace_layers.push(Box::new(
            Rectangle::new()
                .width(Parent)
                .height(workspace_group_height)
                .opacity(special_progress)
                .align_child(Center, Center)
                .child(material::vectors::star_rate(
                    22.0 * workspace_motion.special_scale,
                    theme.active_text,
                )),
        ));
    }

    let workspace_group = Rectangle::new()
        .width(Parent)
        .height(workspace_group_height)
        .clip()
        .child(
            Stack::new(workspace_layers)
                .width(Parent)
                .height(workspace_group_height),
        );

    let workspace_section = Column::new(vec![
        Box::new(Rectangle::new().width(1.0).height(10.0)),
        Box::new(workspace_group),
    ])
    .width(Parent)
    .gap(material_space::SM)
    .align(Center)
    .justify(Start);

    let rail_content_height = (height - 2.0 * material_space::SM).max(0.0);
    let workspace_bottom = 10.0 + material_space::SM + workspace_group_height;
    let (locks, locks_height) = RailLocks::read().layout();
    let clock_top = rail_content_height - BOTTOM_SECTION_HEIGHT;
    let lower_group_top = clock_top - locks_height;
    let tray_height = tray::height(
        tray_items,
        lower_group_top - workspace_bottom - 2.0 * material_space::LG - 48.0,
    );
    let tray_gap = (tray_height * 0.5).min(material_space::LG * tray::visibility(tray_items));
    let tray_top = lower_group_top - tray_height - tray_gap;
    let free_top = workspace_bottom + material_space::MD;
    let title_span = (tray_top - material_space::MD - free_top).max(0.0);
    let window_section = active_window_area(theme, free_top, title_span, rail_content_height * 0.5);

    // A shared surface groups the bottom actions; each icon itself stays
    // transparent and uses the high-contrast on-surface color.
    let battery = RailBattery::snapshot();
    let audio = Audio::read();
    let network = Network::read();
    let bluetooth = Bluetooth::read();
    let mut bottom_action_widgets: Vec<Box<dyn Widget>> = vec![
        Box::new(theme_button(theme)),
        Box::new(status_button(
            RailIconSlot::Volume,
            if audio.muted() || audio.volume() == 0 {
                material::icon::VOLUME_OFF
            } else if audio.volume() < 50 {
                material::icon::VOLUME_DOWN
            } else {
                material::icon::VOLUME_UP
            },
            theme,
            StatusSection::Audio,
        )),
        Box::new(status_button(
            RailIconSlot::Microphone,
            if audio.microphone_muted() {
                material::icon::MIC_OFF
            } else {
                material::icon::MIC
            },
            theme,
            StatusSection::Audio,
        )),
        Box::new(status_button(
            RailIconSlot::Wifi,
            if network.wifi_enabled() {
                material::icon::WIFI
            } else {
                material::icon::WIFI_OFF
            },
            theme,
            StatusSection::Wifi,
        )),
        Box::new(status_button(
            RailIconSlot::Bluetooth,
            if !bluetooth.powered() {
                material::icon::BLUETOOTH_DISABLED
            } else if bluetooth.devices().iter().any(|device| device.connected()) {
                material::icon::BLUETOOTH_CONNECTED
            } else {
                material::icon::BLUETOOTH
            },
            theme,
            StatusSection::Bluetooth,
        )),
    ];
    if battery.present {
        bottom_action_widgets.push(Box::new(status_trigger(
            StatusSection::Battery,
            battery_indicator(battery.percent, battery.charging, battery.plugged_in, theme),
        )));
    }
    bottom_action_widgets.push(Box::new(
        rail_icons::frame(material::vectors::power_settings_new(
            material::component::ICON_COMPACT,
            theme.accent,
        ))
        .cursor(Pointer)
        .on_click(|button| {
            if button == amane::Button::Left {
                right_panels::toggle_power();
            }
        }),
    ));
    let bottom_actions = Column::new(bottom_action_widgets)
        .width(Parent)
        .height(Parent)
        .gap(0.0)
        .align(Center)
        .justify(Center);

    let bottom_actions_plate = Rectangle::new()
        .width(material::component::ICON_BUTTON)
        .height(BOTTOM_ACTIONS_HEIGHT)
        .radius(material_shape::FULL)
        .fill(theme.surface(SurfaceLayer::StatusIcons))
        .align_child(Center, Center)
        .child(bottom_actions);
    let bottom_section = Column::new(vec![
        Box::new(rail_clock(theme)),
        Box::new(bottom_actions_plate),
    ])
    .width(Parent)
    .height(BOTTOM_SECTION_HEIGHT)
    .gap(BOTTOM_CLOCK_GAP)
    .align(Center)
    .justify(Center);

    Rectangle::new()
        .width(RAIL_WIDTH)
        .height(height)
        .padding(material_space::SM)
        .align_child(Center, Center)
        .child(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .child(
                    Stack::new(vec![
                        Box::new(
                            Column::new(vec![
                                Box::new(workspace_section),
                                Box::new(bottom_section),
                            ])
                            .width(Parent)
                            .height(Parent)
                            .align(Center)
                            .justify(SpaceBetween),
                        ),
                        Box::new(window_section),
                        Box::new(rail_lock_indicators(locks, clock_top, theme)),
                        Box::new(
                            Rectangle::new()
                                .width(Parent)
                                .height(tray_height)
                                .align_child(Center, Start)
                                .translate(0.0, tray_top)
                                .child(if tray_height > 0.0 {
                                    tray::rail(
                                        tray_items,
                                        output,
                                        tray_top + material_space::SM,
                                        tray_height,
                                        theme,
                                    )
                                } else {
                                    Rectangle::new().width(0.0).height(0.0)
                                }),
                        ),
                    ])
                    .width(Parent)
                    .height(Parent),
                )
                // The content was a couple of pixels right of the visual center.
                .translate(-2.0, 0.0),
        )
}

// --------------------------------------------------
// WORKSPACES
// --------------------------------------------------

fn workspace_pill_height(active_progress: f32) -> f32 {
    WORKSPACE_PILL_HEIGHT + WORKSPACE_ACTIVE_EXTRA_HEIGHT * active_progress.clamp(-0.10, 1.10)
}

fn workspace_button(workspace: &Workspace, theme: ThemeColors, active_progress: f32) -> Rectangle {
    let id = workspace.id();

    // Inactive workspaces rest as compact pills; the active one grows taller
    // and wider while retaining the same capsule shape.
    let morph = active_progress.clamp(-0.10, 1.10);
    let active_opacity = active_progress.clamp(0.0, 1.0);
    let width = 16.0 + 2.0 * morph;
    let indicator_height = workspace_pill_height(active_progress);
    let radius = indicator_height * 0.5;
    let x = (WORKSPACE_INDICATOR_SIZE - width) * 0.5;
    let y = 0.0;

    let mut layers: Vec<Box<dyn Widget>> = Vec::new();

    layers.push(Box::new(
        Rectangle::new()
            .width(width)
            .height(indicator_height)
            .radius(radius)
            .fill(theme.workspace_occupied_surface)
            .opacity(1.0)
            .translate(x, y),
    ));

    if active_opacity > 0.001 {
        layers.push(Box::new(
            Rectangle::new()
                .width(width)
                .height(indicator_height)
                .radius(radius)
                .fill(theme.workspace_active_surface)
                .opacity(active_opacity)
                .translate(x, y),
        ));
    }

    Rectangle::new()
        .width(WORKSPACE_INDICATOR_SIZE)
        .height(indicator_height)
        .fill(Color::TRANSPARENT)
        .cursor(Pointer)
        .child(Stack::new(layers).width(Parent).height(Parent))
        .on_click(move |_| {
            Workspaces::focus(id);
        })
}

fn active_window_area(
    theme: ThemeColors,
    top: f32,
    title_span: f32,
    rail_center: f32,
) -> Rectangle {
    let area = Rectangle::new()
        .width(Parent)
        .height(title_span)
        .translate(0.0, top);
    if title_span < material_space::XL {
        return area;
    }
    let window = ActiveWindow::current();
    let title = window
        .as_ref()
        .map(|window| window.title.as_str())
        .filter(|title| !title.trim().is_empty())
        .unwrap_or("Desktop");

    let max_width = title_span.min(480.0);
    let (previous_title, title_progress) = ActiveWindow::title_transition();
    let incoming_opacity = title_progress.clamp(0.0, 1.0);
    let outgoing_opacity = 1.0 - incoming_opacity;

    let title_layer = |label: &str, opacity: f32| {
        let text = window_title_text(label, max_width, theme.accent);
        let width = match text.width() {
            amane::Size::Fixed(width) => width.min(max_width),
            _ => max_width,
        };
        let offset = window_title_offset(top, title_span, rail_center, width);
        let line = Rectangle::new()
            .width(width)
            .height(text.height())
            .align_child(Center, Center)
            .child(text)
            .rotate(90.0);
        Rectangle::new()
            .width(Parent)
            .height(width)
            .align_child(Center, Center)
            .translate(0.0, offset)
            .opacity(opacity)
            .child(line)
    };
    let mut title_layers: Vec<Box<dyn Widget>> = Vec::new();
    if let Some(previous_title) = previous_title
        && outgoing_opacity > 0.001
    {
        title_layers.push(Box::new(title_layer(&previous_title, outgoing_opacity)));
    }
    title_layers.push(Box::new(title_layer(title, incoming_opacity)));

    area.clip()
        .child(Stack::new(title_layers).width(Parent).height(Parent))
}

fn window_title_offset(top: f32, free_height: f32, rail_center: f32, width: f32) -> f32 {
    // Center the rendered label on the rail and move it only when it hits either end.
    (rail_center - top - width * 0.5).clamp(0.0, (free_height - width).max(0.0))
}

fn window_title_text(title: &str, width: f32, color: Color) -> Text {
    let style = |text: String| {
        Text::new(text)
            .font(UI_FONT)
            .size(17.0)
            .tight()
            .color(color)
    };
    let title = title.trim();
    let fits = |text: &Text| matches!(text.width(), amane::Size::Fixed(size) if size <= width);
    let mut boundaries: Vec<_> = title
        .char_indices()
        .take(WINDOW_TITLE_MAX_CHARS + 1)
        .map(|(index, _)| index)
        .collect();
    if boundaries.len() <= WINDOW_TITLE_MAX_CHARS {
        let text = style(title.to_owned());
        if fits(&text) {
            return text;
        }
    }

    // Measure prefixes in the actual font so proportional text stays centered.
    // Count the ellipsis toward the character limit.
    boundaries.truncate(WINDOW_TITLE_MAX_CHARS);
    let end = boundaries.partition_point(|&index| fits(&style(format!("{}…", &title[..index]))));
    let prefix_end = boundaries
        .get(end.saturating_sub(1))
        .copied()
        .unwrap_or_default();
    style(format!("{}…", &title[..prefix_end]))
}

// --------------------------------------------------
// ICON BUTTON
// --------------------------------------------------

fn battery_indicator(
    percent: u8,
    charging: bool,
    battery_plugged_in: bool,
    theme: ThemeColors,
) -> Rectangle {
    let icon = if !charging && percent >= 95 && !battery_plugged_in {
        material::icon::BATTERY_VERTICAL_FULL
    } else if !charging && percent >= 95 && battery_plugged_in {
        material::icon::BATTERY_FRAME_BOLT
    } else if !charging && percent <= 10 {
        material::icon::BATTERY_FRAME_ALERT
    } else if percent <= 10 {
        material::icon::BATTERY_FRAME_1
    } else if percent <= 25 {
        material::icon::BATTERY_FRAME_2
    } else if percent <= 40 {
        material::icon::BATTERY_FRAME_3
    } else if percent <= 55 {
        material::icon::BATTERY_FRAME_4
    } else if percent <= 70 {
        material::icon::BATTERY_FRAME_5
    } else {
        material::icon::BATTERY_FRAME_6
    };
    rail_icons::button(RailIconSlot::Battery, icon, charging, theme.accent)
}

fn rail_lock_indicators(locks: [LockIndicator; 2], clock_top: f32, theme: ThemeColors) -> Stack {
    let icons = locks
        .into_iter()
        .filter(|lock| lock.opacity > 0.0)
        .map(|lock| {
            let glyph = match lock.key {
                KeyLock::Caps => material::icon::CAPS_LOCK,
                KeyLock::Num => material::icon::NUM_LOCK,
            };
            Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(LOCK_ICON_SIZE)
                    .opacity(lock.opacity)
                    .translate(
                        0.0,
                        clock_top - lock.center_above_clock - LOCK_ICON_SIZE * 0.5,
                    )
                    .align_child(Center, Center)
                    .child(material::icon(glyph, LOCK_ICON_SIZE, theme.accent)),
            ) as Box<dyn Widget>
        })
        .collect();
    Stack::new(icons).width(Parent).height(Parent)
}

fn rail_clock(theme: ThemeColors) -> Rectangle {
    let clock = RailClock::snapshot();
    Rectangle::new()
        .width(material::component::ICON_BUTTON + material_space::SM)
        .height(BOTTOM_CLOCK_HEIGHT)
        .fill(Color::TRANSPARENT)
        .align_child(Center, Center)
        .child(
            Column::new(vec![
                Box::new(
                    Text::new(clock.day_month)
                        .font(UI_FONT)
                        .size(material::type_size::LABEL_MEDIUM + BOTTOM_CLOCK_FONT_INCREMENT)
                        .color(theme.text),
                ),
                Box::new(Rectangle::new().width(24.0).height(1.0).fill(theme.divider)),
                Box::new(
                    Text::new(clock.time)
                        .font(UI_FONT)
                        .size(material::type_size::BODY_MEDIUM + BOTTOM_CLOCK_FONT_INCREMENT)
                        .color(theme.text),
                ),
            ])
            .width(Parent)
            .height(Parent)
            .gap(material_space::SM)
            .align(Center)
            .justify(Center),
        )
}

// --------------------------------------------------
// LIGHT / DARK
// --------------------------------------------------

fn theme_button(theme: ThemeColors) -> Rectangle {
    let icon = match theme.mode {
        ThemeMode::Dark => material::icon::DARK_MODE,
        ThemeMode::Light => material::icon::LIGHT_MODE,
    };

    rail_icons::button(RailIconSlot::Theme, icon, false, theme.accent)
        .cursor(Pointer)
        .on_click(|_| {
            Theme::toggle();
        })
}

// --------------------------------------------------
// SESSION
// --------------------------------------------------

fn status_button(
    slot: RailIconSlot,
    icon: &'static str,
    theme: ThemeColors,
    section: StatusSection,
) -> Rectangle {
    status_trigger(section, rail_icons::button(slot, icon, false, theme.accent))
}

#[cfg(test)]
#[test]
fn shell_frame_shader_resolves_to_the_repository_asset() {
    let path = shell_frame_shader();
    assert!(path.is_absolute());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        include_str!("../shaders/shell-frame.frag")
    );
}

#[cfg(test)]
mod rail_title_tests {
    use super::window_title_offset;

    #[test]
    fn title_prefers_the_rail_center_in_an_asymmetric_gap() {
        assert_eq!(window_title_offset(120.0, 620.0, 500.0, 180.0), 290.0);
        assert_eq!(window_title_offset(200.0, 560.0, 500.0, 180.0), 210.0);
    }

    #[test]
    fn title_only_moves_far_enough_to_clear_the_nearest_end() {
        assert_eq!(window_title_offset(430.0, 380.0, 500.0, 180.0), 0.0);
        assert_eq!(window_title_offset(80.0, 500.0, 500.0, 200.0), 300.0);
    }
}
