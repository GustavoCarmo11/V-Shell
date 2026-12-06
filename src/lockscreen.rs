pub(crate) mod desktop;
mod transition;

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Instant;

use amane::{
    Animation, Blend, Center, Color, Column, Easing, Full, Image, Key, LayerWindow, Lock, Monitor,
    Parent, Rectangle, Row, Service, Size, Stack, Start, Text, TextInput, Weight, Widget,
};

use crate::image_preview;
use crate::material::{component, icon, motion, shape, space, type_size};
use crate::motion::{Motion, PanelId};
use crate::rail_clock::RailClock;
use crate::theme::{SurfaceLayer, Theme, ThemeColors};
use crate::wallpaper::WallpaperService;

const PASSWORD_FIELD: &str = "v-shell-lock-password";
const FIELD_HEIGHT: f32 = 56.0;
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
    field_error: Animation<f32>,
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
                .duration(motion::EFFECTS_FAST)
                .easing(Easing::Out),
            field_error: Animation::new(0.0)
                .duration(motion::EFFECTS_FAST)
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
    let (wallpaper, portrait, frame, field) = PRESENTATION.with_borrow_mut(|presentation| {
        let presentation = presentation.get_or_insert_with(Presentation::new);
        presentation
            .field_emphasis
            .to(if presentation.has_input || checking {
                1.0
            } else {
                0.0
            });
        let show_error = failed && !checking;
        presentation
            .field_error
            .to(if show_error { 1.0 } else { 0.0 });
        presentation
            .verification
            .to(if checking { 1.0 } else { 0.0 });
        (
            presentation.wallpaper.clone(),
            presentation.portrait.clone(),
            presentation.frame(capture_pending, exit_progress),
            FieldState {
                checking,
                show_error,
                emphasis: presentation.field_emphasis.value(),
                error: presentation.field_error.value(),
                verification: presentation.verification.value(),
            },
        )
    });

    let background = backdrop_view(backdrop_image(desktop_image, wallpaper), frame.backdrop);

    let layout = LockLayout::new(monitor.width as f32, monitor.height as f32);
    let width = layout.width;
    let content = layout.content(&clock, portrait, field, theme);

    let scale = (monitor.height as f32 / 900.0).clamp(0.45, 1.0);
    let glyph_size = type_size::HEADLINE_MEDIUM * 4.0 * scale;
    let emblem_size = glyph_size + space::LG * 2.0;
    let content_height = fixed_height(&content);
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
        .fill(Color::blend(
            theme.surface(SurfaceLayer::LockField),
            theme.surface(SurfaceLayer::LockPanel),
            frame.expansion.clamp(0.0, 1.0),
        ))
        .border(frame.form_opacity, theme.divider)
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

struct LockLayout {
    width: f32,
    clock_width: f32,
    account_width: f32,
    portrait_size: f32,
    scale: f32,
    horizontal: bool,
}

impl LockLayout {
    fn new(monitor_width: f32, monitor_height: f32) -> Self {
        // Leave room for the panel padding and a margin outside it.
        let available = (monitor_width - 2.0 * (space::XL + space::LG)).max(0.0);
        let horizontal = available >= 624.0;
        let reference_height = if horizontal { 640.0 } else { 720.0 };
        let scale = (monitor_height / reference_height).clamp(0.3, 1.0);
        let (width, clock_width, account_width) = if horizontal {
            let width = available.min(720.0);
            let account_width = (width * 0.43).round();
            (width, width - account_width - space::XL, account_width)
        } else {
            let width = available.min(392.0);
            (width, width, width.min(320.0))
        };

        Self {
            width,
            clock_width,
            account_width,
            portrait_size: (144.0 * scale).min(account_width),
            scale,
            horizontal,
        }
    }

