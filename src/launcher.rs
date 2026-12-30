mod search;
mod usage;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Instant;

use amane::{
    Animation, Apps, Blend, Center, Color, Column, DesktopApp, Easing, Image, Key, Padding, Parent,
    Pointer, Rectangle, Row, ScrollArea, Service, Stack, Start, Text, TextInput, Widget,
};

use crate::material::{
    self, icon as material_icon, shape as material_shape, space as material_space,
    type_size as material_type,
};
use crate::motion::{Motion, PanelId, PanelMotionSample, Spring, SpringConfig};
use crate::theme::{SurfaceLayer, ThemeColors};

pub const PANEL_WIDTH: f32 = 640.0;
// The Launcher touches the inner edge of the bottom frame so the shared SDF
// joins it to the rail through the continuous bottom perimeter.
pub const PANEL_BOTTOM_GAP: f32 = crate::BORDER_SIZE;

const SEARCH_HEIGHT: f32 = material::component::BUTTON_HEIGHT + material_space::SM;
const SEARCH_RADIUS: f32 = 18.0;
const PANEL_PADDING: f32 = material_space::XL;
const CONTENT_GAP: f32 = material_space::MD;
const RESULTS_TOP: f32 = PANEL_PADDING + SEARCH_HEIGHT + CONTENT_GAP;
const PANEL_CHROME_HEIGHT: f32 = PANEL_PADDING * 2.0 + SEARCH_HEIGHT + CONTENT_GAP;
const VISIBLE_RESULTS: usize = 7;
const ROW_HEIGHT: f32 = 56.0;
const ICON_SIZE: f32 = material::component::ICON_BUTTON;
const ROW_GAP: f32 = material_space::XS;
const ROW_PITCH: f32 = ROW_HEIGHT + ROW_GAP;
const LIST_HEIGHT: f32 = VISIBLE_RESULTS as f32 * ROW_PITCH - ROW_GAP;
const PANEL_HEIGHT: f32 = PANEL_CHROME_HEIGHT + LIST_HEIGHT;
const RESULT_RADIUS: f32 = material_shape::LARGE;
const FILTER_SHRINK: SpringConfig = SpringConfig {
    stiffness: 248.0,
    damping: 26.0,
    ..SpringConfig::panel_resize()
};
const FILTER_GROW: SpringConfig = SpringConfig {
    damping: 22.0,
    ..SpringConfig::panel_resize()
};
const FILTER_GROW_OVERSHOOT: f32 = 6.0;
const SELECTION_MOTION: SpringConfig = SpringConfig {
    stiffness: 625.0,
    damping: 50.0,
    rest_delta: 0.1,
    rest_speed: 2.0,
    max_duration: material::motion::EFFECTS_SLOW,
    ..SpringConfig::component()
};
const SEARCH_ID: &str = "v-shell-launcher-search";
const SCROLL_ID: &str = "v-shell-launcher-app-list";

#[derive(Default)]
struct LauncherUiState {
    query: String,
    selected: usize,
    pointer: Option<(String, (f32, f32))>,
    selection: Mutex<Option<SelectionMotion>>,
    height: Mutex<Option<Spring>>,
    previous_rows: Vec<VisibleResult>,
    filter_motion: Option<FilterMotion>,
}

struct SelectionMotion {
    position: Spring,
    followed_offset: Option<f32>,
}

impl SelectionMotion {
    fn sample(&mut self, selected: usize, maximum_offset: f32, viewport: f32) -> (f32, f32) {
        let stored_offset = ScrollArea::offset(SCROLL_ID);
        let offset = stored_offset.clamp(0.0, maximum_offset);
        let target = selected as f32 * ROW_PITCH;
        let sample = self.position.sample();
        if !sample.settled {
            amane::request_frame();
        }
        let y = sample.position;

        // Wheel and touchpad scrolling can take over before the key animation ends.
        if self.followed_offset != Some(stored_offset) {
            self.followed_offset = None;
            return (y, offset);
        }

        let visible_offset = selection_offset(y, offset, viewport).clamp(0.0, maximum_offset);
        if visible_offset != stored_offset {
            ScrollArea::set_offset(SCROLL_ID, visible_offset);
        }
        self.followed_offset = (y != target).then_some(visible_offset);
        (y, visible_offset)
    }
}

fn selection_offset(y: f32, offset: f32, viewport: f32) -> f32 {
    offset.clamp(y + ROW_HEIGHT - viewport, y)
}

