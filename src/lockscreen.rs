pub(crate) mod desktop;

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Duration;

use amane::{
    Animation, Blend, Center, Color, Column, Easing, End, Full, Gradient, Image, Key, Layer,
    LayerWindow, Lock, Monitor, Parent, Rectangle, Row, Service, Stack, Text, TextInput, Weight,
    Widget, Zone,
};

use crate::image_preview;
use crate::material::{component, icon, motion, shape, space, type_size};
use crate::motion::{Motion, PanelId};
use crate::rail_clock::RailClock;
use crate::theme::{SurfaceLayer, Theme, ThemeColors};
use crate::wallpaper::WallpaperService;

const PASSWORD_FIELD: &str = "v-shell-lock-password";
const FIELD_WIDTH: f32 = 416.0;
const FIELD_IDLE_WIDTH: f32 = 368.0;
const FIELD_HEIGHT: f32 = 64.0;
const PORTRAIT_SIZE: f32 = 216.0;
const ENTRANCE_LIFT: f32 = space::XL + space::LG;
const EXIT_DURATION: Duration = Duration::from_millis(520);
const DESKTOP_REVEAL_DURATION: Duration = Duration::from_millis(400);
const EXIT_CONTENT_END: f32 = 0.65;
const EXIT_DIM_END: f32 = 0.94;
const EXIT_DIM_FEATHER: f32 = 0.24;
const WALLPAPER_BLUR: u32 = 12;

thread_local! {
    static PRESENTATION: RefCell<Option<Presentation>> = const { RefCell::new(None) };
    static DESKTOP_SCRIM: RefCell<DesktopScrim> = const { RefCell::new(DesktopScrim::Hidden) };
}

struct Presentation {
    wallpaper: Option<PathBuf>,
    portrait: Option<PathBuf>,
    entrance: Animation<f32>,
    scrim: Animation<f32>,
    exit_origin: Option<(f32, f32)>,
    has_input: bool,
    field_emphasis: Animation<f32>,
    verification: Animation<f32>,
}

struct LockFrame {
    visibility: f32,
    entry_dim: f32,
    closing: f32,
}

impl Presentation {
    fn new() -> Self {
        Self {
            wallpaper: WallpaperService::applied_display_path(),
            portrait: image_preview::profile_photo_path(),
            entrance: Animation::new(0.0)
                .duration(motion::SPATIAL_DEFAULT + motion::EFFECTS_SHORT)
                .easing(Easing::InOut),
            scrim: Animation::new(1.0)
                .duration(motion::EFFECTS_FAST)
                .easing(Easing::InOut),
            exit_origin: None,
            has_input: false,
            field_emphasis: Animation::new(0.0)
                .duration(motion::SPATIAL_FAST)
                .easing(Easing::Out),
            verification: Animation::new(0.0).duration(motion::EFFECTS_FAST),
        }
    }

    fn transition(&mut self, capture_pending: bool, exit_progress: Option<f32>) -> LockFrame {
        let Some(progress) = exit_progress else {
            self.exit_origin = None;
            if !capture_pending {
                self.scrim.to(0.0);
                self.entrance.to(1.0);
            }
            return LockFrame {
                visibility: self.entrance.value(),
                entry_dim: self.scrim.value(),
                closing: 0.0,
            };
        };

        let (content, scrim) = *self
            .exit_origin
            .get_or_insert_with(|| (self.entrance.value(), self.scrim.value()));
        if progress < 1.0 {
            amane::request_frame();
        }
        exit_transition(content, scrim, progress)
    }
}

fn exit_transition(content: f32, dim: f32, progress: f32) -> LockFrame {
    let ease =
        |time: f32| (time * time * time * (time * (6.0 * time - 15.0) + 10.0)).clamp(0.0, 1.0);
    LockFrame {
        visibility: content * (1.0 - ease((progress / EXIT_CONTENT_END).min(1.0))),
        entry_dim: dim,
        closing: ease((progress / EXIT_DIM_END).min(1.0)),
    }
}