    fn content(
        &self,
        clock: &RailClock,
        portrait: Option<PathBuf>,
        field: FieldState,
        theme: ThemeColors,
    ) -> Rectangle {
        let gap = if self.horizontal {
            space::LG
        } else {
            (space::LG * self.scale).max(space::SM)
        };
        let account = Column::new(vec![
            Box::new(profile_view(
                portrait,
                self.portrait_size,
                self.account_width,
                theme,
            )),
            Box::new(password_form(self.account_width, theme, field)),
        ])
        .width(self.account_width)
        .gap(gap)
        .align(Center);
        let account_height = fixed_height(&account);
        let clock = clock_display(clock, self, account_height, theme);
        let clock_height = fixed_height(&clock);
        if self.horizontal {
            Rectangle::new()
                .width(self.width)
                .height(clock_height.max(account_height))
                .child(
                    Row::new(vec![Box::new(clock), Box::new(account)])
                        .gap(space::XL)
                        .align(Center),
                )
        } else {
            Rectangle::new()
                .width(self.width)
                .height(clock_height + gap + account_height)
                .child(
                    Column::new(vec![Box::new(clock), Box::new(account)])
                        .width(self.width)
                        .gap(gap)
                        .align(Center),
                )
        }
    }
}

fn fixed_height(widget: &impl Widget) -> f32 {
    match widget.height() {
        Size::Fixed(height) => height,
        Size::Parent => 0.0,
    }
}

fn clock_display(
    clock: &RailClock,
    layout: &LockLayout,
    account_height: f32,
    theme: ThemeColors,
) -> Rectangle {
    let inset = if layout.horizontal {
        space::XL
    } else {
        (space::MD * layout.scale).max(space::SM)
    };
    let max_digits = if layout.horizontal { 96.0 } else { 64.0 };
    let digits = (max_digits * layout.scale).min((layout.clock_width - 2.0 * inset).max(0.0) / 3.0);
    let content = Column::new(vec![
        Box::new(
            Text::new(&clock.time)
                .font(crate::material::FONT_BODY)
                .size(digits)
                .weight(Weight::SemiBold)
                .color(theme.active_text),
        ),
        Box::new(
            Text::new(clock.day_month.to_lowercase())
                .font(crate::material::FONT_BODY)
                .size(type_size::TITLE_MEDIUM)
                .color(theme.active_text),
        ),
    ])
    .align(Start);
    let min_height = fixed_height(&content) + 2.0 * inset;
    let (height, inner_radius) = if layout.horizontal {
        (account_height.max(min_height), shape::LARGE)
    } else {
        (min_height, shape::EXTRA_LARGE)
    };

    Rectangle::new()
        .width(layout.clock_width)
        .height(height)
        .radius_top_left(shape::EXTRA_LARGE)
        .radius_bottom_left(shape::EXTRA_LARGE)
        .radius_top_right(inner_radius)
        .radius_bottom_right(inner_radius)
        .fill(theme.active_surface)
        .padding(inset)
        .align_child(Center, Center)
        .child(content)
}

fn fit_line(text: Text, width: f32) -> Text {
    if matches!(text.width(), Size::Fixed(measured) if measured > width) {
        text.elide()
    } else {
        text
    }
}

fn profile_view(portrait: Option<PathBuf>, size: f32, width: f32, theme: ThemeColors) -> Column {
    static ACCOUNT_NAME: LazyLock<String> = LazyLock::new(|| {
        std::env::var("USER")
            .ok()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "Usuário".to_owned())
    });
    let name = Text::new(ACCOUNT_NAME.as_str())
        .font(crate::material::FONT_BODY)
        .size(type_size::TITLE_LARGE)
        .weight(Weight::Medium)
        .color(theme.text);
    Column::new(vec![
        Box::new(portrait_view(portrait, size, theme)),
        Box::new(fit_line(name, width)),
    ])
    .width(width)
    .gap(space::SM)
    .align(Center)
}

fn portrait_view(portrait: Option<PathBuf>, size: f32, theme: ThemeColors) -> Rectangle {
    let tile = Rectangle::new()
        .width(size)
        .height(size)
        .radius_top_left(shape::EXTRA_LARGE)
        .radius_top_right(shape::LARGE)
        .radius_bottom_left(shape::LARGE)
        .radius_bottom_right(shape::EXTRA_LARGE);
    if let Some(path) = portrait {
        tile.fill(image_preview::thumbnail(Image::cover(path), size, size))
    } else {
        tile.fill(theme.secondary_container)
            .align_child(Center, Center)
            .child(crate::material::icon(
                icon::PERSON,
                size * 0.36,
                theme.on_secondary_container,
            ))
    }
}

