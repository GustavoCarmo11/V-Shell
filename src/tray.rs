mod protocol;
pub use protocol::items;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use amane::{
    Animation, Bus, Canvas, Center, Color, Column, Image, Monitor, Parent, Path, Point, Pointer,
    Rectangle, Row, ScrollArea, Service, Shape, Widget, request_frame,
};

use crate::material::{self, component, icon, interaction, shape, space, type_size};
use crate::motion::{
    Motion, PANEL_HOVER_LEAVE_GRACE, PanelId, Spring, SpringConfig, TRIGGER_HOVER_LEAVE_GRACE,
};
use crate::rail_popout::{self, CONTENT_FADE, Geometry, SECTION_RESIZE, smoothstep};
use crate::theme::{SurfaceLayer, ThemeColors};

const ICON_GAP: f32 = space::XS;
// The rows already include half the gap on either side of each icon.
const PLATE_PAD: f32 = space::XS - ICON_GAP * 0.5;
const ROW_HEIGHT: f32 = 28.0;
const GLYPH_SIZE: f32 = 20.0;
const PIXMAP_SIZE: usize = GLYPH_SIZE as usize;
const TRAY_SCROLL: &str = "v-shell-tray-icons";
const MENU_SCROLL: &str = "v-shell-tray-menu";
const MENU_ACTION_HEIGHT: f32 = component::ICON_COMPACT + 2.0 * space::XS;
const MENU_READY_GRACE: Duration = Duration::from_millis(80);

thread_local! {
    static MENU_POINTER: RefCell<Option<(String, Point)>> = const { RefCell::new(None) };
}

pub fn set_pointer(output: &str, point: Point) {
    MENU_POINTER.with_borrow_mut(|pointer| {
        if let Some((_, position)) = pointer.as_mut().filter(|(owner, _)| owner == output) {
            *position = point;
        } else {
            *pointer = Some((output.to_owned(), point));
        }
    });
}

