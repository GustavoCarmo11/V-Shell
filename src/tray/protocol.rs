use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use amane::{Apps, Argument, Bus, Color, Service, Value};

use super::{Address, MenuEntry, PIXMAP_SIZE, TrayItem};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const DBUS: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
impl Address {
    fn parse(text: &str) -> Option<Self> {
        let split = text.find('/').unwrap_or(text.len());
        let (bus, path) = text.split_at(split);
        if bus.is_empty() {
            return None;
        }
        Some(Self {
            bus: bus.to_owned(),
            path: if path.is_empty() {
                "/StatusNotifierItem"
            } else {
                path
            }
            .to_owned(),
        })
    }
}

#[derive(Default)]
struct Tray(Vec<TrayItem>);

impl Service for Tray {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let bus = Bus::session();
        let host = format!("org.kde.StatusNotifierHost-{}", std::process::id());
        if !bus.own(&host) {
            return;
        }
        let registry = Arc::new(Mutex::new(BTreeMap::new()));
        let mut watching = false;
        let mut watcher_owner = String::new();
        loop {
            let owner = name_owner(bus, WATCHER);
            if owner.is_empty() && !watching {
                let methods = bus.methods(WATCHER_PATH, WATCHER);
                let properties = bus.methods(WATCHER_PATH, PROPERTIES);
                if bus.own(WATCHER) {
                    watching = true;
                    start_watcher(methods, properties, Arc::clone(&registry));
                }
            }
            let addresses = if watching {
                prune_registry(bus, &registry)
            } else {
                if owner != watcher_owner && !owner.is_empty() {
                    bus.call(
                        WATCHER,
                        WATCHER_PATH,
                        WATCHER,
                        "RegisterStatusNotifierHost",
                        &[host.as_str().into()],
                    );
                }
                watcher_owner = owner;
                bus.property(
                    WATCHER,
                    WATCHER_PATH,
                    WATCHER,
                    "RegisteredStatusNotifierItems",
                )
                .list()
                .iter()
                .filter_map(|entry| Address::parse(entry.text()))
                .collect()
            };
            let items: Vec<_> = addresses
                .into_iter()
                .take(64)
                .filter_map(|address| read_item(bus, address))
                .collect();
            if Self::read().0 != items {
                Self::write().0 = items;
            }
            thread::sleep(Duration::from_millis(900));
        }
    }
}

type Registry = Arc<Mutex<BTreeMap<Address, String>>>;

fn name_owner(bus: Bus, name: &str) -> String {
    bus.call(DBUS, DBUS_PATH, DBUS, "GetNameOwner", &[name.into()])
        .text()
        .to_owned()
}

fn registered(registry: &Registry) -> Vec<String> {
    registry
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .keys()
        .map(Address::key)
        .collect()
}

fn prune_registry(bus: Bus, registry: &Registry) -> Vec<Address> {
    let entries = registry.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for (address, owner) in entries {
        if name_owner(bus, &address.bus) != owner {
            registry
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&address);
            bus.emit(
                WATCHER_PATH,
                WATCHER,
                "StatusNotifierItemUnregistered",
                &[address.key().into()],
            );
        }
    }
    registry
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .keys()
        .cloned()
        .collect()
}

fn watcher_properties(registry: &Registry) -> BTreeMap<String, Argument> {
    BTreeMap::from([
        (
            "RegisteredStatusNotifierItems".into(),
            registered(registry).into(),
        ),
        ("IsStatusNotifierHostRegistered".into(), true.into()),
        ("ProtocolVersion".into(), 0_i32.into()),
    ])
}

