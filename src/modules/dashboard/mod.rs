mod dash;
mod media;
mod performance;
mod size_motion;
mod visualizer;
mod wallpapers;

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use amane::{
    Animation, Center, Color, Column, Easing, Key, Parent, Pointer, Rectangle, Row, Service, Stack,
    request_frame,
};

use crate::material::{
    self, icon as material_icon, shape as material_shape, space as material_space,
};
use crate::theme::{SurfaceLayer, ThemeColors};

pub use size_motion::{sample as dashboard_size_sample, set_target as set_dashboard_size_target};

fn card_surface(theme: ThemeColors) -> Color {
    theme.surface(SurfaceLayer::DashboardCard)
}

fn loading_state(message: &'static str, height: f32, theme: ThemeColors) -> Column {
    Column::new(vec![
        Box::new(crate::material_shapes::loading_indicator(theme.accent)),
        Box::new(
            amane::Text::new(message)
                .size(material::type_size::BODY_MEDIUM)
                .color(theme.muted),
        ),
    ])
    .width(Parent)
    .height(height)
    .align(Center)
    .justify(Center)
    .gap(material_space::MD)
}

// Material 3 Navigation Rail's standard indicator width.
const NAVIGATION_WIDTH: f32 = 56.0;
const NAVIGATION_ITEM_HEIGHT: f32 = 42.0;
const NAVIGATION_INDICATOR_HEIGHT: f32 = 32.0;
const NAVIGATION_ICON_SIZE: f32 = 24.0;
const NAVIGATION_GAP: f32 = material_space::SM;
const NAVIGATION_HEIGHT: f32 = DashboardTab::ALL.len() as f32 * NAVIGATION_ITEM_HEIGHT
    + (DashboardTab::ALL.len() - 1) as f32 * NAVIGATION_GAP;
const DIVIDER_WIDTH: f32 = 1.0;
const NAVIGATION_SLOT: f32 = NAVIGATION_WIDTH + DIVIDER_WIDTH + NAVIGATION_GAP * 2.0;
const PANEL_PADDING: f32 = material_space::LG;
const TAB_TRANSITION_DURATION: Duration = material::motion::SPATIAL_DEFAULT;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum DashboardTab {
    #[default]
    Dash,
    Media,
    Performance,
    Wallpapers,
}

#[derive(Default)]
struct DashboardTabState {
    selected: DashboardTab,
    previous: Option<DashboardTab>,
    direction: f32,
    transition: Option<Animation<f32>>,
    media_focus: Option<media::Control>,
    wallpaper_focus: wallpapers::Focus,
}

impl Service for DashboardTabState {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

impl DashboardTab {
    const ALL: [Self; 4] = [Self::Dash, Self::Media, Self::Performance, Self::Wallpapers];

    fn index(self) -> u8 {
        match self {
            Self::Dash => 0,
            Self::Media => 1,
            Self::Performance => 2,
            Self::Wallpapers => 3,
        }
    }