pub fn clear_pointer() {
    MENU_POINTER.with_borrow_mut(|pointer| *pointer = None);
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Address {
    bus: String,
    path: String,
}

impl Address {
    fn key(&self) -> String {
        format!("{}{}", self.bus, self.path)
    }
}

#[derive(Clone, PartialEq)]
pub struct TrayItem {
    address: Address,
    owner: String,
    menu: Option<String>,
    menu_only: bool,
    icon_file: Option<PathBuf>,
    icon_pixels: Arc<Vec<Color>>,
}

struct IconFade {
    item: TrayItem,
    reveal: Animation<f32>,
}

#[derive(Clone)]
pub struct Icon {
    item: TrayItem,
    reveal: f32,
    present: bool,
}

impl Icon {
    fn height(&self) -> f32 {
        (ROW_HEIGHT + ICON_GAP) * smoothstep(self.reveal * 2.0)
    }

    fn opacity(&self) -> f32 {
        // The row already fits the whole glyph when it starts fading in,
        // and the reverse transition fades it out before clipping can occur.
        smoothstep((self.reveal - 0.4) / 0.6)
    }
}

pub fn icons(items: &[TrayItem]) -> Vec<Icon> {
    thread_local! {
        static ICONS: RefCell<Vec<IconFade>> = const { RefCell::new(Vec::new()) };
    }
    let same = |a: &TrayItem, b: &TrayItem| a.address == b.address && a.owner == b.owner;
    ICONS.with_borrow_mut(|fades| {
        for item in items {
            if let Some(fade) = fades.iter_mut().find(|fade| same(&fade.item, item)) {
                fade.item = item.clone();
            } else {
                fades.push(IconFade {
                    item: item.clone(),
                    reveal: Animation::new(0.0)
                        .duration(material::motion::EFFECTS_MEDIUM)
                        .easing(amane::Easing::Linear),
                });
            }
        }
        let mut icons = Vec::with_capacity(fades.len());
        fades.retain_mut(|fade| {
            let present = items.iter().any(|item| same(&fade.item, item));
            fade.reveal.to(if present { 1.0 } else { 0.0 });
            let reveal = fade.reveal.value();
            if reveal > 0.0 {
                icons.push(Icon {
                    item: fade.item.clone(),
                    reveal,
                    present,
                });
            }
            present || reveal > 0.0
        });
        icons
    })
}

pub fn visibility(icons: &[Icon]) -> f32 {
    icons.iter().map(|icon| icon.reveal).fold(0.0, f32::max)
}

pub fn height(icons: &[Icon], space_available: f32) -> f32 {
    let content_height = icons.iter().map(Icon::height).sum::<f32>();
    let padding = 2.0 * PLATE_PAD * visibility(icons);
    (content_height + padding).min(space_available.max(0.0))
}

fn tray_icon(item: &TrayItem, theme: ThemeColors) -> Box<dyn Widget> {
    if !item.icon_pixels.is_empty() {
        // Stable paint order lets Amane reuse the icon's rendered scene.
        let mut paths: BTreeMap<[u8; 4], Path> = BTreeMap::new();
        for (i, color) in item
            .icon_pixels
            .iter()
            .enumerate()
            .filter(|(_, c)| c.alpha() > 0)
        {
            let x = (i % PIXMAP_SIZE) as f32;
            let y = (i / PIXMAP_SIZE) as f32;
            let key = [color.red(), color.green(), color.blue(), color.alpha()];
            let path = paths.entry(key).or_default();
            *path = std::mem::take(path)
                .move_to(x, y)
                .line_to(x + 1.0, y)
                .line_to(x + 1.0, y + 1.0)
                .line_to(x, y + 1.0)
                .close();
        }
        let shapes = paths
            .into_iter()
            .map(|([r, g, b, a], path)| {
                Box::new(path.fill(Color::rgba(r, g, b, a))) as Box<dyn Shape>
            })
            .collect();
        Box::new(
            Canvas::new()
                .width(GLYPH_SIZE)
                .height(GLYPH_SIZE)
                .shapes(shapes),
        )
    } else if let Some(file) = &item.icon_file {
        Box::new(Rectangle::new().width(GLYPH_SIZE).height(GLYPH_SIZE).fill(
            crate::image_preview::thumbnail(Image::contain(file.clone()), GLYPH_SIZE, GLYPH_SIZE),
        ))
    } else {
        Box::new(material::icon(icon::EXPAND_MORE, GLYPH_SIZE, theme.accent))
    }
}

pub fn rail(icons: &[Icon], output: &str, top: f32, height: f32, theme: ThemeColors) -> Rectangle {
    let edge = visibility(icons);
    let fill = theme.surface(SurfaceLayer::TrayIcons);
    let pad = (PLATE_PAD * edge).min(height * 0.5);
    let viewport = height - 2.0 * pad;
    let content_height = icons.iter().map(Icon::height).sum::<f32>();
    let offset = ScrollArea::offset(TRAY_SCROLL).clamp(0.0, (content_height - viewport).max(0.0));
    let mut next_y = top + pad - offset;
    let rows = icons
        .iter()
        .map(|icon| {
            let height = icon.height();
            let y = next_y + height * 0.5;
            next_y += height;
            let content = Rectangle::new()
                .width(Parent)
                .height(height)
                .align_child(Center, Center)
                .child(
                    Rectangle::new()
                        .width(GLYPH_SIZE)
                        .height(GLYPH_SIZE)
                        .opacity(icon.opacity())
                        .child(amane::Stack::new(vec![tray_icon(&icon.item, theme)])),
                );
            let row = if icon.present && icon.opacity() > 0.15 {
                let output = output.to_owned();
                let item = icon.item.clone();
                let clicked = item.clone();
                let click_output = output.clone();
                content
                    .cursor(Pointer)
                    .on_hover(move |inside| {
                        if inside {
                            open(&output, &item, y);
                        } else {
                            leave(&output, &item.address, true);
                        }
                    })
                    .on_click(move |button| {
                        if button == amane::Button::Left {
                            if clicked.menu_only {
                                open(&click_output, &clicked, y);
                            } else {
                                send(Job::Activate(clicked.clone(), y as i32));
                            }
                        }
                    })
            } else {
                content
            };
            Box::new(row) as Box<dyn Widget>
        })
        .collect();
    Rectangle::new()
        .width(component::ICON_BUTTON)
        .height(height)
        .radius(shape::CARD)
        .fill(Color::rgba(
            fill.red(),
            fill.green(),
            fill.blue(),
            (f32::from(fill.alpha()) * edge).round() as u8,
        ))
        .clip()
        .padding(pad)
        .child(
            ScrollArea::new(
                TRAY_SCROLL,
                Column::new(rows).width(Parent).height(content_height),
            )
            .width(Parent)
            .height(viewport),
        )
}

#[derive(Clone)]
struct MenuEntry {
    id: i32,
    label: String,
    enabled: bool,
    submenu: bool,
    checked: Option<bool>,
    separator: bool,
}

#[derive(Clone)]
struct OpenMenu {
    output: String,
    item: TrayItem,
    anchor: f32,
    page: Vec<i32>,
    entries: Option<Arc<[MenuEntry]>>,
    open_deadline: Option<Instant>,
    generation: u64,
    trigger_hovered: bool,
}

impl OpenMenu {
    fn waiting_to_open(&self, now: Instant) -> bool {
        self.entries.is_none() && self.open_deadline.is_some_and(|deadline| now < deadline)
    }
}

#[derive(Default)]
struct MenuState {
    next_generation: u64,
    active: Option<OpenMenu>,
    previous: Option<(OpenMenu, Instant)>,
}

impl Service for MenuState {
    fn new() -> Self {
        Self::default()
    }
    fn listen() {}
}

enum Job {
    Load(TrayItem, i32, u64),
    Click(TrayItem, i32),
    Activate(TrayItem, i32),
}

fn send(job: Job) {
    static WORKER: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (sender, jobs) = mpsc::channel();
        thread::spawn(move || {
            let bus = Bus::session();
            for job in jobs {
                match job {
                    Job::Load(item, parent, generation) => {
                        if !MenuState::read()
                            .active
                            .as_ref()
                            .is_some_and(|menu| menu.generation == generation)
                        {
                            continue;
                        }
                        let entries = protocol::get_menu(bus, &item, parent);
                        let mut state = MenuState::write();
                        if let Some(menu) = state
                            .active
                            .as_mut()
                            .filter(|menu| menu.generation == generation)
                        {
                            menu.entries = Some(entries.into());
                        }
                    }
                    Job::Click(item, id) => protocol::click(bus, &item, id),
                    Job::Activate(item, y) => protocol::activate(bus, &item, y),
                }
            }
        });
        sender
    });
    let _ = worker.send(job);
}

