mod protocol;
pub use protocol::items;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use amane::{
    Bus, Canvas, Center, Color, Column, Image, InputArea, Monitor, Parent, Path, Pointer,
    Rectangle, Row, ScrollArea, Service, Shape, Start, Text, Widget, request_frame,
};

use crate::material::{self, component, icon, interaction, shape, space, type_size};
use crate::theme::{SurfaceLayer, ThemeColors};

const LEAVE_GRACE: Duration = Duration::from_millis(230);
const PLATE_PAD: f32 = space::XS;
const ROW_HEIGHT: f32 = 28.0;
const GLYPH_SIZE: f32 = 20.0;
const PIXMAP_SIZE: usize = GLYPH_SIZE as usize;
const TRAY_SCROLL: &str = "v-shell-tray-icons";
const MENU_SCROLL: &str = "v-shell-tray-menu";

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
    title: String,
    menu: Option<String>,
    menu_only: bool,
    icon_file: Option<PathBuf>,
    icon_pixels: Arc<Vec<Color>>,
}

pub fn height(items: &[TrayItem], space_available: f32) -> f32 {
    let slots = ((space_available - 2.0 * PLATE_PAD) / ROW_HEIGHT)
        .floor()
        .max(0.0) as usize;
    let visible = items.len().min(slots);
    if visible == 0 {
        0.0
    } else {
        visible as f32 * ROW_HEIGHT + 2.0 * PLATE_PAD
    }
}