fn result_hover_y(pointer: Option<(f32, f32)>, height: f32, viewport: f32) -> Option<f32> {
    pointer
        .filter(|(x, _)| x.abs() < PANEL_WIDTH * 0.5 - PANEL_PADDING)
        .map(|(_, y)| height * 0.5 + y - RESULTS_TOP)
        .filter(|y| (0.0..viewport).contains(y))
}

fn row_is_visible(top: f32, viewport: f32) -> bool {
    top < viewport && top + ROW_HEIGHT > 0.0
}

fn result_render_height(screen_bottom: f32, viewport: f32) -> f32 {
    // Prepare one row ahead so its image can start decoding before it enters.
    (screen_bottom - RESULTS_TOP + ROW_PITCH).clamp(0.0, viewport)
}

fn accent_layer(accent: Color, opacity: f32) -> Color {
    Color::rgba(
        accent.red(),
        accent.green(),
        accent.blue(),
        (f32::from(accent.alpha()) * opacity).round() as u8,
    )
}

#[cfg(test)]
#[test]
fn the_opening_launcher_prepares_results_one_row_ahead_of_the_screen() {
    let rows_to_build = |screen_bottom| {
        let render_height = result_render_height(screen_bottom, LIST_HEIGHT);
        (0..8)
            .filter(|index| row_is_visible(*index as f32 * ROW_PITCH, render_height))
            .count()
    };

    assert_eq!(rows_to_build(0.0), 0);
    assert_eq!(rows_to_build(RESULTS_TOP - 1.0), 1);
    assert_eq!(rows_to_build(RESULTS_TOP + 1.0), 2);
    assert_eq!(rows_to_build(RESULTS_TOP + ROW_PITCH + 1.0), 3);
    assert_eq!(rows_to_build(PANEL_HEIGHT), 7);
}

#[cfg(test)]
#[test]
fn launcher_hover_is_confined_to_the_visible_results() {
    let first_row = PANEL_PADDING + SEARCH_HEIGHT + CONTENT_GAP - PANEL_HEIGHT * 0.5;
    assert_eq!(
        result_hover_y(Some((0.0, first_row)), PANEL_HEIGHT, LIST_HEIGHT),
        Some(0.0)
    );
    assert_eq!(
        result_hover_y(Some((0.0, first_row - 1.0)), PANEL_HEIGHT, LIST_HEIGHT),
        None
    );
    assert_eq!(
        result_hover_y(
            Some((0.0, first_row + LIST_HEIGHT)),
            PANEL_HEIGHT,
            LIST_HEIGHT
        ),
        None
    );
    assert_eq!(
        result_hover_y(
            Some((PANEL_WIDTH * 0.5, first_row)),
            PANEL_HEIGHT,
            LIST_HEIGHT
        ),
        None
    );
}

#[cfg(test)]
#[test]
fn the_launcher_indicator_stays_at_the_bottom_while_rows_scroll() {
    let viewport = list_height(8);
    let bottom = viewport - ROW_HEIGHT;
    assert_eq!(selection_offset(6.0 * ROW_PITCH, 0.0, viewport), 0.0);

    let next = 7.0 * ROW_PITCH;
    let offset = selection_offset(next, 0.0, viewport);
    assert!(offset > 0.0);
    assert_eq!(next - offset, bottom);

    let next = next + ROW_PITCH;
    assert_eq!(next - selection_offset(next, offset, viewport), bottom);
}

#[cfg(test)]
#[test]
fn repeated_arrows_keep_the_launcher_indicator_and_scroll_in_motion() {
    use std::time::Duration;

    let mut indicator = Spring::new(5.0 * ROW_PITCH, SELECTION_MOTION);
    let start = Instant::now();
    let mut offset = 0.0;
    let mut previous = indicator.sample_at(start).position;
    for ms in (0..350).step_by(5) {
        let now = start + Duration::from_millis(ms);
        if ms % 35 == 0 {
            let before = indicator.sample_at(now);
            indicator.retarget_at(now, (6 + ms / 35) as f32 * ROW_PITCH, SELECTION_MOTION);
            let after = indicator.sample_at(now);
            assert!((after.position - before.position).abs() < 0.001);
            assert!((after.velocity - before.velocity).abs() < 0.001);
        }
        let y = indicator.sample_at(now).position;
        assert!(ms == 0 || y > previous);
        previous = y;
        offset = selection_offset(y, offset, LIST_HEIGHT);
        assert!(y - offset <= LIST_HEIGHT - ROW_HEIGHT + 0.001);
    }
    assert!(offset > 0.0);
    let settled = indicator.sample_at(start + Duration::from_secs(2));
    assert!(settled.settled);
    assert_eq!(settled.position, indicator.target());
}

