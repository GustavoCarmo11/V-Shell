pub(crate) mod desktop;
mod transition;

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Instant;

use amane::{
    Animation, Blend, Center, Color, Column, Easing, End, Full, Image, Key, LayerWindow, Lock,
    Monitor, Parent, Rectangle, Row, Service, Stack, Text, TextInput, Weight, Widget,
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
const WALLPAPER_BLUR: u32 = 12;

thread_local! {
    static PRESENTATION: RefCell<Option<Presentation>> = const { RefCell::new(None) };
}

struct Presentation {
    wallpaper: Option<PathBuf>,
    portrait: Option<PathBuf>,
    opened_at: Instant,
    backdrop_at: Option<Instant>,
    exit_origin: Option<transition::Frame>,
    has_input: bool,
    field_emphasis: Animation<f32>,
    verification: Animation<f32>,
}

impl Presentation {
    fn new() -> Self {
        Self {
            wallpaper: WallpaperService::applied_display_path(),
            portrait: image_preview::profile_photo_path(),
            opened_at: Instant::now(),
            backdrop_at: None,
            exit_origin: None,
            has_input: false,
            field_emphasis: Animation::new(0.0)
                .duration(motion::SPATIAL_FAST)
                .easing(Easing::Out),
            verification: Animation::new(0.0).duration(motion::EFFECTS_FAST),
        }
    }

    fn frame(&mut self, capture_pending: bool, exit_progress: Option<f32>) -> transition::Frame {
        if !capture_pending {
            self.backdrop_at.get_or_insert_with(Instant::now);
        }
        let elapsed = self.opened_at.elapsed();
        let backdrop = self.backdrop_at.map(|started| started.elapsed());
        let opening = transition::opening(elapsed, backdrop);
        if let Some(progress) = exit_progress {
            if progress < 1.0 {
                amane::request_frame();
            }
            return transition::closing(*self.exit_origin.get_or_insert(opening), progress);
        }
        self.exit_origin = None;
        if transition::opening_active(elapsed, backdrop) {
            amane::request_frame();
        }
        opening
    }
}

fn backdrop_image(desktop: Option<Image>, wallpaper: Option<PathBuf>) -> Option<Image> {
    desktop.or_else(|| {
        wallpaper.map(|path| {
            Image::cover(path)
                .thumbnail(480, 270)
                .blurred(WALLPAPER_BLUR)
        })
    })
}

fn backdrop_view(image: Option<Image>, opacity: f32) -> Rectangle {
    let background = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .fill(Color::BLACK);
    if let Some(image) = image {
        background.child(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .fill(image)
                .opacity(opacity),
        )
    } else {
        background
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
    desktop::start();
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    WallpaperService::pause_video();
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
                presentation.frame(capture_pending, exit_progress),
                presentation.field_emphasis.value(),
                presentation.verification.value(),
            )
        });

    let background = backdrop_view(backdrop_image(desktop_image, wallpaper), frame.backdrop);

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

    let glyph_size = type_size::HEADLINE_MEDIUM * 4.0 * scale;
    let emblem_size = glyph_size + space::LG * 2.0;
    let content_height = match Widget::height(&content) {
        amane::Size::Fixed(height) => height,
        amane::Size::Parent => 0.0,
    };
    let panel_width = f32::blend(emblem_size, width + 2.0 * space::XL, frame.expansion);
    let panel_height = f32::blend(
        emblem_size,
        content_height + 2.0 * space::LG,
        frame.expansion,
    );
    let emblem = Rectangle::new()
        .width(emblem_size)
        .height(emblem_size)
        .align_child(Center, Center)
        .rotate(frame.icon_rotation.rem_euclid(360.0))
        .opacity(frame.icon_opacity)
        .child(crate::material::icon(icon::LOCK, glyph_size, theme.accent));
    let form = Rectangle::new()
        .width(width)
        .height(content_height)
        .scale(frame.form_scale)
        .opacity(frame.form_opacity)
        .child(content);
    let panel = Rectangle::new()
        .width(panel_width)
        .height(panel_height)
        .radius(f32::blend(
            emblem_size * 0.25,
            shape::EXTRA_LARGE * 1.5,
            frame.expansion,
        ))
        .fill(theme.surface(SurfaceLayer::LockField))
        .scale(frame.scale)
        .rotate(frame.rotation.rem_euclid(360.0))
        .opacity(frame.opacity)
        .child(
            Stack::new(vec![
                Box::new(
                    Rectangle::new()
                        .width(Parent)
                        .height(Parent)
                        .align_child(Center, Center)
                        .child(emblem),
                ),
                Box::new(
                    Rectangle::new()
                        .width(Parent)
                        .height(Parent)
                        .align_child(Center, Center)
                        .child(form),
                ),
            ])
            .width(Parent)
            .height(Parent),
        );
    let content_layer = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .align_child(Center, Center)
        .child(panel);
    LayerWindow::new().width(Full).height(Full).child(
        Stack::new(vec![Box::new(background), Box::new(content_layer)])
            .width(Parent)
            .height(Parent),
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
                Lock::unlock_with_transition(&password, transition::EXIT_DURATION);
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
