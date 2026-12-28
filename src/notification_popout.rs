use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, mpsc};
use std::thread;
use std::time::{Instant, SystemTime};

use amane::{
    Animation, Apps, Button, Center, Column, Easing, Image, InputArea, Monitor, Notification,
    Notifications, Parent, Rectangle, Row, Service, Start, Text, Weight, Widget, Workspaces,
};

use crate::material::{self, component, icon, interaction, motion, shape, space, type_size};
use crate::motion::ExitFade;
use crate::theme::ThemeColors;

const WIDTH: f32 = 384.0;
const IMAGE_SIZE: f32 = 2.0 * component::ICON;
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;

pub struct Popout {
    pub widget: Rectangle,
    pub width: f32,
    pub visible_height: f32,
    pub input: Option<InputArea>,
}

struct Toast {
    notification: Notification,
    image: Option<PathBuf>,
    expiration_scheduled: bool,
}

struct State {
    toast: Option<Toast>,
    reveal: Animation<f32>,
    exit_fade: ExitFade,
    open: bool,
}

impl State {
    fn set_open(&mut self, open: bool) {
        if self.open == open {
            return;
        }
        self.open = open;
        let (duration, easing, target) = if open {
            (motion::EFFECTS_SHORT, Easing::Out, 1.0)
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
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        toast: None,
        reveal: Animation::new(0.0),
        exit_fade: ExitFade::default(),
        open: false,
    });
}

struct Expiration {
    id: u32,
    received: SystemTime,
    deadline: Instant,
}

fn schedule_expiration(notification: &Notification) {
    static SENDER: OnceLock<mpsc::Sender<Option<Expiration>>> = OnceLock::new();
    let sender = SENDER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<Option<Expiration>>();
        thread::spawn(move || {
            let mut next: Option<Expiration> = None;
            loop {
                let Some(expiration) = next.take() else {
                    match receiver.recv() {
                        Ok(new) => next = new,
                        Err(_) => return,
                    }
                    continue;
                };
                match receiver.recv_timeout(
                    expiration
                        .deadline
                        .saturating_duration_since(Instant::now()),
                ) {
                    Ok(new) => next = new,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        Notifications::expire(expiration.id, expiration.received);
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        sender
    });
    let _ = sender.send(notification.popup_duration().map(|duration| Expiration {
        id: notification.id(),
        received: notification.received(),
        deadline: Instant::now() + duration,
    }));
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

    let notifications = Notifications::read();
    STATE.with_borrow_mut(|state| {
        let pending = notifications.list();
        if pending.is_empty() && state.reveal.value() == 0.0 {
            state.toast = None;
        }
        // New notifications should be visible even when the previous one is persistent.
        let current = pending
            .iter()
            .max_by_key(|item| (item.received(), item.id()));
        let new_item = current
            .filter(|item| {
                state.toast.as_ref().is_none_or(|toast| {
                    item.id() != toast.notification.id()
                        || item.received() != toast.notification.received()
                })
            })
            .cloned();
        let active = current.is_some();
        // Let D-Bus publish new notifications while icons and text are prepared.
        drop(notifications);
        state.set_open(active);
        if let Some(item) = new_item {
            state.toast = Some(Toast {
                image: notification_image(&item),
                notification: item,
                expiration_scheduled: false,
            });
        }
        let reveal = state.reveal.value();
        let content_opacity = state.exit_fade.opacity(active, reveal <= 0.001);
        let toast = state.toast.as_mut()?;
        if active && reveal == 1.0 && !toast.expiration_scheduled {
            schedule_expiration(&toast.notification);
            toast.expiration_scheduled = true;
        }
        if reveal <= 0.001 {
            return None;
        }
        let (content, height) = notification_content(toast, width, theme, active);
        let visible_height = height * reveal;
        let left = right - width;
        let widget = Rectangle::new()
            .width(width)
            .height(visible_height)
            .clip()
            .align_child(Start, Start)
            .translate(left, crate::BORDER_SIZE)
            .child(
                content
                    .opacity(content_opacity)
                    .translate(0.0, visible_height - height),
            );
        Some(Popout {
            widget,
            width,
            visible_height,
            input: active.then_some(InputArea {
                x: left.floor() as i32,
                y: crate::BORDER_SIZE as i32,
                width: right.ceil() as i32 - left.floor() as i32,
                height: visible_height.ceil() as i32,
            }),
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