#[cfg(test)]
#[test]
fn filtering_can_finish_the_fade_while_results_are_still_moving() {
    let progress = FilterProgress {
        fade: 1.0,
        reflow: Some(0.75),
    };
    assert_eq!(
        progress.appearance(Some((ROW_PITCH, 0.5)), 0.0),
        (ROW_PITCH * 0.25, 1.0)
    );
    assert_eq!(
        progress.appearance(None, 0.0),
        (material_space::MD * 0.25, 1.0)
    );
}

struct VisibleResult {
    app: DesktopApp,
    y: f32,
    opacity: f32,
}

struct FilterMotion {
    fade: Animation<f32>,
    reflow: Option<Animation<f32>>,
}

impl FilterMotion {
    fn new(shrinking: bool) -> Self {
        let animate = |duration| {
            let mut animation = Animation::new(0.0).duration(duration).easing(Easing::Out);
            animation.to(1.0);
            animation
        };
        Self {
            fade: animate(material::motion::EFFECTS_FAST),
            reflow: shrinking.then(|| animate(material::motion::SPATIAL_DEFAULT)),
        }
    }
}

#[derive(Clone, Copy)]
struct FilterProgress {
    fade: f32,
    reflow: Option<f32>,
}

impl FilterProgress {
    fn appearance(self, previous: Option<(f32, f32)>, y: f32) -> (f32, f32) {
        if let Some((previous_y, previous_opacity)) = previous {
            (
                f32::blend(previous_y, y, self.reflow.unwrap_or(self.fade)),
                f32::blend(previous_opacity, 1.0, self.fade),
            )
        } else {
            let entry_offset = material_space::MD * (1.0 - self.reflow.unwrap_or(1.0));
            (y + entry_offset, self.fade)
        }
    }
}

impl LauncherUiState {
    fn filter_progress(&self) -> FilterProgress {
        FilterProgress {
            fade: self
                .filter_motion
                .as_ref()
                .map_or(1.0, |motion| motion.fade.value()),
            reflow: self
                .filter_motion
                .as_ref()
                .and_then(|motion| motion.reflow.as_ref())
                .map(Animation::value),
        }
    }

    fn result_appearance(&self, app: &DesktopApp, y: f32, progress: FilterProgress) -> (f32, f32) {
        if progress.fade == 1.0 && progress.reflow.unwrap_or(1.0) == 1.0 {
            return (y, 1.0);
        }
        let previous = self
            .previous_rows
            .iter()
            .find(|row| &row.app == app)
            .map(|row| (row.y, row.opacity));
        progress.appearance(previous, y)
    }
}

impl Service for LauncherUiState {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

/// Launcher state and view backed by Amane's XDG desktop-entry service.
pub struct LauncherState;

impl LauncherState {
    pub fn prepare() {
        // Start Amane's asynchronous scan and load the history before the first view.
        drop(Apps::read());
        drop(usage::Usage::read());
    }

    pub fn open() {
        if Motion::is_fully_closed(PanelId::Launcher) {
            search::refresh_order();
            TextInput::set_text(SEARCH_ID, "");
            *LauncherUiState::write() = LauncherUiState::default();
            ScrollArea::set_offset(SCROLL_ID, 0.0);
        }
        crate::status_popouts::clear_wifi_focus();
        Motion::open(PanelId::Launcher);
    }

    pub fn close() {
        // Do not leave the hidden Launcher search field consuming keyboard input.
        Self::clear_focus();
        Motion::close(PanelId::Launcher);
    }

    pub fn clear_focus() {
        TextInput::clear_focus(SEARCH_ID);
    }

    pub fn is_open() -> bool {
        Motion::is_open(PanelId::Launcher)
    }

    pub fn pointer(output: &str) -> Option<(f32, f32)> {
        LauncherUiState::read()
            .pointer
            .as_ref()
            .filter(|(owner, _)| owner == output)
            .map(|(_, position)| *position)
    }

