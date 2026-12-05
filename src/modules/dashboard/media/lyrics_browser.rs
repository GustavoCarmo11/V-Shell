use std::cell::RefCell;

use amane::{Center, Parent, Rectangle, ScrollArea, Stack, Start, Text, Widget};

use super::{
    LYRICS_SCROLL_ID, LYRICS_TEXT_WIDTH, LYRICS_VIEWPORT_HEIGHT, LyricLine, Playback, Track,
};
use crate::material::{interaction, shape, space, type_size};
use crate::theme::ThemeColors;

#[derive(Default)]
struct Browser {
    session: Option<u64>,
    layout: Option<Layout>,
}

struct Layout {
    rows: Vec<RowBounds>,
    height: f32,
}

#[derive(Clone, Copy)]
struct RowBounds {
    top: f32,
    height: f32,
}

thread_local! {
    static BROWSER: RefCell<Browser> = RefCell::default();
}

pub(super) fn set_session(session: u64) {
    BROWSER.with_borrow_mut(|browser| {
        if browser.session != Some(session) {
            browser.session = Some(session);
            browser.layout = None;
            ScrollArea::set_offset(LYRICS_SCROLL_ID, 0.0);
        }
    });
}

pub(super) fn reset() {
    BROWSER.with_borrow_mut(|browser| *browser = Browser::default());
}

pub(super) fn begin(session: u64, lines: &[LyricLine], active: usize, wheel: f32) {
    if wheel.abs() <= f32::EPSILON {
        return;
    }
    BROWSER.with_borrow_mut(|browser| {
        if browser.session != Some(session) {
            return;
        }
        let already_browsing = browser.layout.is_some();
        let layout = browser.layout.get_or_insert_with(|| Layout::new(lines));
        let offset = if already_browsing {
            ScrollArea::offset(LYRICS_SCROLL_ID)
        } else {
            layout.centered_offset(active)
        };
        ScrollArea::set_offset(
            LYRICS_SCROLL_ID,
            (offset + wheel * space::LG).clamp(0.0, layout.max_offset()),
        );
    });
}

pub(super) fn scroll(amount: f32) -> bool {
    BROWSER.with_borrow(|browser| {
        let Some(layout) = browser.layout.as_ref() else {
            return false;
        };
        let offset = ScrollArea::offset(LYRICS_SCROLL_ID) + amount;
        ScrollArea::set_offset(LYRICS_SCROLL_ID, offset.clamp(0.0, layout.max_offset()));
        true
    })
}

fn line_text(line: &LyricLine) -> Text {
    Text::new(line.text.clone())
        .size(type_size::BODY_LARGE)
        .wrap()
}

impl Layout {
    fn new(lines: &[LyricLine]) -> Self {
        let mut height = 0.0;
        let rows = lines
            .iter()
            .map(|line| {
                let row = RowBounds {
                    top: height,
                    height: line_text(line).height_in(LYRICS_TEXT_WIDTH - 2.0 * space::MD)
                        + 2.0 * space::SM,
                };
                height += row.height;
                row
            })
            .collect();
        Self { rows, height }
    }

    fn max_offset(&self) -> f32 {
        (self.height - LYRICS_VIEWPORT_HEIGHT).max(0.0)
    }

    fn centered_offset(&self, index: usize) -> f32 {
        let row = self.rows[index];
        (row.top + row.height * 0.5 - LYRICS_VIEWPORT_HEIGHT * 0.5).clamp(0.0, self.max_offset())
    }
}

pub(super) fn view(
    session: u64,
    lines: &[LyricLine],
    active: usize,
    seek: Option<&Track>,
    theme: ThemeColors,
) -> Option<ScrollArea> {
    BROWSER.with_borrow(|browser| {
        let layout = browser.layout.as_ref()?;
        let offset = ScrollArea::offset(LYRICS_SCROLL_ID).clamp(0.0, layout.max_offset());
        let first = layout
            .rows
            .partition_point(|row| row.top + row.height <= offset);
        let rows = layout
            .rows
            .iter()
            .zip(lines)
            .enumerate()
            .skip(first)
            .take_while(|(_, (row, _))| row.top < offset + LYRICS_VIEWPORT_HEIGHT)
            .map(|(index, (row, line))| {
                let text = line_text(line).color(if index == active {
                    theme.accent
                } else {
                    theme.text
                });
                let content = Rectangle::new()
                    .width(Parent)
                    .height(row.height)
                    .padding(amane::Padding {
                        top: space::SM,
                        bottom: space::SM,
                        left: space::MD,
                        right: space::MD,
                    })
                    .align_child(Start, Start)
                    .child(text);
                let item = if let (Some(track), Some(time)) = (seek.cloned(), line.at) {
                    interaction::action(
                        content,
                        row.height,
                        format!("lyric-browser-{session}-{index}"),
                        interaction::StateLayer {
                            color: theme.accent,
                            radius: shape::SMALL.into(),
                        },
                        move || Playback::seek(&track, time),
                    )
                } else {
                    content
                };
                Box::new(item.translate(0.0, row.top)) as Box<dyn Widget>
            })
            .collect();
        Some(
            ScrollArea::new(
                LYRICS_SCROLL_ID,
                Stack::new(rows).width(Parent).height(layout.height),
            )
            .width(Parent)
            .height(LYRICS_VIEWPORT_HEIGHT),
        )
    })
}

pub(super) fn follow_button(theme: ThemeColors) -> Rectangle {
    let height = super::LYRICS_HEADER_HEIGHT;
    let label = Text::new("Acompanhar")
        .size(type_size::LABEL_MEDIUM)
        .color(theme.on_secondary_container);
    let button = Rectangle::new()
        .width(Parent)
        .height(height)
        .radius(shape::FULL)
        .fill(theme.secondary_container)
        .align_child(Center, Center)
        .child(label);
    Rectangle::new()
        .width(104.0)
        .height(height)
        .child(interaction::action(
            button,
            height,
            "lyrics-follow".to_owned(),
            interaction::StateLayer {
                color: theme.on_secondary_container,
                radius: shape::FULL.into(),
            },
            || {
                BROWSER.with_borrow_mut(|browser| browser.layout = None);
                amane::request_frame();
            },
        ))
}

#[cfg(test)]
#[test]
fn browsing_spans_the_whole_lyric_and_centers_a_line_when_possible() {
    let lines = super::parse_lyrics(&"Uma frase da letra\n".repeat(70));
    let layout = Layout::new(&lines);
    assert_eq!(layout.rows.len(), 70);
    assert_eq!(layout.centered_offset(0), 0.0);
    let middle = layout.rows[35];
    assert!(
        (middle.top + middle.height * 0.5
            - layout.centered_offset(35)
            - LYRICS_VIEWPORT_HEIGHT * 0.5)
            .abs()
            < 0.01
    );
    assert_eq!(layout.centered_offset(69), layout.max_offset());
    assert!(layout.max_offset() > 0.0);

    set_session(1);
    begin(1, &lines, 35, 1.0);
    let first_offset = ScrollArea::offset(LYRICS_SCROLL_ID);
    assert!((first_offset - layout.centered_offset(35) - space::LG).abs() < 0.01);
    begin(1, &lines, 35, 1.0);
    assert!((ScrollArea::offset(LYRICS_SCROLL_ID) - first_offset - space::LG).abs() < 0.01);
    set_session(2);
    assert_eq!(ScrollArea::offset(LYRICS_SCROLL_ID), 0.0);
    assert!(!scroll(space::LG));
}