    fn view(self, theme: ThemeColors, focused: bool) -> Rectangle {
        match self {
            Self::Dash => dash::view(theme),
            Self::Media => {
                let focus = if focused {
                    DashboardTabState::read().media_focus
                } else {
                    None
                };
                media::view(theme, focus)
            }
            Self::Performance => performance::view(theme),
            Self::Wallpapers => {
                let focus = if focused {
                    DashboardTabState::read().wallpaper_focus
                } else {
                    wallpapers::Focus::Carousel
                };
                wallpapers::view(theme, focus)
            }
        }
    }
}

#[derive(Clone, Copy)]
struct TabTransition {
    previous: DashboardTab,
    progress: f32,
    direction: f32,
}

static MEDIA_TAB_VISITED: AtomicBool = AtomicBool::new(false);
static PERFORMANCE_TAB_VISITED: AtomicBool = AtomicBool::new(false);

/// Panel and page dimensions for the currently selected Dashboard section.
#[derive(Clone, Copy, Debug)]
pub struct DashboardDimensions {
    pub panel_width: f32,
    pub panel_height: f32,
}

fn selected_tab() -> DashboardTab {
    DashboardTabState::read().selected
}

pub fn dashboard_dimensions() -> DashboardDimensions {
    let (content_width, content_height) = match selected_tab() {
        DashboardTab::Dash => dash::content_size(),
        DashboardTab::Media => media::content_size(),
        DashboardTab::Performance => performance::content_size(),
        DashboardTab::Wallpapers => wallpapers::content_size(),
    };

    let panel_width = content_width + NAVIGATION_SLOT + PANEL_PADDING * 2.0;
    let panel_height = content_height.max(NAVIGATION_HEIGHT) + PANEL_PADDING * 2.0;

    DashboardDimensions {
        panel_width,
        panel_height,
    }
}

fn select_tab(tab: DashboardTab) {
    let mut state = DashboardTabState::write();
    let current = state.selected;
    if current == tab {
        return;
    }

    let mut transition = Animation::new(0.0)
        .duration(TAB_TRANSITION_DURATION)
        .easing(Easing::InOut);
    transition.to(1.0);

    state.previous = Some(current);
    state.direction = if tab.index() > current.index() {
        1.0
    } else {
        -1.0
    };
    state.transition = Some(transition);
    state.selected = tab;
    state.media_focus = None;
    state.wallpaper_focus = wallpapers::Focus::Carousel;
}

pub fn dashboard_key(key: Key) {
    if !matches!(
        key,
        Key::Tab | Key::Left | Key::Right | Key::Up | Key::Down | Key::Enter | Key::Space
    ) {
        return;
    }
    let tab = selected_tab();
    if key == Key::Tab {
        let next = (usize::from(tab.index()) + 1) % DashboardTab::ALL.len();
        select_tab(DashboardTab::ALL[next]);
        return;
    }
    match tab {
        DashboardTab::Media => {
            let focus = DashboardTabState::read().media_focus;
            let next = media::handle_key(key, focus);
            if next != focus {
                DashboardTabState::write().media_focus = next;
            }
        }
        DashboardTab::Wallpapers => {
            let focus = DashboardTabState::read().wallpaper_focus;
            let next = wallpapers::handle_key(key, focus);
            if next != focus {
                DashboardTabState::write().wallpaper_focus = next;
            }
        }
        DashboardTab::Dash | DashboardTab::Performance => {}
    }
}

fn tab_transition() -> Option<TabTransition> {
    let state = DashboardTabState::read();
    let (Some(previous), Some(animation)) = (state.previous, state.transition.as_ref()) else {
        return None;
    };

    let progress = animation.value().clamp(0.0, 1.0);
    if progress < 1.0 {
        request_frame();
        Some(TabTransition {
            previous,
            progress,
            direction: state.direction,
        })
    } else {
        None
    }
}

/// Dashboard pages with a compact, vertically centered session selector.
pub fn dashboard_panel(
    theme: ThemeColors,
    visible: bool,
    animated_panel_width: f32,
    animated_panel_height: f32,
) -> Rectangle {
    let selected = selected_tab();
    let content_width = animated_panel_width - NAVIGATION_SLOT - PANEL_PADDING * 2.0;
    let content_height = animated_panel_height - PANEL_PADDING * 2.0;
    let transition = if visible { tab_transition() } else { None };
    let previous = transition.map(|transition| transition.previous);
    let media_visible =
        visible && (selected == DashboardTab::Media || previous == Some(DashboardTab::Media));

    if media_visible {
        MEDIA_TAB_VISITED.store(true, Ordering::Relaxed);
    } else if MEDIA_TAB_VISITED.load(Ordering::Relaxed) {
        media::disable();
    }

    let performance_visible = visible
        && (selected == DashboardTab::Performance || previous == Some(DashboardTab::Performance));
    if performance_visible {
        PERFORMANCE_TAB_VISITED.store(true, Ordering::Relaxed);
    } else if PERFORMANCE_TAB_VISITED.load(Ordering::Relaxed) {
        performance::set_enabled(false);
    }

    let content = if !visible {
        Rectangle::new().width(content_width).height(content_height)
    } else if let Some(transition) = transition {
        let progress = transition.progress;
        let direction = transition.direction;
        let transition_distance = content_height;
        let incoming = Rectangle::new()
            .width(Parent)
            .height(Parent)
            .clip()
            .translate(0.0, direction * (1.0 - progress) * transition_distance)
            .align_child(amane::Start, amane::Start)
            .child(selected.view(theme, true));
        let outgoing = Rectangle::new()
            .width(Parent)
            .height(Parent)
            .clip()
            .translate(0.0, -direction * progress * transition_distance)
            .align_child(amane::Start, amane::Start)
            .child(transition.previous.view(theme, false));

        Rectangle::new()
            .width(content_width)
            .height(content_height)
            .clip()
            .child(
                Stack::new(vec![Box::new(outgoing), Box::new(incoming)])
                    .width(Parent)
                    .height(Parent),
            )
    } else {
        selected.view(theme, true)
    };

    let navigation = Column::new(vec![
        Box::new(tab_button(
            material::icon::HOME,
            selected == DashboardTab::Dash,
            theme,
            || select_tab(DashboardTab::Dash),
        )),
        Box::new(tab_button(
            material::icon::MUSIC_NOTE,
            selected == DashboardTab::Media,
            theme,
            || select_tab(DashboardTab::Media),
        )),
        Box::new(tab_button(
            material::icon::MONITORING,
            selected == DashboardTab::Performance,
            theme,
            || select_tab(DashboardTab::Performance),
        )),
        Box::new(tab_button(
            material::icon::WALLPAPER,
            selected == DashboardTab::Wallpapers,
            theme,
            || select_tab(DashboardTab::Wallpapers),
        )),
    ])
    .width(NAVIGATION_WIDTH)
    .height(NAVIGATION_HEIGHT)
    .gap(material_space::SM)
    .align(Center)
    .justify(Center);

    let divider = Rectangle::new()
        .width(DIVIDER_WIDTH)
        .height(content_height)
        .fill(theme.divider);

    let content = Rectangle::new()
        .width(content_width)
        .height(content_height)
        .align_child(amane::Start, amane::Start)
        .child(content);

    Rectangle::new()
        .width(animated_panel_width)
        .height(animated_panel_height)
        .radius(material_shape::PANEL)
        .clip()
        .padding(PANEL_PADDING)
        .child(
            Row::new(vec![
                Box::new(content),
                Box::new(divider),
                Box::new(navigation),
            ])
            .width(Parent)
            .height(Parent)
            .gap(NAVIGATION_GAP)
            .align(Center)
            .justify(amane::Start),
        )
}

fn tab_button(
    icon: &'static str,
    active: bool,
    theme: ThemeColors,
    on_select: impl Fn() + 'static,
) -> Rectangle {
    let background = if active {
        theme.active_surface
    } else {
        Color::TRANSPARENT
    };
    let foreground = if active {
        theme.active_text
    } else {
        theme.muted
    };

    let indicator = Rectangle::new()
        .width(NAVIGATION_WIDTH)
        .height(NAVIGATION_INDICATOR_HEIGHT)
        .radius(material_shape::FULL)
        .fill(background)
        .align_child(Center, Center)
        .child(material_icon(icon, NAVIGATION_ICON_SIZE, foreground));

    Rectangle::new()
        .width(NAVIGATION_WIDTH)
        .height(NAVIGATION_ITEM_HEIGHT)
        .fill(Color::TRANSPARENT)
        .cursor(Pointer)
        .align_child(Center, Center)
        .child(indicator)
        .on_click(move |_| on_select())
}
