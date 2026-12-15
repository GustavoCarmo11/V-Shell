mod dash;
mod media;
mod performance;
mod playback;
mod size_motion;
mod visualizer;
mod wallpapers;

use std::{
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use amane::{
    Center, Color, Column, Key, Parent, Pointer, Rectangle, Row, Service, Stack, Transform, Widget,
    request_frame,
};

use crate::material::{
    self, icon as material_icon, shape as material_shape, space as material_space,
};
use crate::motion::{Spring, SpringConfig};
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
const CONTENT_NAVIGATION_GAP: f32 = material_space::LG;
const NAVIGATION_SLOT: f32 = NAVIGATION_WIDTH + CONTENT_NAVIGATION_GAP;
const PANEL_PADDING: f32 = material_space::LG;
// Damping ratio ~0.8 gives a short overshoot of about 1.5% of the travel.
const PAGE_SPRING: SpringConfig = SpringConfig {
    stiffness: 425.0,
    damping: 33.0,
    mass: 1.0,
    rest_delta: 0.0005,
    rest_speed: 0.005,
    max_duration: Duration::from_millis(650),
};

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
    slide: Option<PageSlide>,
    media_focus: Option<media::Control>,
}

struct PageSlide {
    position: Spring,
    first: i32,
    last: i32,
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

    fn content_size(self, available_width: f32) -> (f32, f32) {
        match self {
            Self::Dash => dash::content_size(),
            Self::Media => media::content_size(available_width),
            Self::Performance => performance::content_size(available_width),
            Self::Wallpapers => wallpapers::content_size(),
        }
    }