#[derive(Clone, Copy)]
struct FieldState {
    checking: bool,
    show_error: bool,
    emphasis: f32,
    error: f32,
    verification: f32,
}

fn password_form(width: f32, theme: ThemeColors, state: FieldState) -> Column {
    let input = TextInput::new(PASSWORD_FIELD)
        .width(Parent)
        .size(type_size::BODY_LARGE)
        .color(theme.text)
        .password()
        .animated(theme.accent, motion::EFFECTS_SHORT)
        .focused()
        .on_key(move |key| {
            if key == Key::Escape {
                TextInput::set_text(PASSWORD_FIELD, "");
                set_has_input(false);
                return true;
            }
            state.checking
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
        .opacity(1.0 - state.verification)
        .child(crate::material::icon(
            icon::LOCK,
            component::ICON_COMPACT,
            theme.accent,
        ));
    let mut icon_layers: Vec<Box<dyn Widget>> = vec![Box::new(icon)];
    if state.verification > 0.0 {
        icon_layers.push(Box::new(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .align_child(Center, Center)
                .opacity(state.verification)
                .child(crate::material_shapes::compact_loading_indicator(
                    theme.accent,
                )),
        ));
    }

    let outline = Color::blend(theme.outline, theme.accent, 0.4 + 0.6 * state.emphasis);
    let field = Rectangle::new()
        .width(width)
        .height(FIELD_HEIGHT)
        .radius(shape::LARGE)
        .border(2.0, Color::blend(outline, theme.error, state.error))
        .fill(theme.surface(SurfaceLayer::LockField))
        .padding(space::MD)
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

    let message = if state.checking {
        Some(("Verificando senha…", theme.text, state.verification))
    } else if state.show_error {
        Some((
            "Falha na autenticação. Tente novamente.",
            theme.error,
            state.error,
        ))
    } else {
        None
    };
    let status = Rectangle::new()
        .width(Parent)
        .height(component::ICON)
        .align_child(Start, Center);
    let status = if let Some((message, color, opacity)) = message {
        status.opacity(opacity).child(fit_line(
            Text::new(message).size(type_size::BODY_SMALL).color(color),
            width,
        ))
    } else {
        status
    };
    let label = Text::new("Senha")
        .size(type_size::LABEL_LARGE)
        .weight(Weight::Medium)
        .color(Color::blend(theme.text, theme.error, state.error));
    Column::new(vec![Box::new(label), Box::new(field), Box::new(status)])
        .width(width)
        .gap(space::XS)
        .align(Start)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDLE_FIELD: FieldState = FieldState {
        checking: false,
        show_error: false,
        emphasis: 0.0,
        error: 0.0,
        verification: 0.0,
    };

    #[test]
    fn lock_layout_fits_desktop_and_compact_displays() {
        let clock = RailClock {
            day_month: "05 DEZ".to_owned(),
            time: "23:59".to_owned(),
        };
        let theme = Theme::snapshot();
        for (width, height, horizontal) in [
            (1920.0, 1080.0, true),
            (480.0, 360.0, false),
            (360.0, 320.0, false),
        ] {
            let layout = LockLayout::new(width, height);
            assert_eq!(layout.horizontal, horizontal);
            let content = layout.content(&clock, None, IDLE_FIELD, theme);
            assert!(layout.width + 2.0 * (space::XL + space::LG) <= width);
            let panel_height = fixed_height(&content) + 2.0 * space::LG;
            assert!(
                panel_height <= height,
                "the panel is {panel_height}px tall on a {width}x{height} display"
            );
            if horizontal {
                assert_eq!(
                    layout.clock_width + space::XL + layout.account_width,
                    layout.width
                );
            }
        }
    }

    #[test]
    fn verification_and_error_keep_the_password_form_in_place() {
        let checking = FieldState {
            checking: true,
            emphasis: 1.0,
            verification: 1.0,
            ..IDLE_FIELD
        };
        let failed = FieldState {
            show_error: true,
            error: 1.0,
            ..IDLE_FIELD
        };
        let theme = Theme::snapshot();
        let height = fixed_height(&password_form(285.0, theme, IDLE_FIELD));
        assert_eq!(fixed_height(&password_form(285.0, theme, checking)), height);
        assert_eq!(fixed_height(&password_form(285.0, theme, failed)), height);
    }
}