#[cfg(test)]
#[test]
fn exit_darkens_from_the_current_frame_before_releasing_the_lock() {
    let start = exit_transition(0.6, 0.2, 0.0);
    assert_eq!(start.visibility, 0.6);
    assert_eq!(start.entry_dim, 0.2);
    assert_eq!(start.closing, 0.0);

    let middle = exit_transition(1.0, 0.0, EXIT_DIM_END / 2.0);
    assert!(middle.visibility > 0.0 && middle.visibility < 1.0);
    assert_eq!(middle.closing, 0.5);
    assert_eq!(exit_transition(1.0, 0.0, EXIT_CONTENT_END).visibility, 0.0);
    assert_eq!(exit_transition(1.0, 0.0, EXIT_DIM_END).closing, 1.0);
}

enum DesktopScrim {
    Hidden,
    Covered,
    Revealing(Animation<f32>),
}

impl DesktopScrim {
    fn opacity(&mut self, locked: bool, authenticated: bool) -> f32 {
        if !authenticated {
            *self = Self::Hidden;
            return 0.0;
        }
        if locked {
            *self = Self::Covered;
            return 1.0;
        }
        if matches!(self, Self::Covered) {
            let mut reveal = Animation::new(1.0)
                .duration(DESKTOP_REVEAL_DURATION)
                .easing(Easing::InOut);
            reveal.to(0.0);
            *self = Self::Revealing(reveal);
        }
        match self {
            Self::Revealing(reveal) => reveal.value(),
            _ => 0.0,
        }
    }
}

#[cfg(test)]
#[test]
fn desktop_scrim_reveals_only_after_an_authenticated_unlock() {
    let mut scrim = DesktopScrim::Hidden;
    assert_eq!(scrim.opacity(true, false), 0.0);
    assert_eq!(scrim.opacity(false, false), 0.0);
    assert_eq!(scrim.opacity(true, true), 1.0);
    assert!(matches!(scrim, DesktopScrim::Covered));
    scrim.opacity(false, true);
    assert!(matches!(scrim, DesktopScrim::Revealing(_)));
    assert_eq!(scrim.opacity(true, false), 0.0);
    assert!(matches!(scrim, DesktopScrim::Hidden));
}

pub fn desktop_reveal(_monitor: &Monitor) -> LayerWindow {
    let (locked, authenticated) = {
        let lock = Lock::read();
        (lock.active(), lock.unlock_progress().is_some())
    };
    // Map this layer while PAM's exit transition still holds the session lock.
    // When Wayland removes the lock surface, the matching black layer is ready.
    let opacity = DESKTOP_SCRIM.with_borrow_mut(|scrim| scrim.opacity(locked, authenticated));

    LayerWindow::new()
        .width(Full)
        .height(Full)
        .space(Zone::Ignore)
        .layer(Layer::Overlay)
        .namespace("v-shell-lock-reveal")
        .click_through()
        .visible(opacity > 0.0)
        .child(dimming_layer(opacity))
}

fn dimming_layer(opacity: f32) -> Rectangle {
    Rectangle::new()
        .width(Parent)
        .height(Parent)
        .fill(Color::blend(Color::TRANSPARENT, Color::BLACK, opacity))
}

fn closing_stops(progress: f32) -> [(f32, Color); 4] {
    let opaque = (1.0 - progress) * (1.0 + EXIT_DIM_FEATHER);
    let clear = opaque - EXIT_DIM_FEATHER;
    [0.0, clear.clamp(0.0, 1.0), opaque.clamp(0.0, 1.0), 1.0].map(|radius| {
        let amount = ((radius - clear) / EXIT_DIM_FEATHER).clamp(0.0, 1.0);
        (
            radius,
            Color::blend(Color::TRANSPARENT, Color::BLACK, amount),
        )
    })
}