    pub fn set_pointer(output: &str, position: Option<(f32, f32)>) {
        if Self::pointer(output) != position {
            LauncherUiState::write().pointer =
                position.map(|position| (output.to_owned(), position));
        }
    }

    /// The launcher travels upward from the bottom-center anchor.
    pub fn sample(travel_y: f32) -> PanelMotionSample {
        Motion::sample(PanelId::Launcher, (0.0, travel_y))
    }

    fn query_and_selected() -> (String, usize) {
        let state = LauncherUiState::read();
        (state.query.clone(), state.selected)
    }

    pub fn height() -> f32 {
        let state = LauncherUiState::read();
        let count = Self::matching_count(&state.query);
        let target = list_height(count) + PANEL_CHROME_HEIGHT;
        let mut height = state
            .height
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let spring = height.get_or_insert_with(|| Spring::new(target, FILTER_GROW));
        let (position, settled) = filter_height(spring, target, Instant::now());
        if !settled {
            amane::request_frame();
        }
        position
    }

    fn set_query(query: String) {
        let mut state = LauncherUiState::write();
        if state.query == query {
            return;
        }
        let old_query = std::mem::replace(&mut state.query, query);
        let offset = ScrollArea::offset(SCROLL_ID);
        let first = (offset / ROW_PITCH).floor() as usize;
        let visible = (LIST_HEIGHT / ROW_PITCH).ceil() as usize + 1;
        let progress = state.filter_progress();
        let (previous_rows, previous_count) = search::with_results(&old_query, |matches| {
            let mut snapshot: Vec<_> = matches
                .iter()
                .enumerate()
                .skip(first)
                .take(visible)
                .map(|(index, app)| {
                    let (y, opacity) =
                        state.result_appearance(app, index as f32 * ROW_PITCH - offset, progress);
                    VisibleResult {
                        app: app.clone(),
                        y,
                        opacity,
                    }
                })
                .collect();
            if progress.fade < 1.0 {
                for row in state.previous_rows.drain(..) {
                    let opacity = row.opacity * (1.0 - progress.fade);
                    if opacity > 0.02 && !matches.contains(&row.app) {
                        snapshot.push(VisibleResult { opacity, ..row });
                    }
                }
            }
            (snapshot, matches.len())
        });
        let shrinking = Self::matching_count(&state.query) < previous_count;
        state.previous_rows = previous_rows;
        state.filter_motion = Some(FilterMotion::new(shrinking));
        state.selected = 0;
        state.selection = Mutex::default();
        drop(state);
        ScrollArea::set_offset(SCROLL_ID, 0.0);
    }

    fn matching_count(query: &str) -> usize {
        search::with_results(query, <[DesktopApp]>::len)
    }

    fn matching_app(query: &str, index: usize) -> Option<DesktopApp> {
        search::with_results(query, |matches| matches.get(index).cloned())
    }

    fn move_selection(direction: i8) {
        let (query, current) = Self::query_and_selected();
        let count = Self::matching_count(&query);
        if count == 0 {
            return;
        }

        let current = current.min(count - 1);
        let selected = if direction < 0 {
            current.saturating_sub(1)
        } else {
            (current + 1).min(count - 1)
        };
        if selected == current {
            return;
        }

        let mut state = LauncherUiState::write();
        state.selected = selected;
        let selection = state
            .selection
            .get_mut()
            .unwrap_or_else(|error| error.into_inner());
        let motion = selection.get_or_insert_with(|| SelectionMotion {
            position: Spring::new(current as f32 * ROW_PITCH, SELECTION_MOTION),
            followed_offset: None,
        });
        motion.followed_offset = Some(ScrollArea::offset(SCROLL_ID));
        motion.position.set_target(selected as f32 * ROW_PITCH);
    }

    fn launch_selected() {
        let (query, selected) = Self::query_and_selected();
        let Some(app) = Self::matching_app(&query, selected) else {
            return;
        };

        launch_app(&app);
    }

    /// Called by the focused search field before its normal text-editing logic.
    /// Up/Down move through filtered apps, Enter launches the highlighted app.
    fn handle_search_key(key: Key) -> bool {
        match key {
            Key::Up => {
                Self::move_selection(-1);
                true
            }
            Key::Down => {
                Self::move_selection(1);
                true
            }
            Key::Enter => {
                Self::launch_selected();
                true
            }
            _ => false,
        }
    }

