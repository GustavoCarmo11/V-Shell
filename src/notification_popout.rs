use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, mpsc};
use std::thread;
use std::time::{Instant, SystemTime};

use amane::{
    Animation, Apps, Button, Center, Column, Easing, Image, InputArea, Monitor, Notification,
    Notifications, Parent, Rectangle, Row, Service, Stack, Start, Text, Weight, Widget, Workspaces,
};

use crate::material::{self, component, icon, interaction, motion, shape, space, type_size};
use crate::motion::ExitFade;
use crate::theme::ThemeColors;

const WIDTH: f32 = 384.0;
const IMAGE_SIZE: f32 = 2.0 * component::ICON;
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_TOASTS: usize = 3;
// Keep one extra row only while a toast leaves a full stack.
const MAX_RENDERED_TOASTS: usize = MAX_TOASTS + 1;

pub struct Popout {
    pub widget: Rectangle,
    pub width: f32,
    pub visible_height: f32,
    pub input: Vec<InputArea>,
}

struct Toast {
    notification: Notification,
    image: Option<PathBuf>,
    expiration_scheduled: bool,
    reveal: Animation<f32>,
    exit_fade: ExitFade,
    open: bool,
}

impl Toast {
    fn new(notification: Notification) -> Self {
        let mut toast = Self {
            image: notification_image(&notification),
            notification,
            expiration_scheduled: false,
            reveal: Animation::new(0.0),
            exit_fade: ExitFade::default(),
            open: false,
        };
        toast.set_open(true);
        toast
    }

    fn update(&mut self, notification: Notification) {
        self.cancel_expiration();
        self.image = notification_image(&notification);
        self.notification = notification;
    }

    fn set_open(&mut self, open: bool) {
        if self.open == open {
            return;
        }
        self.open = open;
        let (duration, easing, target) = if open {
            (motion::EFFECTS_MEDIUM, Easing::InOut, 1.0)
        } else {
            (motion::SPATIAL_DEFAULT, Easing::InOut, 0.0)
        };
        let reveal = self.reveal.value();
        if open && reveal <= 0.001 {
            self.exit_fade = ExitFade::default();
        }
        self.reveal = Animation::new(reveal).duration(duration).easing(easing);
        self.reveal.to(target);
    }

    fn schedule_expiration(&mut self) {
        if self.expiration_scheduled {
            return;
        }
        if let Some(duration) = self.notification.popup_duration() {
            let _ = expiration_worker().send(ExpirationCommand::Schedule(Expiration {
                version: Version::from(&self.notification),
                deadline: Instant::now() + duration,
            }));
        }
        self.expiration_scheduled = true;
    }

    fn cancel_expiration(&mut self) {
        if self.expiration_scheduled && self.notification.popup_duration().is_some() {
            let _ = expiration_worker()
                .send(ExpirationCommand::Cancel(Version::from(&self.notification)));
        }
        self.expiration_scheduled = false;
    }
}

#[derive(Default)]
struct State {
    toasts: Vec<Toast>,
    // The D-Bus worker may still be closing these versions when the next frame draws.
    evicted: HashSet<Version>,
}

impl State {
    fn reconcile(&mut self, pending: &[Version], updates: Vec<Notification>) {
        let mut remaining_exits = MAX_RENDERED_TOASTS - pending.len();
        self.toasts.retain_mut(|toast| {
            let id = toast.notification.id();
            if pending.iter().any(|item| item.id == id) {
                toast.set_open(true);
                return true;
            }
            toast.cancel_expiration();
            toast.set_open(false);
            if remaining_exits == 0 || toast.reveal.value() <= 0.001 {
                return false;
            }
            remaining_exits -= 1;
            true
        });
        for item in updates {
            if let Some(toast) = self
                .toasts
                .iter_mut()
                .find(|toast| toast.notification.id() == item.id())
            {
                toast.update(item);
            } else {
                self.toasts.push(Toast::new(item));
            }
        }
        // Amane assigns increasing IDs and keeps the ID when an app updates a toast.
        self.toasts
            .sort_by_key(|toast| Reverse(toast.notification.id()));
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Version {
    id: u32,
    received: SystemTime,
}

impl From<&Notification> for Version {
    fn from(item: &Notification) -> Self {
        Self {
            id: item.id(),
            received: item.received(),
        }
    }
}

fn mark_overflow(
    pending: impl Iterator<Item = Version> + Clone,
    evicted: &mut HashSet<Version>,
) -> Vec<Version> {
    if !evicted.is_empty() {
        evicted.retain(|version| pending.clone().any(|item| item == *version));
    }
    let overflow = pending
        .clone()
        .filter(|item| !evicted.contains(item))
        .count()
        .saturating_sub(MAX_TOASTS);
    let oldest: Vec<_> = pending
        .filter(|item| !evicted.contains(item))
        .take(overflow)
        .collect();
    evicted.extend(oldest.iter().copied());
    oldest
}

struct Expiration {
    version: Version,
    deadline: Instant,
}

enum ExpirationCommand {
    Schedule(Expiration),
    Cancel(Version),
    Evict(Vec<Version>),
}

fn expiration_worker() -> &'static mpsc::Sender<ExpirationCommand> {
    static SENDER: OnceLock<mpsc::Sender<ExpirationCommand>> = OnceLock::new();
    SENDER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            run_expirations(receiver, |version| {
                Notifications::expire(version.id, version.received)
            });
        });
        sender
    })
}

