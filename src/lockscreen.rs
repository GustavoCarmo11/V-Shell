use std::cell::RefCell;
use std::path::PathBuf;

use amane::{
    Animation, Blend, Center, Color, Column, Easing, Full, Image, Key, LayerWindow, Lock, Monitor,
    Parent, Rectangle, Row, Service, Stack, Text, TextInput, Weight, Widget,
};

use crate::image_preview;
use crate::material::{component, icon, motion, shape, space, type_size};
use crate::motion::{Motion, PanelId};
use crate::rail_clock::RailClock;
use crate::theme::{SurfaceLayer, Theme, ThemeColors};
use crate::wallpaper::WallpaperService;

const PASSWORD_FIELD: &str = "v-shell-lock-password";
const FIELD_WIDTH: f32 = 360.0;
const FIELD_IDLE_WIDTH: f32 = 312.0;
const FIELD_HEIGHT: f32 = 56.0;
const PORTRAIT_SIZE: f32 = 88.0;
const WALLPAPER_BLUR: u32 = 12;

thread_local! {
    static PRESENTATION: RefCell<Option<Presentation>> = const { RefCell::new(None) };
}

struct Presentation {
    wallpaper: Option<PathBuf>,
    portrait: Option<PathBuf>,
    entrance: Animation<f32>,
    has_input: bool,
    field_emphasis: Animation<f32>,
    verification: Animation<f32>,
}

impl Presentation {
    fn new() -> Self {
        let mut entrance = Animation::new(0.0)
            .duration(motion::SPATIAL_DEFAULT)
            .easing(Easing::Out);
        entrance.to(1.0);
        Self {
            wallpaper: WallpaperService::applied_display_path(),
            portrait: image_preview::profile_photo_path(),
            entrance,
            has_input: false,
            field_emphasis: Animation::new(0.0)
                .duration(motion::SPATIAL_FAST)
                .easing(Easing::Out),
            verification: Animation::new(0.0).duration(motion::EFFECTS_FAST),
        }
    }
}

fn set_has_input(has_input: bool) {
    PRESENTATION.with_borrow_mut(|presentation| {
        if let Some(presentation) = presentation.as_mut() {
            presentation.has_input = has_input;
        }
    });
}

pub fn start() {
    crate::launcher::LauncherState::close();
    crate::drawer::DrawerState::close();
    crate::status_popouts::clear_wifi_focus();
    Motion::close(PanelId::QuickSettings);
    Motion::close(PanelId::PowerMenu);
    TextInput::set_text(PASSWORD_FIELD, "");
    PRESENTATION.with_borrow_mut(|presentation| *presentation = None);
    Lock::start();
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let theme = Theme::snapshot();
    let clock = RailClock::snapshot();
    let (checking, failed) = {
        let lock = Lock::read();
        (lock.checking(), lock.failed())
    };
    let (wallpaper, portrait, entrance, field_emphasis, verification) = PRESENTATION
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
                presentation.entrance.value(),
                presentation.field_emphasis.value(),
                presentation.verification.value(),
            )
        });

    let mut layers: Vec<Box<dyn Widget>> = Vec::new();
    if let Some(path) = wallpaper {
        // Cache a small blurred copy so drawing the lock UI does not blur every frame.
        layers.push(Box::new(
            Rectangle::new().width(Parent).height(Parent).fill(
                Image::cover(path)
                    .thumbnail(480, 270)
                    .blurred(WALLPAPER_BLUR),
            ),
        ));
        layers.push(Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .fill(theme.surface(SurfaceLayer::LockScrim)),
        ));
    }

    let width = (monitor.width as f32 - 2.0 * space::LG).clamp(0.0, FIELD_WIDTH);
    let scale = (monitor.height as f32 / 900.0).clamp(0.70, 1.0);
    let clock_size = (type_size::DISPLAY_LARGE * 1.65 * scale).min(width / 3.5);
    let date_time = Column::new(vec![
        Box::new(
            Text::new(clock.time)
                .size(clock_size)
                .weight(Weight::Medium)
                .color(theme.accent),
        ),
        Box::new(
            Text::new(clock.day_month)
                .size(type_size::BODY_LARGE)
                .color(theme.text),
        ),
    ])
    .align(Center)
    .gap(space::XS);
    let content = Column::new(vec![
        Box::new(date_time),
        Box::new(portrait_tile(portrait, PORTRAIT_SIZE * scale, theme)),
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
                    .opacity(entrance)
                    .translate(0.0, space::MD * (1.0 - entrance))
                    .child(content),
            ),
    ));

    LayerWindow::new().width(Full).height(Full).child(
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .fill(theme.bar_surface)
            .child(Stack::new(layers).width(Parent).height(Parent)),
    )
}

fn portrait_tile(portrait: Option<PathBuf>, size: f32, theme: ThemeColors) -> Rectangle {
    let initial = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .align_child(Center, Center)
        .child(crate::material::icon(
            icon::PERSON,
            component::ICON_LARGE,
            theme.on_secondary_container,
        ));
    let mut layers: Vec<Box<dyn Widget>> = vec![Box::new(initial)];
    if let Some(path) = portrait {
        layers.push(Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .fill(image_preview::thumbnail(Image::cover(path), size, size)),
        ));
    }

    Rectangle::new()
        .width(size + 2.0 * space::XS)
        .height(size + 2.0 * space::XS)
        .radius(shape::EXTRA_LARGE)
        .fill(theme.secondary_container)
        .align_child(Center, Center)
        .child(
            Rectangle::new()
                .width(size)
                .height(size)
                .radius(shape::FULL)
                .clip()
                .child(Stack::new(layers).width(Parent).height(Parent)),
        )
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
                Lock::unlock(&password);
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
        "Verificando senha…"
    } else if failed {
        "Falha na autenticação. Tente novamente."
    } else {
        "Enter para desbloquear"
    };
    let status = Rectangle::new()
        .width(Parent)
        .height(component::ICON)
        .align_child(Center, Center)
        .child(
            Text::new(message)
                .size(type_size::BODY_SMALL)
                .color(theme.text)
                .elide(),
        );
    Column::new(vec![Box::new(field), Box::new(status)])
        .width(width)
        .gap(space::SM)
        .align(Center)
}
