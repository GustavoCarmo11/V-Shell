pub(crate) mod desktop;

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

use amane::{
    Animation, Blend, Center, Color, Column, Easing, Full, Image, Key, Layer, LayerWindow, Lock,
    Monitor, Parent, Rectangle, Row, Service, Stack, Start, Text, TextInput, Weight, Widget, Zone,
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
const EXIT_DURATION: Duration = motion::SPATIAL_DEFAULT;
const EXIT_DIM_END: f32 = 0.85;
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

impl Presentation {
    fn new() -> Self {
        let mut entrance = Animation::new(0.0)
            .duration(motion::SPATIAL_DEFAULT + motion::EFFECTS_SHORT)
            .easing(Easing::InOut);
        entrance.to(1.0);
        Self {
            wallpaper: WallpaperService::applied_display_path(),
            portrait: image_preview::profile_photo_path(),
            entrance,
            scrim: Animation::new(1.0)
                .duration(motion::EFFECTS_DEFAULT)
                .easing(Easing::InOut),
            exit_origin: None,
            has_input: false,
            field_emphasis: Animation::new(0.0)
                .duration(motion::SPATIAL_FAST)
                .easing(Easing::Out),
            verification: Animation::new(0.0).duration(motion::EFFECTS_FAST),
        }
    }

    fn transition(&mut self, capture_pending: bool, exit_progress: Option<f32>) -> (f32, f32) {
        let Some(progress) = exit_progress else {
            self.exit_origin = None;
            if !capture_pending {
                self.scrim.to(0.0);
            }
            return (self.entrance.value(), self.scrim.value());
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

fn exit_transition(content: f32, scrim: f32, progress: f32) -> (f32, f32) {
    let ease = |time: f32| time * time * (3.0 - 2.0 * time);
    let dim = ease((progress / EXIT_DIM_END).min(1.0));
    (
        content * (1.0 - ease(progress)),
        f32::blend(scrim, 1.0, dim),
    )
}

#[cfg(test)]
#[test]
fn exit_darkens_from_the_current_frame_before_releasing_the_lock() {
    assert_eq!(exit_transition(0.6, 0.2, 0.0), (0.6, 0.2));
    let (content, scrim) = exit_transition(1.0, 0.0, EXIT_DIM_END / 2.0);
    assert!(content > 0.0 && content < 1.0);
    assert_eq!(scrim, 0.5);
    assert_eq!(exit_transition(1.0, 0.0, EXIT_DIM_END).1, 1.0);
    assert_eq!(exit_transition(1.0, 0.0, 1.0), (0.0, 1.0));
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
                .duration(motion::EFFECTS_MEDIUM)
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
    let (wallpaper, portrait, (visibility, dim), field_emphasis, verification) = PRESENTATION
        .with_borrow_mut(|presentation| {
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

    let width = (monitor.width as f32 - 2.0 * space::LG).clamp(0.0, FIELD_WIDTH);
    let scale = (monitor.height as f32 / 900.0).clamp(0.45, 1.0);
    let portrait_size = (PORTRAIT_SIZE * scale).min(width);
    let content = Column::new(vec![
        Box::new(clock_display(&clock, width, scale, theme)),
        Box::new(portrait_view(portrait, portrait_size, theme)),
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

    layers.push(Box::new(
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .align_child(Center, Center)
            .child(
                Rectangle::new()
                    .width(width)
                    .height(Widget::height(&content))
                    .opacity(visibility)
                    .translate(0.0, ENTRANCE_LIFT * (1.0 - visibility))
                    .child(content),
            ),
    ));
    if dim > 0.0 {
        layers.push(Box::new(dimming_layer(dim)));
    }

    LayerWindow::new().width(Full).height(Full).child(
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .fill(theme.bar_surface)
            .child(Stack::new(layers).width(Parent).height(Parent)),
    )
}

fn clock_display(clock: &RailClock, width: f32, scale: f32, theme: ThemeColors) -> Row {
    let (hours, minutes) = clock.time.split_once(':').unwrap_or(("--", "--"));
    let hours_size = (type_size::DISPLAY_LARGE * 1.75 * scale).min(width / 3.5);
    let minutes_size = hours_size * 0.58;

    Row::new(vec![
        Box::new(
            Text::new(hours)
                .size(hours_size)
                .weight(Weight::SemiBold)
                .color(theme.accent),
        ),
        Box::new(
            Rectangle::new()
                .width(1.0)
                .height(hours_size * 0.60)
                .fill(theme.divider),
        ),
        Box::new(
            Column::new(vec![
                Box::new(
                    Text::new(minutes)
                        .size(minutes_size)
                        .weight(Weight::Medium)
                        .color(theme.text),
                ),
                Box::new(
                    Text::new(&clock.day_month)
                        .size(type_size::LABEL_LARGE)
                        .color(theme.text),
                ),
            ])
            .align(Start),
        ),
    ])
    .gap(space::MD)
    .align(Center)
}

fn portrait_view(portrait: Option<PathBuf>, size: f32, theme: ThemeColors) -> Rectangle {
    let tile = Rectangle::new().width(size).height(size);
    if let Some(path) = portrait {
        tile.radius(shape::FULL)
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