fn run_expirations(receiver: mpsc::Receiver<ExpirationCommand>, mut expire: impl FnMut(Version)) {
    let mut pending: Vec<Expiration> = Vec::new();
    loop {
        let now = Instant::now();
        pending.retain(|entry| {
            if entry.deadline <= now {
                expire(entry.version);
                false
            } else {
                true
            }
        });
        let next = pending.iter().map(|entry| entry.deadline).min();
        let command = if let Some(deadline) = next {
            match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(command) => command,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match receiver.recv() {
                Ok(command) => command,
                Err(_) => return,
            }
        };
        match command {
            ExpirationCommand::Schedule(entry) => {
                pending.retain(|old| old.version.id != entry.version.id);
                pending.push(entry);
            }
            ExpirationCommand::Cancel(version) => pending.retain(|entry| entry.version != version),
            ExpirationCommand::Evict(versions) => {
                for version in versions {
                    pending.retain(|entry| entry.version != version);
                    expire(version);
                }
            }
        }
    }
}

pub fn panel(theme: ThemeColors, monitor: &Monitor) -> Option<Popout> {
    let workspaces = Workspaces::read();
    if workspaces
        .list()
        .iter()
        .find(|workspace| workspace.focused())
        .and_then(amane::Workspace::output)
        .is_some_and(|output| output != monitor.name)
    {
        return None;
    }
    drop(workspaces);

    let right = monitor.width as f32 - crate::BORDER_SIZE;
    let width = WIDTH.min(right - crate::RAIL_WIDTH);
    if width < WIDTH * 0.5 {
        return None;
    }

    let top = crate::BORDER_SIZE;
    let left = right - width;
    let max_height = (monitor.height as f32 - 2.0 * top).max(0.0);
    STATE.with_borrow_mut(|state| {
        let (pending, updates, overflow) = {
            let notifications = Notifications::read();
            let pending = notifications.list();
            let overflow = mark_overflow(pending.iter().map(Version::from), &mut state.evicted);
            let visible = pending
                .iter()
                .filter(|item| !state.evicted.contains(&Version::from(*item)));
            let shown: Vec<_> = visible.clone().map(Version::from).collect();
            let updates = visible
                .filter(|item| {
                    !state
                        .toasts
                        .iter()
                        .any(|toast| Version::from(&toast.notification) == Version::from(*item))
                })
                .cloned()
                .collect();
            (shown, updates, overflow)
        };
        if !overflow.is_empty() {
            let _ = expiration_worker().send(ExpirationCommand::Evict(overflow));
        }
        state.reconcile(&pending, updates);

        let mut visible_height = 0.0;
        let mut rows: Vec<Box<dyn Widget>> = Vec::new();
        let mut input = Vec::new();
        for toast in &mut state.toasts {
            let reveal = toast.reveal.value();
            if reveal <= 0.001 {
                continue;
            }
            if toast.open && reveal == 1.0 {
                toast.schedule_expiration();
            }
            let (content, height) = notification_content(toast, width, theme, toast.open);
            let row_height = height * reveal;
            let row_top = visible_height;
            visible_height += row_height;
            let row_opacity = toast.exit_fade.opacity(toast.open, false);
            // Clip each slide separately so moving content and its hit targets
            // stay inside its own row while the rest of the stack shifts.
            rows.push(Box::new(
                Rectangle::new()
                    .width(width)
                    .height(row_height)
                    .clip()
                    .translate(0.0, row_top)
                    .child(
                        content
                            .opacity(row_opacity)
                            .translate(0.0, row_height - height),
                    ),
            ));
            if row_top > 0.0 {
                rows.push(Box::new(
                    Rectangle::new()
                        .width(width - 2.0 * space::LG)
                        .height(row_height.min(1.0))
                        .translate(space::LG, row_top)
                        .fill(theme.divider)
                        .opacity(reveal * row_opacity),
                ));
            }
            let bottom = visible_height.min(max_height);
            if toast.open && bottom > row_top {
                let input_top = (top + row_top).floor() as i32;
                input.push(InputArea {
                    x: left.floor() as i32,
                    y: input_top,
                    width: right.ceil() as i32 - left.floor() as i32,
                    height: (top + bottom).ceil() as i32 - input_top,
                });
            }
        }
        let visible_height = visible_height.min(max_height);
        if visible_height <= 0.001 {
            return None;
        }
        let widget = Rectangle::new()
            .width(width)
            .height(visible_height)
            .clip()
            .translate(left, top)
            .child(Stack::new(rows).width(Parent).height(Parent));
        Some(Popout {
            widget,
            width,
            visible_height,
            input,
        })
    })
}