#[cfg(test)]
#[test]
fn closing_gradient_reaches_the_edges_before_the_center() {
    assert!(
        closing_stops(0.0)
            .iter()
            .all(|(_, color)| *color == Color::TRANSPARENT)
    );
    let middle = closing_stops(0.5);
    assert_eq!(middle[0].1, Color::TRANSPARENT);
    assert_eq!(middle[3].1, Color::BLACK);
    assert!(middle.windows(2).all(|stops| stops[0].0 <= stops[1].0));
    assert!(
        closing_stops(1.0)
            .iter()
            .all(|(_, color)| *color == Color::BLACK)
    );
}

fn set_has_input(has_input: bool) {
    PRESENTATION.with_borrow_mut(|presentation| {
        if let Some(presentation) = presentation.as_mut() {
            presentation.has_input = has_input;
        }
    });
}

pub fn start() {
    if !desktop::reserve() {
        return;
    }
    crate::launcher::LauncherState::close();
    crate::drawer::DrawerState::close();
    crate::status_popouts::clear_wifi_focus();
    Motion::close(PanelId::QuickSettings);
    Motion::close(PanelId::PowerMenu);
    TextInput::set_text(PASSWORD_FIELD, "");
    PRESENTATION.with_borrow_mut(|presentation| *presentation = None);
    DESKTOP_SCRIM.with_borrow_mut(|scrim| *scrim = DesktopScrim::Hidden);
    desktop::start();
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let theme = Theme::snapshot();
    let clock = RailClock::snapshot();
    let (checking, failed, exit_progress) = {
        let lock = Lock::read();
        let exit_progress = lock.unlock_progress();
        (
            lock.checking() || exit_progress.is_some(),
            lock.failed(),
            exit_progress,
        )
    };
    let (desktop_image, capture_pending) = desktop::snapshot(&monitor.name);
    let (wallpaper, portrait, frame, field_emphasis, verification) =
        PRESENTATION.with_borrow_mut(|presentation| {
            let presentation = presentation.get_or_insert_with(Presentation::new);
            presentation
                .field_emphasis
                .to(if presentation.has_input || checking {
                    1.0
                } else {
                    0.0
                });
            presentation
                .verification
                .to(if checking { 1.0 } else { 0.0 });
            (
                presentation.wallpaper.clone(),
                presentation.portrait.clone(),
                presentation.transition(capture_pending, exit_progress),
                presentation.field_emphasis.value(),
                presentation.verification.value(),
            )
        });

    let mut layers: Vec<Box<dyn Widget>> = Vec::new();
    if let Some(image) = desktop_image {
        layers.push(Box::new(
            Rectangle::new().width(Parent).height(Parent).fill(image),
        ));
    } else if let Some(path) = wallpaper {
        // Cache a small blurred copy so drawing the lock UI does not blur every frame.
        layers.push(Box::new(
            Rectangle::new().width(Parent).height(Parent).fill(
                Image::cover(path)
                    .thumbnail(480, 270)
                    .blurred(WALLPAPER_BLUR),
            ),
        ));
    }

    let (red, green, blue) = (
        theme.accent.red(),
        theme.accent.green(),
        theme.accent.blue(),
    );
    let glow = Color::rgba(red, green, blue, 41);
    let glow_edge = Color::rgba(red, green, blue, 0);
    layers.push(Box::new(
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .fill(Gradient::radial([
                (0.0, glow),
                (0.65, glow_edge),
                (1.0, glow_edge),
            ])),
    ));

    let width = (monitor.width as f32 - 2.0 * space::LG).clamp(0.0, FIELD_WIDTH);
    let scale = (monitor.height as f32 / 900.0).clamp(0.45, 1.0);
    let portrait_size = (PORTRAIT_SIZE * scale).min(width);
    let content = Column::new(vec![
        Box::new(clock_display(&clock, width, scale, theme)),
        Box::new(profile_view(portrait, portrait_size, verification, theme)),
        Box::new(password_form(
            width,
            theme,
            checking,
            failed,
            field_emphasis,
            verification,
        )),
    ])
    .width(width)
    .gap(space::XL)
    .align(Center);

    if frame.entry_dim > 0.0 {
        layers.push(Box::new(dimming_layer(frame.entry_dim)));
    }
    layers.push(Box::new(
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .align_child(Center, Center)
            .child(
                Rectangle::new()
                    .width(width)
                    .height(Widget::height(&content))
                    .opacity(frame.visibility)
                    .translate(0.0, ENTRANCE_LIFT * (1.0 - frame.visibility))
                    .child(content),
            ),
    ));
    if frame.closing >= 1.0 {
        layers.push(Box::new(dimming_layer(1.0)));
    } else if frame.closing > 0.0 {
        layers.push(Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .fill(Gradient::radial(closing_stops(frame.closing))),
        ));
    }
    LayerWindow::new().width(Full).height(Full).child(
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .fill(theme.bar_surface)
            .child(Stack::new(layers).width(Parent).height(Parent)),
    )
}