fn start_watcher(
    methods: impl Iterator<Item = amane::Method> + Send + 'static,
    properties: impl Iterator<Item = amane::Method> + Send + 'static,
    registry: Registry,
) {
    let property_registry = Arc::clone(&registry);
    thread::spawn(move || {
        for call in properties {
            let args = call.arguments();
            if args.first().map(Value::text) != Some(WATCHER) {
                call.reply(&[]);
                continue;
            }
            let values = watcher_properties(&property_registry);
            match call.name() {
                "GetAll" => call.reply(&[Argument::Map(values)]),
                "Get" => {
                    if let Some(value) = args.get(1).and_then(|name| values.get(name.text())) {
                        call.reply(&[Argument::Variant(Box::new(value.clone()))]);
                    } else {
                        call.reply(&[]);
                    }
                }
                _ => call.reply(&[]),
            }
        }
    });
    thread::spawn(move || {
        let bus = Bus::session();
        for call in methods {
            if call.name() == "RegisterStatusNotifierHost" {
                bus.emit(WATCHER_PATH, WATCHER, "StatusNotifierHostRegistered", &[]);
            }
            if call.name() == "RegisterStatusNotifierItem"
                && let Some(owner) = call.sender()
                && let Some(service) = call.arguments().first().map(Value::text)
            {
                let address = if service.starts_with('/') {
                    Address::parse(&format!("{owner}{service}"))
                } else {
                    Address::parse(service).filter(|address| name_owner(bus, &address.bus) == owner)
                };
                if let Some(address) = address {
                    let mut items = registry.lock().unwrap_or_else(|e| e.into_inner());
                    if items.len() < 64 && items.insert(address.clone(), owner).is_none() {
                        drop(items);
                        bus.emit(
                            WATCHER_PATH,
                            WATCHER,
                            "StatusNotifierItemRegistered",
                            &[address.key().into()],
                        );
                    }
                }
            }
            call.reply(&[]);
        }
    });
}

fn read_item(bus: Bus, address: Address) -> Option<TrayItem> {
    let owner = name_owner(bus, &address.bus);
    if owner.is_empty() {
        return None;
    }
    let properties = bus.call(&owner, &address.path, PROPERTIES, "GetAll", &[ITEM.into()]);
    let status = properties.get("Status").text();
    if matches!(properties, Value::Nothing) || status == "Passive" {
        return None;
    }
    let title = [properties.get("Title"), properties.get("Id")]
        .into_iter()
        .map(Value::text)
        .find(|text| !text.is_empty())
        .unwrap_or(&address.bus)
        .to_owned();
    let menu = properties.get("Menu").text();
    let attention = status == "NeedsAttention";
    let mut icon_name = properties
        .get(if attention {
            "AttentionIconName"
        } else {
            "IconName"
        })
        .text();
    if icon_name.is_empty() {
        icon_name = properties.get("IconName").text();
    }
    let pixmap = pixmap(properties.get(if attention {
        "AttentionIconPixmap"
    } else {
        "IconPixmap"
    }));
    Some(TrayItem {
        address,
        owner,
        title,
        menu: (menu.starts_with('/') && !matches!(menu, "/" | "/NO_DBUSMENU"))
            .then(|| menu.to_owned()),
        menu_only: properties.get("ItemIsMenu").bool(),
        icon_file: icon_file(icon_name, properties.get("IconThemePath").text()),
        icon_pixels: Arc::new(pixmap),
    })
}

fn pixmap(value: &Value) -> Vec<Color> {
    let Some((width, height, pixels)) = value
        .list()
        .iter()
        .filter_map(|pixmap| {
            let [width, height, pixels] = pixmap.list() else {
                return None;
            };
            let (width, height) = (width.number() as usize, height.number() as usize);
            (width > 0
                && height > 0
                && width <= 512
                && height <= 512
                && pixels.list().len() == width * height * 4)
                .then_some((width, height, pixels.list()))
        })
        .min_by_key(|(w, h, _)| (*w).max(*h).abs_diff(PIXMAP_SIZE))
    else {
        return Vec::new();
    };
    let scale = width.max(height) as f32 / PIXMAP_SIZE as f32;
    let inset_x = (PIXMAP_SIZE as f32 - width as f32 / scale) * 0.5;
    let inset_y = (PIXMAP_SIZE as f32 - height as f32 / scale) * 0.5;
    (0..PIXMAP_SIZE * PIXMAP_SIZE)
        .map(|index| {
            let x = ((index % PIXMAP_SIZE) as f32 + 0.5 - inset_x) * scale;
            let y = ((index / PIXMAP_SIZE) as f32 + 0.5 - inset_y) * scale;
            if x < 0.0 || y < 0.0 || x >= width as f32 || y >= height as f32 {
                return Color::TRANSPARENT;
            }
            let start = (y as usize * width + x as usize) * 4;
            let argb = &pixels[start..start + 4];
            Color::rgba(
                argb[1].number() as u8,
                argb[2].number() as u8,
                argb[3].number() as u8,
                argb[0].number() as u8,
            )
        })
        .collect()
}

