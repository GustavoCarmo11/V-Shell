use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use amane::{
    Animation, Apps, Center, Column, DesktopApp, Image, Key, Parent, Pointer, Rectangle, Row,
    ScrollArea, Service, Stack, Start, Text, TextInput, Widget,
};

use crate::material::{
    self, icon as material_icon, shape as material_shape, space as material_space,
    type_size as material_type,
};
use crate::motion::{Motion, PanelId, PanelMotionSample, Spring, SpringConfig};
use crate::theme::ThemeColors;

pub const PANEL_WIDTH: f32 = 640.0;
const PANEL_HEIGHT: f32 = 516.0;
// The Launcher touches the inner edge of the bottom frame so the shared SDF
// joins it to the rail through the continuous bottom perimeter.
pub const PANEL_BOTTOM_GAP: f32 = crate::BORDER_SIZE;

const SEARCH_HEIGHT: f32 = 42.0;
const SEARCH_BACKGROUND_OPACITY: f32 = 0.50;
const PANEL_PADDING: f32 = material_space::XL;
const CONTENT_GAP: f32 = material_space::MD;
const PANEL_CHROME_HEIGHT: f32 = PANEL_PADDING * 2.0 + SEARCH_HEIGHT + CONTENT_GAP;
const LIST_HEIGHT: f32 = PANEL_HEIGHT - PANEL_CHROME_HEIGHT;
const ROW_HEIGHT: f32 = 56.0;
const ICON_SIZE: f32 = material::component::ICON_BUTTON;
const ROW_GAP: f32 = material_space::XS;
const ROW_PITCH: f32 = ROW_HEIGHT + ROW_GAP;
const FILTER_SHRINK: SpringConfig = SpringConfig {
    stiffness: 248.0,
    damping: 26.0,
    ..SpringConfig::panel_resize()
};
const SEARCH_ID: &str = "v-shell-launcher-search";
const SCROLL_ID: &str = "v-shell-launcher-app-list";

#[derive(Default)]
struct LauncherUiState {
    query: String,
    selected: usize,
    selection: Mutex<Option<SelectionMotion>>,
    height: Mutex<Option<Spring>>,
    previous_rows: Vec<VisibleResult>,
    filter_motion: Option<Animation<f32>>,
}

struct SelectionMotion {
    position: Animation<f32>,
    followed_offset: Option<f32>,
}