    fn view(
        self,
        theme: ThemeColors,
        focused: bool,
        available_width: f32,
        visible_rows: Range<f32>,
    ) -> Rectangle {
        match self {
            Self::Dash => dash::view(theme),
            Self::Media => {
                let focus = if focused {
                    DashboardTabState::read().media_focus
                } else {
                    None
                };
                media::view(theme, focus, NAVIGATION_SLOT, available_width)
            }
            Self::Performance => performance::view(theme, available_width, visible_rows),
            Self::Wallpapers => wallpapers::view(theme, focused),
        }
    }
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

pub fn dashboard_opened() {
    dash::reset_calendar();
    if selected_tab() == DashboardTab::Wallpapers {
        wallpapers::enter();
    }
}

fn wallpaper_picker_active() -> bool {
    selected_tab() == DashboardTab::Wallpapers && crate::drawer::DrawerState::is_open()
}

fn available_content_width(panel_width: f32) -> f32 {
    panel_width - NAVIGATION_SLOT - PANEL_PADDING * 2.0
}

pub fn dashboard_dimensions(available_panel_width: f32) -> DashboardDimensions {
    let (content_width, content_height) =
        selected_tab().content_size(available_content_width(available_panel_width));

    let panel_width = content_width + NAVIGATION_SLOT + PANEL_PADDING * 2.0;
    let panel_height = content_height.max(NAVIGATION_HEIGHT) + PANEL_PADDING * 2.0;

    DashboardDimensions {
        panel_width,
        panel_height,
    }
}

fn tab_at(slot: i32) -> DashboardTab {
    DashboardTab::ALL[slot.rem_euclid(DashboardTab::ALL.len() as i32) as usize]
}

fn select_tab(tab: DashboardTab) {
    let step = i32::from(tab.index()) - i32::from(selected_tab().index());
    move_tab(step);
}

fn move_tab(step: i32) {
    if step == 0 {
        return;
    }
    let mut state = DashboardTabState::write();
    let previous = state.selected;
    let origin = i32::from(previous.index());
    let slide = state.slide.get_or_insert_with(|| PageSlide {
        position: Spring::new(origin as f32, PAGE_SPRING),
        first: origin,
        last: origin,
    });
    let target = slide.position.target() as i32 + step;
    let sample = slide.position.sample().position;
    // Carry visible pages and velocity across quick repeats and reversals.
    slide.first = (sample.floor() as i32).max(slide.first).min(target);
    slide.last = (sample.ceil() as i32).min(slide.last).max(target);
    slide.position.set_target(target as f32);
    let selected = tab_at(target);
    state.selected = selected;
    state.media_focus = None;
    drop(state);
    if previous == DashboardTab::Wallpapers && selected != previous {
        crate::wallpaper::WallpaperService::cancel_preview();
    } else if selected == DashboardTab::Wallpapers && selected != previous {
        wallpapers::enter();
    }
}

pub fn dashboard_key(key: Key, available_panel_width: f32) {
    match key {
        Key::Tab => return move_tab(1),
        Key::BackTab => return move_tab(-1),
        Key::Left | Key::Right | Key::Up | Key::Down | Key::Enter | Key::Space | Key::Home => {}
        _ => return,
    }
    match selected_tab() {
        DashboardTab::Media => {
            let focus = DashboardTabState::read().media_focus;
            let next =
                media::handle_key(key, focus, available_content_width(available_panel_width));
            if next != focus {
                DashboardTabState::write().media_focus = next;
            }
        }
        DashboardTab::Wallpapers => wallpapers::handle_key(key),
        DashboardTab::Dash => dash::handle_key(key),
        DashboardTab::Performance => {}
    }
}

/// At most two adjacent pages can intersect the clipped viewport. During overshoot
/// leave a small margin at the destination instead of flashing the next page.
fn visible_pages(selected: DashboardTab) -> (Vec<(DashboardTab, f32)>, bool) {
    let state = DashboardTabState::read();
    if let Some(slide) = &state.slide {
        let sample = slide.position.sample();
        if !sample.settled {
            request_frame();
            let first = (sample.position.floor() as i32).clamp(slide.first, slide.last);
            let last = (sample.position.ceil() as i32).clamp(slide.first, slide.last);
            let pages = (first..=last)
                .map(|slot| (tab_at(slot), slot as f32 - sample.position))
                .collect();
            return (pages, false);
        }
    }
    (vec![(selected, 0.0)], true)
}

fn page_travel(available_width: f32) -> f32 {
    dash::content_size()
        .1
        .max(media::CONTENT_HEIGHT)
        .max(performance::content_size(available_width).1)
        .max(wallpapers::content_size().1)
        .max(NAVIGATION_HEIGHT)
}

fn page_top(offset: f32, travel: f32, viewport_height: f32, page_height: f32) -> f32 {
    (viewport_height - page_height) * 0.5 + offset * travel
}

pub fn dashboard_screen_rows(
    panel_top: f32,
    panel_width: f32,
    panel_height: f32,
    screen_height: f32,
    deformation: Transform,
) -> Range<f32> {
    let half_height = panel_height * 0.5;
    let center = panel_top + half_height + deformation.ty;
    // Include either edge of the panel when a shear moves part of a row onscreen.
    let shear = deformation.ky.abs() * panel_width * 0.5;
    let first = half_height + (-center - shear) / deformation.sy;
    let last = half_height + (screen_height - center + shear) / deformation.sy;
    first..last
}

/// Dashboard pages with a compact, vertically centered session selector.
pub fn dashboard_panel(
    theme: ThemeColors,
    visible: bool,
    panel_settled: bool,
    animated_panel_width: f32,
    animated_panel_height: f32,
    available_panel_width: f32,
    screen_rows: Range<f32>,
) -> Rectangle {
    let selected = selected_tab();
    let content_width = available_content_width(animated_panel_width);
    let available_width = available_content_width(available_panel_width);
    let content_height = animated_panel_height - PANEL_PADDING * 2.0;
    let (pages, page_settled) = if visible {
        visible_pages(selected)
    } else {
        (Vec::new(), false)
    };
    let media_visible = pages.iter().any(|(tab, _)| *tab == DashboardTab::Media);
    if media_visible {
        MEDIA_TAB_VISITED.store(true, Ordering::Relaxed);
    } else if MEDIA_TAB_VISITED.load(Ordering::Relaxed) {
        media::disable();
    }

    let performance_visible = pages
        .iter()
        .any(|(tab, _)| *tab == DashboardTab::Performance);
    if performance_visible {
        PERFORMANCE_TAB_VISITED.store(true, Ordering::Relaxed);
        performance::set_visibility(true, panel_settled && page_settled);
    } else if PERFORMANCE_TAB_VISITED.load(Ordering::Relaxed) {
        performance::set_visibility(false, false);
    }

    if !visible {
        return Rectangle::new()
            .width(animated_panel_width)
            .height(animated_panel_height);
    }

    // Slide each page at its own size while the shared viewport resizes around it.
    let travel = page_travel(available_width);
    let layers = pages
        .into_iter()
        .filter_map(|(tab, offset)| {
            let (page_width, page_height) = tab.content_size(available_width);
            let top = page_top(offset, travel, content_height, page_height);
            let viewport = if tab == DashboardTab::Performance {
                (screen_rows.start - PANEL_PADDING).max(0.0)
                    ..(screen_rows.end - PANEL_PADDING).min(content_height)
            } else {
                0.0..content_height
            };
            let visible_rows =
                (viewport.start - top).max(0.0)..(viewport.end - top).min(page_height);
            if visible_rows.is_empty() {
                return None;
            }
            let page = Rectangle::new()
                .width(page_width)
                .height(page_height)
                .translate((content_width - page_width) * 0.5, top)
                .child(tab.view(theme, tab == selected, available_width, visible_rows));
            Some(Box::new(page) as Box<dyn Widget>)
        })
        .collect();
    let content = Rectangle::new()
        .width(content_width)
        .height(content_height)
        .clip()
        .child(Stack::new(layers).width(Parent).height(Parent));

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

    Rectangle::new()
        .width(animated_panel_width)
        .height(animated_panel_height)
        .radius(material_shape::PANEL)
        .clip()
        .padding(PANEL_PADDING)
        .child(
            Row::new(vec![Box::new(content), Box::new(navigation)])
                .width(Parent)
                .height(Parent)
                .gap(CONTENT_NAVIGATION_GAP)
                .align(Center)
                .justify(amane::Start),
        )
}

#[cfg(test)]
#[test]
fn dashboard_screen_rows_include_the_visible_corner_during_deformation() {
    let deformation = Transform::from_row(1.0, 0.125, 0.0, 1.0, 0.0, 0.0);
    let rows = dashboard_screen_rows(-100.0, 400.0, 200.0, 150.0, deformation);
    assert_eq!(rows, 75.0..275.0);
}

#[cfg(test)]
#[test]
fn dashboard_slide_keeps_adjacent_pages_apart_during_resize() {
    let available_width = 1024.0;
    let travel = page_travel(available_width);
    let outgoing_height = performance::content_size(available_width).1;
    let incoming_height = media::CONTENT_HEIGHT;

    for (viewport_height, offset) in [
        (outgoing_height, -0.25),
        ((outgoing_height + incoming_height) * 0.5, -0.5),
        (incoming_height, -0.75),
    ] {
        let outgoing_top = page_top(offset, travel, viewport_height, outgoing_height);
        let incoming_top = page_top(offset + 1.0, travel, viewport_height, incoming_height);
        let center_distance =
            incoming_top + incoming_height * 0.5 - outgoing_top - outgoing_height * 0.5;
        assert!((center_distance - travel).abs() < 0.001);
        assert!(outgoing_top + outgoing_height <= incoming_top);
    }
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