fn open(output: &str, item: &TrayItem, anchor: f32) {
    if crate::launcher::LauncherState::is_open() || crate::right_panels::power_is_open() {
        return;
    }
    clear_pointer();
    let mut state = MenuState::write();
    if let Some(menu) = state.active.as_mut().filter(|menu| {
        menu.output == output && menu.item.address == item.address && menu.item.owner == item.owner
    }) {
        menu.trigger_hovered = true;
        menu.anchor = anchor;
        let opening_deferred = menu.open_deadline.is_some();
        drop(state);
        if !opening_deferred {
            Motion::open(PanelId::Tray);
        }
        return;
    }
    state.next_generation = state.next_generation.wrapping_add(1);
    let generation = state.next_generation;
    let opening_deferred = item.menu.is_some()
        && state
            .active
            .as_ref()
            .is_none_or(|menu| menu.output != output || menu.open_deadline.is_some());
    state.previous = state
        .active
        .take()
        .filter(|menu| menu.output == output && Motion::is_open(PanelId::Tray))
        .map(|menu| (menu, Instant::now()));
    state.active = Some(OpenMenu {
        output: output.to_owned(),
        item: item.clone(),
        anchor,
        page: Vec::new(),
        entries: item.menu.is_none().then(Arc::default),
        open_deadline: opening_deferred.then(|| Instant::now() + MENU_READY_GRACE),
        generation,
        trigger_hovered: true,
    });
    drop(state);
    if !opening_deferred {
        Motion::open(PanelId::Tray);
    }
    ScrollArea::set_offset(MENU_SCROLL, 0.0);
    if item.menu.is_some() {
        send(Job::Load(item.clone(), 0, generation));
    }
}