    pub fn panel(
        theme: ThemeColors,
        motion: PanelMotionSample,
        height: f32,
        screen_bottom: f32,
        pointer: Option<(f32, f32)>,
    ) -> Rectangle {
        let viewport_height = (height - PANEL_CHROME_HEIGHT).clamp(ROW_HEIGHT, LIST_HEIGHT);
        let hover_y = result_hover_y(pointer, height, viewport_height);
        let render_height = result_render_height(screen_bottom, viewport_height);
        let app_list = if motion.progress > 0.001 && render_height > 0.0 {
            Self::results(theme, viewport_height, render_height, hover_y)
        } else {
            Rectangle::new().width(Parent).height(viewport_height)
        };

        // Focus is requested as soon as the Launcher is shown. The text field
        // also handles the launcher's navigation keys while preserving normal
        // character entry, Left/Right caret movement and Backspace editing.
        let search = TextInput::new(SEARCH_ID)
            .width(Parent)
            .size(material_type::BODY_LARGE - 1.0)
            .color(theme.text)
            .animated(theme.accent, material::motion::EFFECTS_SHORT)
            .placeholder("Buscar aplicativos, jogos e programas...")
            .on_change(Self::set_query)
            .on_key(Self::handle_search_key)
            .repeat_vertical_arrows();
        let search = if motion.is_open {
            search.focused()
        } else {
            search
        };

        let search = Rectangle::new()
            .width(Parent)
            .height(SEARCH_HEIGHT)
            .radius(SEARCH_RADIUS)
            .fill(theme.surface(SurfaceLayer::LauncherSearch))
            .padding(material_space::MD)
            .align_child(Start, Center)
            .child(search);

        // The shared fullscreen SDF paints this surface and connects its lower
        // edge to the bottom frame. Each field and list clips to its own bounds.
        Rectangle::new()
            .width(PANEL_WIDTH)
            .height(height)
            .radius(material_shape::PANEL)
            .opacity(motion.content_opacity)
            .on_click(|_| {})
            .padding(PANEL_PADDING)
            .align_child(Start, Start)
            .child(
                Column::new(vec![
                    Box::new(search) as Box<dyn Widget>,
                    Box::new(app_list),
                ])
                .width(Parent)
                .height(Parent)
                .gap(CONTENT_GAP)
                .align(Start)
                .justify(Start),
            )
    }
    fn results(
        theme: ThemeColors,
        viewport: f32,
        render_height: f32,
        hover_y: Option<f32>,
    ) -> Rectangle {
        let state = LauncherUiState::read();
        search::with_results(&state.query, |matches| {
            Self::render_results(theme, viewport, render_height, &state, matches, hover_y)
        })
    }

    fn render_results(
        theme: ThemeColors,
        viewport: f32,
        render_height: f32,
        state: &LauncherUiState,
        matches: &[DesktopApp],
        hover_y: Option<f32>,
    ) -> Rectangle {
        let count = matches.len();
        let content_height = (count as f32 * ROW_PITCH - ROW_GAP).max(viewport);
        let maximum_offset = content_height - viewport;
        let selected = state.selected.min(count.saturating_sub(1));
        let last_row = count.saturating_sub(1) as f32 * ROW_PITCH;
        let mut selection = state
            .selection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let (selection_y, offset) = if let Some(motion) = selection.as_mut() {
            motion.sample(selected, maximum_offset, viewport)
        } else {
            (
                selected as f32 * ROW_PITCH,
                ScrollArea::offset(SCROLL_ID).clamp(0.0, maximum_offset),
            )
        };
        drop(selection);
        let first = (offset / ROW_PITCH).floor() as usize;
        let visible = (viewport / ROW_PITCH).ceil() as usize + 1;
        let progress = state.filter_progress();
        let mut rows: Vec<Box<dyn Widget>> = Vec::new();
        if count > 0 {
            let y = selection_y.clamp(0.0, last_row);
            let (y, opacity) = state.result_appearance(&matches[selected], y - offset, progress);
            if opacity > 0.0 && row_is_visible(y, render_height) {
                rows.push(Box::new(
                    Rectangle::new()
                        .width(Parent)
                        .height(ROW_HEIGHT)
                        .radius(RESULT_RADIUS)
                        .fill(accent_layer(theme.accent, 0.18 * opacity))
                        .translate(0.0, y + offset),
                ));
            }
        }
        if count == 0 {
            let message = if state.query.trim().is_empty() {
                "Procurando aplicativos instalados..."
            } else {
                "Nenhum aplicativo encontrado para essa busca."
            };
            rows.push(Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(ROW_HEIGHT)
                    .opacity(progress.fade)
                    .align_child(Center, Center)
                    .child(
                        Text::new(message)
                            .size(material_type::BODY_LARGE)
                            .color(theme.muted),
                    ),
            ));
        }
        let visible_apps = matches.iter().enumerate().skip(first).take(visible);
        let hovered = hover_y.and_then(|pointer_y| {
            visible_apps.clone().rev().find_map(|(index, app)| {
                let (y, opacity) =
                    state.result_appearance(app, index as f32 * ROW_PITCH - offset, progress);
                (opacity > 0.0 && (y..y + ROW_HEIGHT).contains(&pointer_y)).then_some(index)
            })
        });
        let hover_fill = accent_layer(theme.accent, material::opacity::HOVER_STATE_LAYER);
        for (index, app) in visible_apps {
            let (y, opacity) =
                state.result_appearance(app, index as f32 * ROW_PITCH - offset, progress);
            if opacity <= 0.0 || !row_is_visible(y, render_height) {
                continue;
            }
            let row = app_row(app.clone(), theme, true);
            let row = if hovered == Some(index) && index != selected {
                row.fill(hover_fill)
            } else {
                row
            };
            rows.push(Box::new(row.translate(0.0, y + offset).opacity(opacity)));
        }