fn tray_icon(item: &TrayItem, theme: ThemeColors) -> Box<dyn Widget> {
    if !item.icon_pixels.is_empty() {
        let mut paths: HashMap<[u8; 4], Path> = HashMap::new();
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

pub fn rail(
    items: &[TrayItem],
    output: &str,
    top: f32,
    height: f32,
    theme: ThemeColors,
) -> Rectangle {
    let viewport = height - 2.0 * PLATE_PAD;
    let content_height = items.len() as f32 * ROW_HEIGHT;
    let offset = ScrollArea::offset(TRAY_SCROLL).clamp(0.0, (content_height - viewport).max(0.0));
    let icons = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let output = output.to_owned();
            let item = item.clone();
            let clicked = item.clone();
            let click_output = output.clone();
            let y = top + PLATE_PAD + (index as f32 + 0.5) * ROW_HEIGHT - offset;
            Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(ROW_HEIGHT)
                    .align_child(Center, Center)
                    .child(
                        amane::Stack::new(vec![tray_icon(&item, theme)])
                            .width(GLYPH_SIZE)
                            .height(GLYPH_SIZE),
                    )
                    .cursor(Pointer)
                    .on_hover(move |inside| {
                        if inside {
                            open(&output, &item, y);
                        } else {
                            leave(&output, &item.address);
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
                    }),
            ) as Box<dyn Widget>
        })
        .collect();
    Rectangle::new()
        .width(component::ICON_BUTTON)
        .height(height)
        .radius(shape::CARD)
        .fill(theme.surface(SurfaceLayer::StatusIcons))
        .clip()
        .padding(PLATE_PAD)
        .child(
            ScrollArea::new(
                TRAY_SCROLL,
                Column::new(icons).width(Parent).height(content_height),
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
    entries: Option<Vec<MenuEntry>>,
    generation: u64,
    entered: Instant,
    leave_at: Option<Instant>,
}

#[derive(Default)]
struct MenuState {
    next_generation: u64,
    active: Option<OpenMenu>,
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
                            menu.entries = Some(entries);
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
    let mut state = MenuState::write();
    if let Some(menu) = state.active.as_mut().filter(|menu| {
        menu.output == output && menu.item.address == item.address && menu.item.owner == item.owner
    }) {
        menu.leave_at = None;
        menu.anchor = anchor;
        return;
    }
    state.next_generation = state.next_generation.wrapping_add(1);
    let generation = state.next_generation;
    state.active = Some(OpenMenu {
        output: output.to_owned(),
        item: item.clone(),
        anchor,
        page: Vec::new(),
        entries: item.menu.is_none().then(Vec::new),
        generation,
        entered: Instant::now(),
        leave_at: None,
    });
    drop(state);
    ScrollArea::set_offset(MENU_SCROLL, 0.0);
    if item.menu.is_some() {
        send(Job::Load(item.clone(), 0, generation));
    }
}

fn leave(output: &str, address: &Address) {
    let mut state = MenuState::write();
    if let Some(menu) = state
        .active
        .as_mut()
        .filter(|menu| menu.output == output && &menu.item.address == address)
    {
        menu.leave_at = Some(Instant::now() + LEAVE_GRACE);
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
    activate: impl Fn() + 'static,
) -> Rectangle {
    let height = component::LIST_ITEM_COMPACT;
    let foreground = if enabled { theme.text } else { theme.muted };
    let mut row: Vec<Box<dyn Widget>> = vec![Box::new(
        Text::new(label)
            .size(type_size::BODY_MEDIUM)
            .color(foreground)
            .elide(),
    )];
    if let Some(glyph) = glyph {
        row.push(Box::new(material::icon(
            glyph,
            component::ICON_COMPACT,
            foreground,
        )));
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
    if enabled {
        interaction::action(
            content,
            height,
            key,
            interaction::StateLayer {
                radius: shape::SMALL.into(),
                color: theme.accent,
            },
            activate,
        )
    } else {
        content
    }
}

pub fn popout(
    monitor: &Monitor,
    items: &[TrayItem],
    bar_width: f32,
    theme: ThemeColors,
    blocked: bool,
) -> Option<(Rectangle, InputArea)> {
    let menu = MenuState::read().active.clone()?;
    if menu.output != monitor.name {
        return None;
    }
    if blocked
        || menu
            .leave_at
            .is_some_and(|deadline| Instant::now() >= deadline)
        || !items
            .iter()
            .any(|item| item.address == menu.item.address && item.owner == menu.item.owner)
    {
        MenuState::write().active = None;
        return None;
    }
    if menu.leave_at.is_some() {
        request_frame();
    }
    let key = |id| format!("tray-{}-{}-{id}", menu.item.address.key(), menu.generation);
    let mut rows: Vec<Box<dyn Widget>> = Vec::new();
    let mut rows_height = 0.0;
    let height = component::LIST_ITEM_COMPACT;
    let generation = menu.generation;
    if !menu.page.is_empty() {
        rows.push(Box::new(action_row(
            theme,
            "Voltar".into(),
            None,
            key(i32::MIN),
            true,
            move || page(generation, None),
        )));
        rows_height += height;
    }
    for entry in menu.entries.iter().flatten() {
        if entry.separator {
            rows.push(Box::new(
                Rectangle::new()
                    .width(Parent)
                    .height(space::XS)
                    .align_child(Center, Center)
                    .child(
                        Rectangle::new()
                            .width(Parent)
                            .height(1.0)
                            .fill(theme.divider),
                    ),
            ));
            rows_height += space::XS;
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
        rows.push(Box::new(action_row(
            theme,
            entry.label.clone(),
            glyph,
            key(id),
            entry.enabled,
            move || {
                if submenu {
                    page(generation, Some(id));
                } else {
                    send(Job::Click(item.clone(), id));
                    MenuState::write().active = None;
                }
            },
        )));
        rows_height += height;
    }
    if menu.entries.as_ref().is_none_or(Vec::is_empty) {
        let item = menu.item.clone();
        if item.menu.is_none() {
            let y = menu.anchor as i32;
            rows.push(Box::new(action_row(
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
                move || {
                    send(Job::Activate(item.clone(), y));
                    MenuState::write().active = None;
                },
            )));
        } else {
            let label = if menu.entries.is_none() {
                "Carregando…"
            } else {
                "Nenhuma ação disponível"
            };
            rows.push(Box::new(action_row(
                theme,
                label.into(),
                None,
                key(0),
                false,
                || {},
            )));
        }
        rows_height += height;
    }
    let width = 304.0_f32.min((monitor.width as f32 - bar_width).max(1.0));
    let header = Rectangle::new()
        .width(Parent)
        .height(height)
        .padding(amane::Padding {
            left: space::MD,
            right: space::MD,
            ..Default::default()
        })
        .align_child(Start, Center)
        .child(
            Text::new(menu.item.title.clone())
                .size(type_size::TITLE_MEDIUM)
                .color(theme.text)
                .elide(),
        );
    let viewport = rows_height
        .min(360.0)
        .min((monitor.height as f32 - height - 2.0 * space::SM).max(1.0));
    let panel_height = viewport + height + 2.0 * space::SM;
    let top = (menu.anchor - panel_height * 0.5)
        .clamp(0.0, (monitor.height as f32 - panel_height).max(0.0));
    let output = menu.output;
    let address = menu.item.address;
    let elapsed = menu.entered.elapsed().as_secs_f32();
    let opacity = (elapsed / material::motion::EFFECTS_SHORT.as_secs_f32()).min(1.0);
    if opacity < 1.0 {
        request_frame();
    }
    let widget = Rectangle::new()
        .width(width)
        .height(panel_height)
        .translate(bar_width, top)
        .radius(shape::LARGE)
        .fill(theme.surface(SurfaceLayer::Shell))
        .clip()
        .padding(space::SM)
        .opacity(opacity)
        .on_hover(move |inside| {
            if inside {
                let mut state = MenuState::write();
                if let Some(menu) = state
                    .active
                    .as_mut()
                    .filter(|menu| menu.output == output && menu.item.address == address)
                {
                    menu.leave_at = None;
                }
            } else {
                leave(&output, &address);
            }
        })
        .child(
            Column::new(vec![
                Box::new(header),
                Box::new(
                    ScrollArea::new(
                        MENU_SCROLL,
                        Column::new(rows).width(Parent).height(rows_height),
                    )
                    .width(Parent)
                    .height(viewport),
                ),
            ])
            .width(Parent),
        );
    let input = InputArea {
        x: bar_width.floor() as i32,
        y: top.floor() as i32,
        width: width.ceil() as i32,
        height: (top + panel_height).ceil() as i32 - top.floor() as i32,
    };
    Some((widget, input))
}