fn leave(output: &str, address: &Address, from_icon: bool) {
    let mut state = MenuState::write();
    let Some(menu) = state
        .active
        .as_mut()
        .filter(|menu| menu.output == output && &menu.item.address == address)
    else {
        return;
    };
    if from_icon {
        menu.trigger_hovered = false;
    }
    if !menu.trigger_hovered {
        Motion::schedule_close(
            PanelId::Tray,
            if from_icon {
                TRIGGER_HOVER_LEAVE_GRACE
            } else {
                PANEL_HOVER_LEAVE_GRACE
            },
        );
    }
}

fn close(generation: u64) {
    if MenuState::read()
        .active
        .as_ref()
        .is_some_and(|menu| menu.generation == generation)
    {
        Motion::close(PanelId::Tray);
    }
}

fn page(generation: u64, submenu: Option<i32>) {
    let mut state = MenuState::write();
    let Some(menu) = state
        .active
        .as_mut()
        .filter(|menu| menu.generation == generation)
    else {
        return;
    };
    if let Some(id) = submenu {
        menu.page.push(id);
    } else {
        menu.page.pop();
    }
    let parent = menu.page.last().copied().unwrap_or(0);
    let item = menu.item.clone();
    state.next_generation = state.next_generation.wrapping_add(1);
    let next = state.next_generation;
    if let Some(menu) = state.active.as_mut() {
        menu.generation = next;
        menu.entries = None;
    }
    drop(state);
    ScrollArea::set_offset(MENU_SCROLL, 0.0);
    send(Job::Load(item, parent, next));
}

fn action_row(
    theme: ThemeColors,
    label: String,
    glyph: Option<&'static str>,
    key: String,
    enabled: bool,
    interactive: bool,
    activate: impl Fn() + 'static,
) -> MenuRow {
    let height = MENU_ACTION_HEIGHT;
    let foreground = if enabled { theme.text } else { theme.muted };
    let mut row: Vec<Box<dyn Widget>> = vec![Box::new(
        rail_popout::label(
            label.replace(['\n', '\r'], " "),
            foreground,
            type_size::BODY_MEDIUM,
        )
        .elide(),
    )];
    if let Some(glyph) = glyph {
        row.push(Box::new(
            Rectangle::new()
                .width(component::ICON_COMPACT)
                .height(Parent)
                .align_child(Center, Center)
                .child(material::icon(glyph, component::ICON_COMPACT, foreground)),
        ));
    }
    let content = Rectangle::new()
        .width(Parent)
        .height(height)
        .padding(amane::Padding {
            left: space::MD,
            right: space::MD,
            ..Default::default()
        })
        .child(
            Row::new(row)
                .width(Parent)
                .height(Parent)
                .gap(space::SM)
                .align(Center),
        );
    MenuRow {
        content,
        height,
        action: (enabled && interactive).then(|| MenuAction {
            key,
            activate: Box::new(activate),
        }),
    }
}