        let list = ScrollArea::new(
            SCROLL_ID,
            Stack::new(rows).width(Parent).height(content_height),
        )
        .width(Parent)
        .height(viewport);
        let viewport_shell = Rectangle::new().width(Parent).height(viewport);
        if progress.fade >= 1.0 || state.previous_rows.is_empty() {
            return viewport_shell.child(list);
        }

        let mut layers: Vec<Box<dyn Widget>> = vec![Box::new(list)];
        for row in &state.previous_rows {
            if row_is_visible(row.y, render_height) && !matches.contains(&row.app) {
                layers.push(Box::new(
                    app_row(row.app.clone(), theme, false)
                        .translate(0.0, row.y)
                        .opacity(row.opacity * (1.0 - progress.fade)),
                ));
            }
        }
        viewport_shell
            .clip()
            .child(Stack::new(layers).width(Parent).height(Parent))
    }
}

fn list_height(count: usize) -> f32 {
    (count as f32 * ROW_PITCH - ROW_GAP).clamp(ROW_HEIGHT, LIST_HEIGHT)
}

fn filter_height(spring: &mut Spring, target: f32, now: Instant) -> (f32, bool) {
    let config = if target < spring.target() {
        FILTER_SHRINK
    } else {
        FILTER_GROW
    };
    spring.retarget_at(now, target, config);
    let sample = spring.sample_at(now);
    let position = sample.position.clamp(
        PANEL_CHROME_HEIGHT + ROW_HEIGHT - material_space::XS,
        PANEL_HEIGHT + FILTER_GROW_OVERSHOOT,
    );
    (position, sample.settled)
}

#[cfg(test)]
#[test]
fn growing_the_results_overshoots_even_at_the_full_height() {
    use std::time::Duration;

    let start = Instant::now();
    for (old_count, new_count) in [(1, 2), (1, 10)] {
        let initial = list_height(old_count) + PANEL_CHROME_HEIGHT;
        let target = list_height(new_count) + PANEL_CHROME_HEIGHT;
        let mut spring = Spring::new(initial, FILTER_GROW);
        let peak = (0..500)
            .step_by(4)
            .map(|ms| filter_height(&mut spring, target, start + Duration::from_millis(ms)).0)
            .fold(initial, f32::max);
        assert!(peak > target + 0.5 && peak <= target + FILTER_GROW_OVERSHOOT);
        assert_eq!(
            filter_height(&mut spring, target, start + Duration::from_secs(1)),
            (target, true)
        );
    }
}

thread_local! {
    static ICON_VARIANTS: RefCell<HashMap<PathBuf, PathBuf>> = RefCell::new(HashMap::new());
}