fn clock_display(clock: &RailClock, width: f32, scale: f32, theme: ThemeColors) -> Column {
    let (hours, minutes) = clock.time.split_once(':').unwrap_or(("--", "--"));
    let digits = (type_size::DISPLAY_LARGE * 1.5 * scale).min(width / 4.0);
    let tile_width = (digits * 1.5 + space::LG).min((width - space::XS).max(0.0) / 2.0);
    let tile = |value: &str, fill: Color, color: Color| {
        Rectangle::new()
            .width(tile_width)
            .height(digits + space::XL)
            .fill(fill)
            .align_child(Center, Center)
            .child(
                Text::new(value)
                    .size(digits)
                    .weight(Weight::SemiBold)
                    .color(color),
            )
    };
    let hours = tile(hours, theme.active_surface, theme.active_text)
        .radius_top_left(shape::EXTRA_LARGE)
        .radius_bottom_left(shape::EXTRA_LARGE)
        .radius_top_right(shape::MEDIUM)
        .radius_bottom_right(shape::MEDIUM);
    let minutes = tile(
        minutes,
        theme.secondary_container,
        theme.on_secondary_container,
    )
    .radius_top_left(shape::MEDIUM)
    .radius_bottom_left(shape::MEDIUM)
    .radius_top_right(shape::EXTRA_LARGE)
    .radius_bottom_right(shape::EXTRA_LARGE);

    let date = Rectangle::new()
        .width(width.min(128.0))
        .height(component::ICON + space::SM)
        .radius(shape::FULL)
        .fill(theme.secondary_container)
        .align_child(Center, Center)
        .child(
            Row::new(vec![
                Box::new(crate::material::icon(
                    icon::TODAY,
                    type_size::BODY_LARGE,
                    theme.on_secondary_container,
                )),
                Box::new(
                    Text::new(&clock.day_month)
                        .size(type_size::LABEL_LARGE)
                        .color(theme.on_secondary_container),
                ),
            ])
            .gap(space::SM)
            .align(Center),
        );

    Column::new(vec![
        Box::new(
            Row::new(vec![Box::new(hours), Box::new(minutes)])
                .gap(space::XS)
                .align(Center),
        ),
        Box::new(date),
    ])
    .gap(space::SM)
    .align(Center)
}

fn profile_view(
    portrait: Option<PathBuf>,
    size: f32,
    verification: f32,
    theme: ThemeColors,
) -> Column {
    static ACCOUNT_NAME: LazyLock<String> = LazyLock::new(|| {
        std::env::var("USER")
            .ok()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "Usuário".to_owned())
    });
    let badge_size = (component::ICON_LARGE + space::SM).min(size * 0.34);
    let badge_fill = Color::blend(theme.accent, theme.secondary_container, verification);
    let badge_color = Color::blend(theme.on_accent, theme.on_secondary_container, verification);
    let badge = Stack::new(vec![
        Box::new(crate::material_shapes::cookie_canvas(
            badge_size, 4, badge_fill,
        )),
        Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .align_child(Center, Center)
                .child(crate::material::icon(
                    icon::LOCK,
                    badge_size * 0.42,
                    badge_color,
                )),
        ),
    ])
    .width(badge_size)
    .height(badge_size);
    let portrait = Stack::new(vec![
        Box::new(portrait_view(portrait, size, theme)),
        Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .align_child(End, End)
                .child(badge),
        ),
    ])
    .width(size)
    .height(size);
    Column::new(vec![
        Box::new(portrait),
        Box::new(
            Text::new(ACCOUNT_NAME.as_str())
                .size(type_size::TITLE_LARGE)
                .weight(Weight::Medium)
                .color(theme.text),
        ),
    ])
    .gap(space::SM)
    .align(Center)
}