pub fn popout(
    monitor: &Monitor,
    items: &[TrayItem],
    theme: ThemeColors,
    blocked: bool,
) -> Option<(Rectangle, Geometry)> {
    let state = MenuState::read();
    let menu = state.active.clone()?;
    let previous = state.previous.as_ref().and_then(|(menu, changed)| {
        let progress = changed.elapsed().as_secs_f32() / CONTENT_FADE.as_secs_f32();
        (progress < 1.0).then(|| (menu.clone(), smoothstep(progress)))
    });
    drop(state);
    if menu.output != monitor.name {
        return None;
    }
    let item_present = items
        .iter()
        .any(|item| item.address == menu.item.address && item.owner == menu.item.owner);
    if menu.open_deadline.is_some() {
        if blocked || !item_present || !menu.trigger_hovered {
            clear_menu();
            return None;
        }
        if menu.waiting_to_open(Instant::now()) {
            request_frame();
            return None;
        }
        if let Some(active) = MenuState::write().active.as_mut() {
            active.open_deadline = None;
        }
        Motion::open(PanelId::Tray);
    }
    let width = 320.0_f32.min((monitor.width as f32 - crate::RAIL_WIDTH).max(40.0));
    let motion = rail_popout::sample(PanelId::Tray);
    if !motion.is_open && motion.settled {
        clear_menu();
        return None;
    }
    if motion.is_open && (blocked || !item_present) {
        Motion::close(PanelId::Tray);
    }
    let interactive = motion.is_open && !blocked && item_present;
    let screen_height = monitor.height as f32;
    let incoming = menu_content(&menu, theme, interactive);
    let frame = crate::BORDER_SIZE;
    let maximum_height = (screen_height - 2.0 * frame).max(1.0);
    let (height, center_y) = menu_size(
        incoming.height().min(maximum_height),
        menu.anchor,
        menu.entries.is_none(),
    );
    let stretch = motion.deformation.sy.abs().max(1.0);
    let skew = motion.deformation.ky.abs() * width;
    let panel_height = height.min(((maximum_height - skew) / stretch).max(1.0));
    let extent = (panel_height * stretch + skew) * 0.5;
    let min_center = (frame + extent).min(screen_height * 0.5);
    let top = center_y.clamp(min_center, screen_height - min_center) - panel_height * 0.5;
    let geometry = Geometry::new(motion, width, panel_height, top);
    let pointer = MENU_POINTER.with_borrow(|pointer| {
        let (_, point) = pointer
            .as_ref()
            .filter(|(owner, _)| owner == &menu.output)?;
        geometry.content_point(*point, width)
    });
    let incoming = incoming.view(
        width,
        panel_height,
        interactive,
        ScrollArea::offset(MENU_SCROLL),
        pointer,
        theme.accent,
    );
    let mut layers: Vec<Box<dyn Widget>> = Vec::new();
    if let Some((previous, fade)) = previous {
        request_frame();
        let outgoing = menu_content(&previous, theme, false).view(
            width,
            panel_height,
            false,
            0.0,
            None,
            theme.accent,
        );
        layers.push(Box::new(outgoing.opacity(1.0 - fade)));
        layers.push(Box::new(incoming.opacity(fade)));
    } else {
        layers.push(Box::new(incoming));
    }
    let panel = Rectangle::new()
        .width(width)
        .height(panel_height)
        .opacity(motion.content_opacity)
        .child(amane::Stack::new(layers).width(Parent).height(Parent));
    let output = menu.output;
    let address = menu.item.address;
    let viewport = geometry.viewport(panel);
    let widget = if interactive {
        viewport.on_hover(move |inside| {
            if inside && Motion::is_open(PanelId::Tray) {
                Motion::cancel_scheduled_close(PanelId::Tray);
            } else if !inside {
                leave(&output, &address, false);
            }
        })
    } else {
        viewport
    };
    Some((Geometry::clip_to_rail(widget), geometry))
}

fn clear_menu() {
    let mut state = MenuState::write();
    state.active = None;
    state.previous = None;
    MENU_SIZE.with_borrow_mut(|size| *size = None);
}