fn closest_icon_variant(path: &Path) -> Option<PathBuf> {
    // Amane already resolved the theme and icon name. Check the raster sizes
    // within that theme because some applications install different artwork.
    let filename = path.file_name()?;
    let context = path.parent()?;
    let context_name = context.file_name()?;
    let size_dir = context.parent()?;
    let theme = size_dir.parent()?;
    if theme.parent()?.file_name()? != "icons" || path.extension()? != "png" {
        return None;
    }
    let parse_size = |name: &str| -> Option<u32> {
        let (width, height) = name.split_once('x')?;
        if width != height {
            return None;
        }
        width.parse().ok()
    };
    let original_size = parse_size(size_dir.file_name()?.to_str()?)?;
    let desired_size = ICON_SIZE as u32;
    let score = |size: u32| (size.abs_diff(desired_size), size < desired_size);
    let mut best = score(original_size);
    let mut variant = None;
    for entry in theme.read_dir().ok()?.flatten() {
        let name = entry.file_name();
        let Some(size) = name.to_str().and_then(parse_size) else {
            continue;
        };
        let candidate = score(size);
        if candidate < best {
            let file = entry.path().join(context_name).join(filename);
            if file.is_file() {
                best = candidate;
                variant = Some(file);
            }
        }
    }
    variant
}

fn launcher_icon(app: &DesktopApp) -> Option<PathBuf> {
    let original = app.icon_path()?;
    if app.icon().is_some_and(|name| Path::new(name).is_absolute()) {
        return Some(original.to_owned());
    }
    Some(ICON_VARIANTS.with_borrow_mut(|variants| {
        variants
            .entry(original.to_owned())
            .or_insert_with(|| {
                closest_icon_variant(original).unwrap_or_else(|| original.to_owned())
            })
            .clone()
    }))
}

fn launch_app(app: &DesktopApp) {
    if !app.requires_terminal() {
        app.launch();
        LauncherState::close();
        usage::Usage::record(app);
        return;
    }

    // Run the parsed desktop command with the same shell semantics as Amane.
    match Command::new("kitty").args(["sh", "-c", app.exec()]).spawn() {
        Ok(mut child) => {
            let name = app.name().to_owned();
            std::thread::spawn(move || match child.wait() {
                Ok(status) if status.success() => {}
                Ok(status) => eprintln!("V-Shell: Kitty encerrou {} com {status}", name),
                Err(error) => eprintln!("V-Shell: erro aguardando Kitty para {}: {error}", name),
            });
            LauncherState::close();
            usage::Usage::record(app);
        }
        Err(error) => eprintln!(
            "V-Shell: não foi possível abrir {} no Kitty: {error}",
            app.name()
        ),
    }
}

fn app_row(app: DesktopApp, theme: ThemeColors, interactive: bool) -> Rectangle {
    let name = app.name().to_owned();
    let description = app.description().map(str::to_owned);
    let app_to_launch = app.clone();

    let icon = Rectangle::new()
        .width(ICON_SIZE)
        .height(ICON_SIZE)
        .align_child(Center, Center);
    let icon = if let Some(path) = launcher_icon(&app) {
        icon.fill(crate::image_preview::thumbnail(
            Image::contain(path),
            ICON_SIZE,
            ICON_SIZE,
        ))
    } else {
        icon.child(material_icon(
            material::icon::BROKEN_IMAGE,
            material::component::ICON_COMPACT,
            theme.muted,
        ))
    };

    let mut text_items: Vec<Box<dyn Widget>> = vec![Box::new(
        Text::new(name)
            .size(material_type::TITLE_MEDIUM + 2.0)
            .color(theme.text)
            .elide(),
    )];

    if let Some(description) = description.filter(|value| !value.trim().is_empty()) {
        text_items.push(Box::new(
            Text::new(description)
                .size(material_type::BODY_SMALL)
                .color(theme.muted)
                .elide(),
        ));
    }

    let text = Column::new(text_items)
        .width(Parent)
        .height(Parent)
        .gap(material_space::XS)
        .align(Start)
        .justify(Center);

    let content = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .padding(Padding {
            top: material_space::XS,
            bottom: material_space::XS,
            left: material_space::SM,
            right: material_space::SM,
        })
        .align_child(Start, Center)
        .child(
            Row::new(vec![Box::new(icon), Box::new(text)])
                .width(Parent)
                .height(Parent)
                .gap(material_space::LG)
                .align(Center)
                .justify(Start),
        );

    let row = Rectangle::new()
        .width(Parent)
        .height(ROW_HEIGHT)
        .radius(RESULT_RADIUS)
        .child(content);
    if interactive {
        row.cursor(Pointer).on_click(move |button| {
            if button == amane::Button::Left {
                launch_app(&app_to_launch);
            }
        })
    } else {
        row
    }
}