fn notification_image(item: &Notification) -> Option<PathBuf> {
    [item.image(), item.icon()]
        .into_iter()
        .find_map(|source| {
            let path = Path::new(source.strip_prefix("file://").unwrap_or(source));
            path.is_absolute()
                .then(|| path.to_owned())
                .filter(|path| usable_image(path))
        })
        .or_else(|| {
            if item.icon().is_empty() {
                return None;
            }
            let apps = Apps::read();
            apps.list()
                .iter()
                .find(|app| app.icon() == Some(item.icon()))
                .and_then(|app| app.icon_path())
                .filter(|path| usable_image(path))
                .map(Path::to_owned)
        })
}

fn usable_image(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|info| info.is_file() && info.len() <= MAX_IMAGE_BYTES)
}

fn notification_content(
    toast: &Toast,
    width: f32,
    theme: ThemeColors,
    active: bool,
) -> (Rectangle, f32) {
    let item = &toast.notification;
    let id = item.id();
    let text_width = width - 2.0 * (space::LG + space::MD) - IMAGE_SIZE - component::ICON_BUTTON;
    let mut text: Vec<Box<dyn Widget>> = Vec::new();
    if !item.app_name().trim().is_empty() {
        text.push(Box::new(
            Text::new(short_text(item.app_name(), 64))
                .size(type_size::LABEL_MEDIUM)
                .color(theme.accent)
                .elide(),
        ));
    }
    if !item.summary().trim().is_empty() {
        text.push(Box::new(
            Text::new(short_text(item.summary(), 128))
                .size(type_size::TITLE_MEDIUM)
                .weight(Weight::Medium)
                .color(theme.text)
                .elide(),
        ));
    }
    if !item.body().trim().is_empty() {
        let body = Text::new(short_text(item.body(), 512))
            .size(type_size::BODY_MEDIUM)
            .color(theme.text)
            .wrap()
            .elide()
            .max_lines(4);
        text.push(Box::new(
            Rectangle::new()
                .width(Parent)
                .height(body.height_in(text_width))
                .child(body),
        ));
    }

    let image = Rectangle::new()
        .width(IMAGE_SIZE)
        .height(IMAGE_SIZE)
        .radius(shape::MEDIUM)
        .align_child(Center, Center);
    let image = match &toast.image {
        Some(path) => image.fill(crate::image_preview::thumbnail(
            Image::contain(path),
            IMAGE_SIZE,
            IMAGE_SIZE,
        )),
        None => image.fill(theme.secondary_container).child(material::icon(
            icon::NOTIFICATIONS,
            component::ICON,
            theme.on_secondary_container,
        )),
    };
    let close = Rectangle::new()
        .width(Parent)
        .height(component::ICON_BUTTON)
        .align_child(Center, Center)
        .child(material::icon(
            icon::CLOSE,
            component::ICON_COMPACT,
            theme.muted,
        ));
    let close = if active {
        interaction::action(
            close,
            component::ICON_BUTTON,
            format!("notification-close-{id}"),
            action_layer(theme),
            move || {
                Notifications::dismiss(id);
            },
        )
    } else {
        close
    };
    let header = Row::new(vec![
        Box::new(image),
        Box::new(Column::new(text).width(Parent).gap(space::XS).align(Start)),
        Box::new(
            Rectangle::new()
                .width(component::ICON_BUTTON)
                .height(component::ICON_BUTTON)
                .child(close),
        ),
    ])
    .width(Parent)
    .gap(space::MD)
    .align(Start);

    let mut rows: Vec<Box<dyn Widget>> = vec![Box::new(header)];
    if !item.actions().is_empty() {
        let actions = item
            .actions()
            .iter()
            .take(2)
            .enumerate()
            .map(|(index, action)| {
                let button = Rectangle::new()
                    .width(Parent)
                    .height(component::BUTTON_HEIGHT)
                    .radius(shape::FULL)
                    .fill(theme.secondary_container)
                    .padding(space::SM)
                    .align_child(Center, Center)
                    .child(
                        Text::new(short_text(action.label(), 48))
                            .size(type_size::LABEL_LARGE)
                            .color(theme.on_secondary_container)
                            .elide(),
                    );
                let button = if active {
                    let key = action.key().to_owned();
                    interaction::action(
                        button,
                        component::BUTTON_HEIGHT,
                        format!("notification-{id}-{index}"),
                        action_layer(theme),
                        move || {
                            Notifications::invoke(id, &key);
                        },
                    )
                } else {
                    button
                };
                Box::new(button) as Box<dyn Widget>
            })
            .collect();
        rows.push(Box::new(Row::new(actions).width(Parent).gap(space::SM)));
    }
    let column = Column::new(rows).width(Parent).gap(space::SM);
    let amane::Size::Fixed(content_height) = Widget::height(&column) else {
        unreachable!("notification rows have a measured height");
    };
    let height = content_height + 2.0 * space::LG;
    let content = Rectangle::new()
        .width(width)
        .height(height)
        .padding(space::LG)
        .child(column);
    let content = if active {
        content.on_click(move |button| match button {
            Button::Left => Notifications::click(id),
            Button::Right => Notifications::dismiss(id),
            _ => {}
        })
    } else {
        content
    };
    (content, height)
}