fn menu_content(menu: &OpenMenu, theme: ThemeColors, interactive: bool) -> MenuContent {
    let key = |id| format!("tray-{}-{}-{id}", menu.item.address.key(), menu.generation);
    let mut rows = Vec::new();
    let generation = menu.generation;
    if !menu.page.is_empty() {
        rows.push(action_row(
            theme,
            "Voltar".into(),
            None,
            key(i32::MIN),
            true,
            interactive,
            move || page(generation, None),
        ));
    }
    for entry in menu.entries.as_deref().unwrap_or_default() {
        if entry.separator {
            rows.push(MenuRow {
                content: Rectangle::new()
                    .width(Parent)
                    .height(space::XS)
                    .align_child(Center, Center)
                    .child(
                        Rectangle::new()
                            .width(Parent)
                            .height(1.0)
                            .fill(theme.divider),
                    ),
                height: space::XS,
                action: None,
            });
            continue;
        }
        let id = entry.id;
        let submenu = entry.submenu;
        let item = menu.item.clone();
        let glyph = if submenu {
            Some(icon::CHEVRON_RIGHT)
        } else {
            entry.checked.map(|checked| {
                if checked {
                    icon::CHECK
                } else {
                    icon::RADIO_UNCHECKED
                }
            })
        };
        rows.push(action_row(
            theme,
            entry.label.clone(),
            glyph,
            key(id),
            entry.enabled,
            interactive,
            move || {
                if !Motion::is_open(PanelId::Tray) {
                    return;
                }
                if submenu {
                    page(generation, Some(id));
                } else {
                    send(Job::Click(item.clone(), id));
                    close(generation);
                }
            },
        ));
    }
    if menu.entries.as_deref().unwrap_or_default().is_empty() {
        let item = menu.item.clone();
        if item.menu.is_none() {
            let y = menu.anchor as i32;
            rows.push(action_row(
                theme,
                if item.menu_only {
                    "Abrir menu"
                } else {
                    "Abrir aplicativo"
                }
                .into(),
                None,
                key(0),
                true,
                interactive,
                move || {
                    if !Motion::is_open(PanelId::Tray) {
                        return;
                    }
                    send(Job::Activate(item.clone(), y));
                    close(generation);
                },
            ));
        } else {
            let label = if menu.entries.is_none() {
                "Carregando…"
            } else {
                "Nenhuma ação disponível"
            };
            rows.push(action_row(
                theme,
                label.into(),
                None,
                key(0),
                false,
                interactive,
                || {},
            ));
        }
    }
    MenuContent::new(rows)
}

struct MenuAction {
    key: String,
    activate: Box<dyn Fn()>,
}

struct MenuRow {
    content: Rectangle,
    height: f32,
    action: Option<MenuAction>,
}

struct MenuContent {
    rows: Vec<MenuRow>,
    rows_height: f32,
}

impl MenuContent {
    const EDGE_PADDING: f32 = space::LG;

    fn new(rows: Vec<MenuRow>) -> Self {
        let rows_height = rows.iter().map(|row| row.height).sum();
        Self { rows, rows_height }
    }

    fn height(&self) -> f32 {
        self.rows_height + 2.0 * Self::EDGE_PADDING
    }

    fn viewport_height(&self, height: f32) -> f32 {
        self.rows_height
            .min((height - 2.0 * Self::EDGE_PADDING).max(0.0))
    }