fn portrait_view(portrait: Option<PathBuf>, size: f32, theme: ThemeColors) -> Rectangle {
    let tile = Rectangle::new().width(size).height(size);
    if let Some(path) = portrait {
        tile.radius(shape::FULL)
            .border(2.0, theme.outline)
            .fill(image_preview::thumbnail(Image::cover(path), size, size))
    } else {
        tile.align_child(Center, Center)
            .child(crate::material::icon(icon::PERSON, size * 0.45, theme.text))
    }
}

fn password_form(
    width: f32,
    theme: ThemeColors,
    checking: bool,
    failed: bool,
    emphasis: f32,
    verification: f32,
) -> Column {
    let input = TextInput::new(PASSWORD_FIELD)
        .width(Parent)
        .size(type_size::BODY_LARGE)
        .color(theme.text)
        .placeholder("Senha")
        .password()
        .animated(theme.accent, motion::EFFECTS_SHORT)
        .focused()
        .on_key(move |key| {
            if key == Key::Escape {
                TextInput::set_text(PASSWORD_FIELD, "");
                set_has_input(false);
                return true;
            }
            checking
        })
        .on_change(|password| set_has_input(!password.is_empty()))
        .on_submit(|password| {
            set_has_input(false);
            if !password.is_empty() {
                Lock::unlock_with_transition(&password, EXIT_DURATION);
            }
        });

    let icon = Rectangle::new()
        .width(component::ICON)
        .height(component::ICON)
        .align_child(Center, Center)
        .opacity(1.0 - verification)
        .child(crate::material::icon(
            icon::LOCK,
            component::ICON_COMPACT,
            theme.accent,
        ));
    let mut icon_layers: Vec<Box<dyn Widget>> = vec![Box::new(icon)];
    if verification > 0.0 {
        icon_layers.push(Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .align_child(Center, Center)
                .opacity(verification)
                .child(crate::material_shapes::compact_loading_indicator(
                    theme.accent,
                )),
        ));
    }

    let field = Rectangle::new()
        .width(f32::blend(width.min(FIELD_IDLE_WIDTH), width, emphasis))
        .height(FIELD_HEIGHT)
        .radius(shape::FULL)
        .border(1.0, Color::blend(theme.divider, theme.accent, emphasis))
        .fill(theme.surface(SurfaceLayer::LockField))
        .padding(space::LG)
        .align_child(Center, Center)
        .child(
            Row::new(vec![
                Box::new(
                    Stack::new(icon_layers)
                        .width(component::ICON)
                        .height(component::ICON),
                ),
                Box::new(input),
            ])
            .width(Parent)
            .gap(space::MD)
            .align(Center),
        );

    let message = if checking {
        Some("Verificando senha…")
    } else if failed {
        Some("Falha na autenticação. Tente novamente.")
    } else {
        None
    };
    let status = Rectangle::new()
        .width(Parent)
        .height(component::ICON)
        .align_child(Center, Center);
    let status = if let Some(message) = message {
        status.child(
            Text::new(message)
                .size(type_size::BODY_SMALL)
                .color(theme.text)
                .elide(),
        )
    } else {
        status
    };
    Column::new(vec![Box::new(field), Box::new(status)])
        .width(width)
        .gap(space::SM)
        .align(Center)
}
