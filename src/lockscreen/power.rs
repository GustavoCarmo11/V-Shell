use std::thread;
use std::time::Instant;

use amane::{Center, Column, Lock, Parent, Rectangle, Row, Service, Text, Widget};

use crate::material::{self, component, icon, interaction, shape, space, type_size};
use crate::right_panels::logind_power;
use crate::theme::{SurfaceLayer, ThemeColors};

pub(super) const HEIGHT: f32 = BUTTON_HEIGHT + component::ICON + space::SM;
const BUTTON_HEIGHT: f32 = component::BUTTON_HEIGHT + space::SM;
const BUTTON_WIDTH: f32 = 128.0;
const BUTTON_GAP: f32 = space::MD;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Restart,
    ShutDown,
}

impl Action {
    fn title(self) -> &'static str {
        match self {
            Self::Restart => "Reiniciar",
            Self::ShutDown => "Desligar",
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Self::Restart => icon::RESTART,
            Self::ShutDown => icon::POWER_SETTINGS,
        }
    }

    fn method(self) -> &'static str {
        match self {
            Self::Restart => "Reboot",
            Self::ShutDown => "PowerOff",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Prompt {
    #[default]
    Idle,
    Confirm(Action),
    Running(Instant),
    Failed,
}

impl Service for Prompt {
    fn new() -> Self {
        Self::Idle
    }

    fn listen() {}
}

pub(super) fn reset() {
    *Prompt::write() = Prompt::Idle;
}

fn confirm(action: Action) {
    {
        let lock = Lock::read();
        if !lock.active() || lock.checking() || lock.unlock_progress().is_some() {
            return;
        }
    }
    let request = Instant::now();
    let mut prompt = Prompt::write();
    if *prompt != Prompt::Confirm(action) {
        return;
    }
    *prompt = Prompt::Running(request);
    drop(prompt);

    thread::spawn(move || {
        if !logind_power(action.method(), false) {
            let mut prompt = Prompt::write();
            if *prompt == Prompt::Running(request) {
                *prompt = Prompt::Failed;
            }
        }
    });
}

pub(super) fn view(width: f32, theme: ThemeColors) -> Column {
    let button_width = BUTTON_WIDTH.min((width - BUTTON_GAP).max(0.0) * 0.5);
    let prompt = *Prompt::read();
    let make_button = |key, caption, glyph, action: fn()| {
        button(button_width, key, caption, glyph, theme, action)
    };
    let (message, buttons): (&str, Vec<Box<dyn Widget>>) = match prompt {
        Prompt::Confirm(action) => (
            match action {
                Action::Restart => "Reiniciar o computador?",
                Action::ShutDown => "Desligar o computador?",
            },
            vec![
                Box::new(make_button("cancel", "Cancelar", icon::CLOSE, reset)),
                Box::new(button(
                    button_width,
                    "confirm",
                    action.title(),
                    action.glyph(),
                    theme,
                    move || confirm(action),
                )),
            ],
        ),
        Prompt::Running(_) => ("Aguardando o sistema…", Vec::new()),
        idle => (
            if idle == Prompt::Failed {
                "O sistema não aceitou a ação."
            } else {
                ""
            },
            vec![
                Box::new(make_button("reboot", "Reiniciar", icon::RESTART, || {
                    *Prompt::write() = Prompt::Confirm(Action::Restart);
                })),
                Box::new(make_button(
                    "shutdown",
                    "Desligar",
                    icon::POWER_SETTINGS,
                    || {
                        *Prompt::write() = Prompt::Confirm(Action::ShutDown);
                    },
                )),
            ],
        ),
    };
    Column::new(vec![
        Box::new(
            Rectangle::new()
                .width(Parent)
                .height(component::ICON)
                .align_child(Center, Center)
                .child(super::fit_line(
                    Text::new(message)
                        .size(type_size::BODY_SMALL)
                        .color(theme.text),
                    width,
                )),
        ),
        Box::new(
            Row::new(buttons)
                .width(Parent)
                .height(BUTTON_HEIGHT)
                .gap(BUTTON_GAP)
                .align(Center)
                .justify(Center),
        ),
    ])
    .width(width)
    .height(HEIGHT)
    .gap(space::SM)
}

fn button(
    width: f32,
    key: &'static str,
    caption: &'static str,
    glyph: &'static str,
    theme: ThemeColors,
    activate: impl Fn() + 'static,
) -> Rectangle {
    let content = Rectangle::new()
        .width(Parent)
        .height(Parent)
        .radius(shape::FULL)
        .fill(theme.surface(SurfaceLayer::LockField))
        .align_child(Center, Center)
        .child(
            Row::new(vec![
                Box::new(material::icon(glyph, component::ICON, theme.accent)),
                Box::new(
                    Text::new(caption)
                        .size(type_size::LABEL_LARGE)
                        .color(theme.text),
                ),
            ])
            .align(Center)
            .gap(space::SM),
        );
    Rectangle::new()
        .width(width)
        .height(BUTTON_HEIGHT)
        .child(interaction::action(
            content,
            BUTTON_HEIGHT,
            format!("lock-power-{key}"),
            interaction::StateLayer {
                color: theme.text,
                radius: shape::FULL.into(),
            },
            activate,
        ))
}