    fn view(
        self,
        width: f32,
        height: f32,
        interactive: bool,
        scroll_offset: f32,
        pointer: Option<Point>,
        accent: Color,
    ) -> Rectangle {
        let viewport = self.viewport_height(height);
        let offset = scroll_offset.clamp(0.0, self.rows_height - viewport);
        let hovered = self.hovered_row(width, viewport, offset, pointer);
        let rows = self
            .rows
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let hover_height = row.hover_height();
                let content = if let Some(action) = row.action {
                    interaction::action_with_hover(
                        row.content,
                        row.height,
                        hover_height,
                        action.key,
                        interaction::StateLayer {
                            radius: shape::SMALL.into(),
                            color: accent,
                        },
                        Some(index) == hovered,
                        action.activate,
                    )
                } else {
                    row.content
                };
                Box::new(content) as Box<dyn Widget>
            })
            .collect();
        let rows = Column::new(rows).width(Parent).height(self.rows_height);
        let panel = Rectangle::new()
            .width(width)
            .height(height)
            .padding(amane::Padding {
                top: Self::EDGE_PADDING,
                bottom: Self::EDGE_PADDING,
                left: space::SM,
                right: space::SM,
            });
        if interactive {
            panel.child(
                ScrollArea::new(MENU_SCROLL, rows)
                    .width(Parent)
                    .height(viewport),
            )
        } else {
            panel.child(
                Rectangle::new()
                    .width(Parent)
                    .height(viewport)
                    .clip()
                    .child(
                        Rectangle::new()
                            .width(Parent)
                            .height(self.rows_height)
                            .translate(0.0, -offset)
                            .child(rows),
                    ),
            )
        }
    }

    fn hovered_row(
        &self,
        width: f32,
        viewport: f32,
        offset: f32,
        pointer: Option<Point>,
    ) -> Option<usize> {
        let point = pointer?;
        let y = point.y - Self::EDGE_PADDING;
        if !(space::SM..width - space::SM).contains(&point.x) || !(0.0..viewport).contains(&y) {
            return None;
        }
        let mut top = 0.0;
        self.rows.iter().position(|row| {
            let bottom = top + row.height;
            let inset = (row.height - row.hover_height()) * 0.5;
            let hit = row.action.is_some() && (top + inset..bottom - inset).contains(&(y + offset));
            top = bottom;
            hit
        })
    }
}

impl MenuRow {
    fn hover_height(&self) -> f32 {
        (self.height - 2.0 * space::XS).max(0.0)
    }
}

#[cfg(test)]
fn test_item() -> TrayItem {
    TrayItem {
        address: Address {
            bus: String::new(),
            path: String::new(),
        },
        owner: String::new(),
        menu: None,
        menu_only: false,
        icon_file: None,
        icon_pixels: Arc::default(),
    }
}

#[cfg(test)]
#[test]
fn tray_opens_when_the_menu_arrives_or_the_short_wait_expires() {
    let now = Instant::now();
    let deadline = now + MENU_READY_GRACE;
    let mut menu = OpenMenu {
        output: String::new(),
        item: test_item(),
        anchor: 400.0,
        page: Vec::new(),
        entries: None,
        open_deadline: Some(deadline),
        generation: 1,
        trigger_hovered: true,
    };

    assert!(menu.waiting_to_open(now));
    assert!(!menu.waiting_to_open(deadline));
    menu.entries = Some(Arc::default());
    assert!(!menu.waiting_to_open(now));
}

#[cfg(test)]
#[test]
fn tray_loading_does_not_shrink_an_open_menu() {
    assert_eq!(menu_size(320.0, 400.0, false), (320.0, 400.0));
    assert_eq!(menu_size(44.0, 400.0, true), (320.0, 400.0));
}

#[cfg(test)]
#[test]
fn tray_icons_fade_only_when_the_row_can_display_the_whole_icon() {
    let mut icon = Icon {
        item: test_item(),
        reveal: 0.0,
        present: true,
    };
    assert_eq!(icon.opacity(), 0.0);
    assert_eq!(icon.height(), 0.0);
    icon.reveal = 0.4;
    assert_eq!(icon.opacity(), 0.0);
    assert!(icon.height() >= GLYPH_SIZE);
    icon.reveal = 0.7;
    assert!((0.0..1.0).contains(&icon.opacity()) && icon.opacity() > 0.0);
    assert_eq!(icon.height(), ROW_HEIGHT + ICON_GAP);
    icon.reveal = 1.0;
    assert_eq!(icon.opacity(), 1.0);
}