impl SelectionMotion {
    fn sample(&mut self, selected: usize, maximum_offset: f32, viewport: f32) -> (f32, f32) {
        let stored_offset = ScrollArea::offset(SCROLL_ID);
        let offset = stored_offset.clamp(0.0, maximum_offset);
        let target = selected as f32 * ROW_PITCH;
        let y = self.position.value();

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

#[cfg(test)]
#[test]
fn the_launcher_indicator_stays_at_the_bottom_while_rows_scroll() {
    let viewport = 3.0 * ROW_PITCH - ROW_GAP;
    let bottom = viewport - ROW_HEIGHT;
    assert_eq!(selection_offset(bottom, 0.0, viewport), 0.0);

    let next = bottom + ROW_PITCH;
    let offset = selection_offset(next, 0.0, viewport);
    assert_eq!(offset, ROW_PITCH);
    assert_eq!(next - offset, bottom);

    let next = next + ROW_PITCH;
    assert_eq!(next - selection_offset(next, offset, viewport), bottom);
}

struct VisibleResult {
    app: DesktopApp,
    y: f32,
    opacity: f32,
}

impl LauncherUiState {
    fn filter_progress(&self) -> f32 {
        self.filter_motion.as_ref().map_or(1.0, Animation::value)
    }

    fn result_appearance(&self, app: &DesktopApp, y: f32, progress: f32) -> (f32, f32) {
        let previous = self.previous_rows.iter().find(|row| &row.app == app);
        if progress >= 1.0 {
            (y, 1.0)
        } else if let Some(row) = previous {
            (
                row.y + (y - row.y) * progress,
                row.opacity + (1.0 - row.opacity) * progress,
            )
        } else {
            (y, progress)
        }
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
    pub fn open() {
        if !Self::is_open() {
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
        let spring =
            height.get_or_insert_with(|| Spring::new(target, SpringConfig::panel_resize()));
        let config = if target < spring.target() {
            FILTER_SHRINK
        } else {
            SpringConfig::panel_resize()
        };
        spring.set_target_with_config(target, config);
        let sample = spring.sample();
        if !sample.settled {
            amane::request_frame();
        }
        sample.position.clamp(
            PANEL_CHROME_HEIGHT + ROW_HEIGHT - material_space::XS,
            PANEL_HEIGHT,
        )
    }

    fn set_query(query: String) {
        let mut state = LauncherUiState::write();
        let old_needle = state.query.trim().to_lowercase();
        let offset = ScrollArea::offset(SCROLL_ID);
        let apps = Apps::read();
        let first = (offset / ROW_PITCH).floor() as usize;
        let visible = (LIST_HEIGHT / ROW_PITCH).ceil() as usize + 1;
        let progress = state.filter_progress();
        let mut snapshot: Vec<_> = apps
            .list()
            .iter()
            .filter(|app| Self::matches(app, &old_needle))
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
        if progress < 1.0 {
            for row in state.previous_rows.drain(..) {
                let opacity = row.opacity * (1.0 - progress);
                if opacity > 0.02 && !Self::matches(&row.app, &old_needle) {
                    snapshot.push(VisibleResult { opacity, ..row });
                }
            }
        }
        state.previous_rows = snapshot;
        let mut motion = Animation::new(0.0)
            .duration(material::motion::EFFECTS_FAST)
            .easing(amane::Easing::Out);
        motion.to(1.0);
        state.filter_motion = Some(motion);
        state.query = query;
        state.selected = 0;
        state.selection = Mutex::default();
        drop(state);
        ScrollArea::set_offset(SCROLL_ID, 0.0);
    }

    fn matches(app: &DesktopApp, needle: &str) -> bool {
        needle.is_empty()
            || app.name().to_lowercase().contains(needle)
            || app
                .description()
                .is_some_and(|description| description.to_lowercase().contains(needle))
    }

    fn matching_count(query: &str) -> usize {
        let needle = query.trim().to_lowercase();
        Apps::read()
            .list()
            .iter()
            .filter(|app| Self::matches(app, &needle))
            .count()
    }

    fn matching_app(query: &str, index: usize) -> Option<DesktopApp> {
        let needle = query.trim().to_lowercase();
        Apps::read()
            .list()
            .iter()
            .filter(|app| Self::matches(app, &needle))
            .nth(index)
            .cloned()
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
            position: Animation::new(current as f32 * ROW_PITCH)
                .duration(material::motion::EFFECTS_FAST)
                .easing(amane::Easing::Out),
            followed_offset: None,
        });
        motion.followed_offset = Some(ScrollArea::offset(SCROLL_ID));
        motion.position.to(selected as f32 * ROW_PITCH);
    }

    fn launch_selected() {
        let (query, selected) = Self::query_and_selected();
        let Some(app) = Self::matching_app(&query, selected) else {
            return;
        };

        app.launch();
        Self::close();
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

    pub fn panel(theme: ThemeColors, build_app_list: bool, height: f32) -> Rectangle {
        let viewport_height = (height - PANEL_CHROME_HEIGHT).max(ROW_HEIGHT);
        let app_list = if build_app_list {
            Self::results(theme, viewport_height)
        } else {
            Rectangle::new().width(Parent).height(viewport_height)
        };

        // Stack keeps the search background translucent without fading the text.
        let search_background = Rectangle::new()
            .width(Parent)
            .height(Parent)
            .radius(material_shape::CONTROL)
            .fill(theme.button_surface)
            .opacity(SEARCH_BACKGROUND_OPACITY);

        // Focus is requested as soon as the Launcher is shown. The text field
        // also handles the launcher's navigation keys while preserving normal
        // character entry, Left/Right caret movement and Backspace editing.
        let search = TextInput::new(SEARCH_ID)
            .width(Parent)
            .size(material_type::BODY_MEDIUM)
            .color(theme.text)
            .placeholder("Buscar aplicativos, jogos e programas...")
            .on_change(Self::set_query)
            .on_key(Self::handle_search_key);
        let search = if Self::is_open() {
            search.focused()
        } else {
            search
        };

        let search_input = Rectangle::new()
            .width(Parent)
            .height(Parent)
            .padding(material_space::MD)
            .align_child(Start, Center)
            .child(search);

        let search = Rectangle::new()
            .width(Parent)
            .height(SEARCH_HEIGHT)
            .radius(material_shape::CONTROL)
            .clip()
            .child(
                Stack::new(vec![Box::new(search_background), Box::new(search_input)])
                    .width(Parent)
                    .height(Parent),
            );

        // The shared fullscreen SDF paints this surface and connects its lower
        // edge to the bottom frame. This Rectangle only clips and arranges UI.
        Rectangle::new()
            .width(PANEL_WIDTH)
            .height(height)
            .radius(material_shape::PANEL)
            .clip()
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
    fn results(theme: ThemeColors, viewport: f32) -> Rectangle {
        let state = LauncherUiState::read();
        let apps = Apps::read();
        let needle = state.query.trim().to_lowercase();
        let matches: Vec<_> = apps
            .list()
            .iter()
            .filter(|app| Self::matches(app, &needle))
            .collect();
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
            let (y, opacity) = if progress < 1.0 {
                let (position, opacity) =
                    state.result_appearance(matches[selected], y - offset, progress);
                (position + offset, opacity)
            } else {
                (y, 1.0)
            };
            rows.push(Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(ROW_HEIGHT)
                    .radius(material_shape::SMALL)
                    .fill(theme.accent)
                    .opacity(0.18 * opacity)
                    .translate(0.0, y),
            ));
        }
        if count == 0 {
            let message = if needle.is_empty() {
                "Procurando aplicativos instalados..."
            } else {
                "Nenhum aplicativo encontrado para essa busca."
            };
            rows.push(Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(ROW_HEIGHT)
                    .opacity(progress)
                    .align_child(Center, Center)
                    .child(
                        Text::new(message)
                            .size(material_type::BODY_MEDIUM)
                            .color(theme.muted),
                    ),
            ));
        }
        for (index, app) in matches.iter().enumerate().skip(first).take(visible) {
            let (y, opacity) =
                state.result_appearance(app, index as f32 * ROW_PITCH - offset, progress);
            rows.push(Box::new(
                app_row((*app).clone(), theme, true)
                    .translate(0.0, y + offset)
                    .opacity(opacity),
            ));
        }

        let list = ScrollArea::new(
            SCROLL_ID,
            Stack::new(rows).width(Parent).height(content_height),
        )
        .width(Parent)
        .height(viewport);
        let mut layers: Vec<Box<dyn Widget>> = vec![Box::new(list)];
        if progress < 1.0 {
            for row in &state.previous_rows {
                if !Self::matches(&row.app, &needle) {
                    layers.push(Box::new(
                        app_row(row.app.clone(), theme, false)
                            .translate(0.0, row.y)
                            .opacity(row.opacity * (1.0 - progress)),
                    ));
                }
            }
        }
        Rectangle::new()
            .width(Parent)
            .height(viewport)
            .clip()
            .child(Stack::new(layers).width(Parent).height(Parent))
    }
}

fn list_height(count: usize) -> f32 {
    (count as f32 * ROW_PITCH - ROW_GAP).clamp(ROW_HEIGHT, LIST_HEIGHT)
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

fn app_row(app: DesktopApp, theme: ThemeColors, interactive: bool) -> Rectangle {
    let name = compact_name(app.name(), 56);
    let description = app.description().map(str::to_owned);
    let launch_app = app.clone();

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
            .size(material_type::BODY_LARGE)
            .color(theme.text),
    )];

    if let Some(description) = description.filter(|value| !value.trim().is_empty()) {
        text_items.push(Box::new(
            Text::new(compact_name(&description, 84))
                .size(material::type_size::LABEL_MEDIUM)
                .color(theme.muted),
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
        .padding(material_space::SM)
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
        .radius(material_shape::CONTROL)
        .child(content);
    if interactive {
        row.cursor(Pointer).on_click(move |_| {
            launch_app.launch();
            LauncherState::close();
        })
    } else {
        row
    }
}

fn compact_name(name: &str, max_chars: usize) -> String {
    let mut characters = name.chars();
    let visible: String = characters.by_ref().take(max_chars).collect();
    if characters.next().is_some() {
        format!("{visible}…")
    } else {
        visible
    }
}