pub fn items() -> Vec<TrayItem> {
    Tray::read().0.clone()
}

fn icon_file(name: &str, theme_path: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let path = std::path::Path::new(name);
    if path.is_absolute() {
        return path.is_file().then(|| path.to_owned());
    }
    let themed = Apps::read()
        .list()
        .iter()
        .find(|app| app.icon() == Some(name))
        .and_then(|app| app.icon_path().map(std::path::Path::to_owned));
    if themed.is_some() {
        return themed;
    }
    if path.file_name()?.to_str()? != name {
        return None;
    }
    let mut dirs = Vec::new();
    if std::path::Path::new(theme_path).is_absolute() {
        dirs.push(PathBuf::from(theme_path));
    }
    let data_dirs =
        std::env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    for root in std::env::split_paths(&data_dirs) {
        dirs.push(root.join("pixmaps"));
        for theme in ["hicolor", "Adwaita"] {
            for size in ["24x24", "22x22", "32x32", "scalable", "symbolic", "48x48"] {
                for category in ["status", "apps", "actions"] {
                    dirs.push(root.join("icons").join(theme).join(size).join(category));
                }
            }
        }
    }
    dirs.into_iter()
        .flat_map(|dir| {
            ["png", "svg"]
                .into_iter()
                .map(move |ext| dir.join(format!("{name}.{ext}")))
        })
        .find(|path| path.is_file())
}

pub(super) fn get_menu(bus: Bus, item: &TrayItem, parent: i32) -> Vec<MenuEntry> {
    let Some(path) = &item.menu else {
        return Vec::new();
    };
    bus.call(&item.owner, path, MENU, "AboutToShow", &[parent.into()]);
    let properties = [
        "visible",
        "enabled",
        "type",
        "label",
        "children-display",
        "toggle-type",
        "toggle-state",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    let layout = bus.call(
        &item.owner,
        path,
        MENU,
        "GetLayout",
        &[parent.into(), 1_i32.into(), properties.into()],
    );
    let Some(node) = layout.list().get(1) else {
        return Vec::new();
    };
    let Some(children) = node.list().get(2) else {
        return Vec::new();
    };
    children
        .list()
        .iter()
        .take(128)
        .filter_map(|child| {
            let [id, props, children] = child.list() else {
                return None;
            };
            if matches!(props.get("visible"), Value::Bool(false)) {
                return None;
            }
            let label = props
                .get("label")
                .text()
                .replace("__", "\u{0001}")
                .replace('_', "")
                .replace('\u{0001}', "_");
            let separator = props.get("type").text() == "separator";
            if label.trim().is_empty() && !separator {
                return None;
            }
            Some(MenuEntry {
                id: id.number() as i32,
                label,
                separator,
                enabled: !matches!(props.get("enabled"), Value::Bool(false)),
                submenu: props.get("children-display").text() == "submenu"
                    || !children.list().is_empty(),
                checked: (!props.get("toggle-type").text().is_empty())
                    .then(|| props.get("toggle-state").number() == 1.0),
            })
        })
        .collect()
}

pub(super) fn click(bus: Bus, item: &TrayItem, id: i32) {
    if let Some(path) = &item.menu {
        bus.call(
            &item.owner,
            path,
            MENU,
            "Event",
            &[
                id.into(),
                "clicked".into(),
                Argument::Variant(Box::new(0_i32.into())),
                0_u32.into(),
            ],
        );
    }
}

pub(super) fn activate(bus: Bus, item: &TrayItem, y: i32) {
    let method = if item.menu_only {
        "ContextMenu"
    } else {
        "Activate"
    };
    bus.call(
        &item.owner,
        &item.address.path,
        ITEM,
        method,
        &[0_i32.into(), y.into()],
    );
}