#[cfg(test)]
#[test]
fn tray_height_tracks_available_space_between_row_boundaries() {
    let icon = Icon {
        item: test_item(),
        reveal: 1.0,
        present: true,
    };
    let boundary = ROW_HEIGHT + 2.0 * space::XS;
    assert_eq!(height(std::slice::from_ref(&icon), f32::MAX), boundary);
    let icons = [icon.clone(), icon];
    assert_eq!(height(&icons, f32::MAX), boundary + ROW_HEIGHT + ICON_GAP);
    assert_eq!(height(&icons, boundary - 0.5), boundary - 0.5);
    assert_eq!(height(&icons, boundary + 0.5), boundary + 0.5);
}

#[cfg(test)]
#[test]
fn tray_includes_the_last_action_when_the_full_menu_fits() {
    let rows = (0..10)
        .flat_map(|index| {
            let separator = (index == 3 || index == 8).then(|| test_menu_row(space::XS, false));
            separator
                .into_iter()
                .chain([test_menu_row(MENU_ACTION_HEIGHT, true)])
        })
        .collect();
    let menu = MenuContent::new(rows);
    let rows_height = 10.0 * MENU_ACTION_HEIGHT + 2.0 * space::XS;
    assert_eq!(menu.height(), rows_height + 2.0 * space::LG);
    assert_eq!(menu.viewport_height(menu.height()), rows_height);
    let short_height = menu.height() - MENU_ACTION_HEIGHT;
    assert_eq!(
        menu.viewport_height(short_height),
        rows_height - MENU_ACTION_HEIGHT
    );
    assert_eq!(menu.rows.len(), 12);
}

#[cfg(test)]
fn test_menu_row(height: f32, enabled: bool) -> MenuRow {
    MenuRow {
        content: Rectangle::new().width(Parent).height(height),
        height,
        action: enabled.then(|| MenuAction {
            key: String::new(),
            activate: Box::new(|| {}),
        }),
    }
}

#[cfg(test)]
#[test]
fn tray_hover_respects_padding_separators_and_scroll() {
    let menu = MenuContent::new(vec![
        test_menu_row(28.0, true),
        test_menu_row(4.0, false),
        test_menu_row(28.0, true),
    ]);
    let hit = |x, y, offset| menu.hovered_row(320.0, 28.0, offset, Some(Point { x, y }));
    let top = MenuContent::EDGE_PADDING;
    assert_eq!(hit(50.0, top - 1.0, 0.0), None);
    assert_eq!(hit(space::SM - 1.0, top + 2.0, 0.0), None);
    assert_eq!(hit(50.0, top + 2.0, 0.0), None);
    assert_eq!(hit(50.0, top + 8.0, 0.0), Some(0));
    assert_eq!(hit(50.0, top + 26.0, 0.0), None);
    assert_eq!(hit(50.0, top + 28.0, 0.0), None);
    assert_eq!(hit(50.0, top + 2.0, 28.0), None);
    assert_eq!(hit(50.0, top + 8.0, 32.0), Some(2));
}

thread_local! {
    static MENU_SIZE: RefCell<Option<(Spring, Spring)>> = const { RefCell::new(None) };
}

fn menu_size(height: f32, anchor: f32, loading: bool) -> (f32, f32) {
    MENU_SIZE.with_borrow_mut(|size| {
        let (height_spring, anchor_spring) = size.get_or_insert_with(|| {
            (
                Spring::new(height, SECTION_RESIZE),
                Spring::new(anchor, SpringConfig::panel_resize()),
            )
        });
        // A loading label must not shrink the already-visible menu.
        if !loading {
            height_spring.set_target(height);
        }
        anchor_spring.set_target(anchor);
        let height = height_spring.sample();
        let anchor = anchor_spring.sample();
        if !height.settled || !anchor.settled {
            request_frame();
        }
        (height.position.max(1.0), anchor.position)
    })
}