fn action_layer(theme: ThemeColors) -> interaction::StateLayer {
    interaction::StateLayer {
        color: theme.text,
        radius: shape::FULL.into(),
    }
}

fn short_text(text: &str, max_chars: usize) -> String {
    text.trim().chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn version(id: u32) -> Version {
        Version {
            id,
            received: SystemTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn fourth_notification_evicts_oldest_and_it_cannot_return_while_closing() {
        let mut evicted = HashSet::new();
        assert!(mark_overflow((1..=3).map(version), &mut evicted).is_empty());
        assert_eq!(
            mark_overflow((1..=4).map(version), &mut evicted),
            [version(1)]
        );
        assert!(mark_overflow([1, 2, 4].into_iter().map(version), &mut evicted).is_empty());
        assert!(evicted.contains(&version(1)));
        assert_eq!(
            mark_overflow((2..=6).map(version), &mut evicted),
            [version(2), version(3)]
        );
        assert_eq!(evicted, HashSet::from([version(2), version(3)]));
    }

    #[test]
    fn two_notifications_expire_independently() {
        let (sender, receiver) = mpsc::channel();
        let (closed, received) = mpsc::channel();
        let start = Instant::now();
        for (id, millis) in [(1, 20), (2, 40)] {
            sender
                .send(ExpirationCommand::Schedule(Expiration {
                    version: version(id),
                    deadline: start + Duration::from_millis(millis),
                }))
                .unwrap();
        }
        let worker = thread::spawn(move || {
            run_expirations(receiver, |version| closed.send(version).unwrap());
        });
        assert_eq!(
            received.recv_timeout(Duration::from_secs(2)).unwrap(),
            version(1)
        );
        assert_eq!(
            received.recv_timeout(Duration::from_secs(2)).unwrap(),
            version(2)
        );
        drop(sender);
        worker.join().unwrap();
    }
}
