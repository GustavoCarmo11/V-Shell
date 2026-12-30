use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::time::Duration;

use amane::{
    Align, Animation, Blend, Center, Color, Easing, Parent, Rectangle, ScrollArea, Size, Stack,
    Text, Widget,
};

use super::{
    LYRICS_HEADER_HEIGHT, LYRICS_SCROLL_ID, LYRICS_VIEWPORT_HEIGHT, LyricLine, Playback, Track,
};
use crate::material::{interaction, motion, shape, space, type_size};
use crate::motion::{Spring, SpringConfig};
use crate::theme::ThemeColors;

// Center the active verse in the full card, including the title above the viewport.
const VERSE_CENTER: f32 = (LYRICS_VIEWPORT_HEIGHT - LYRICS_HEADER_HEIGHT - space::MD) / 2.0;
const VERSE_GAP: f32 = space::SM;
const CONTEXT_VERSES: usize = 3;
// Critical damping lets a stream of small scroll events share the same velocity.
const SCROLL_SPRING: SpringConfig = SpringConfig {
    stiffness: 576.0,
    damping: 48.0,
    mass: 1.0,
    rest_delta: 0.02,
    rest_speed: 0.4,
    max_duration: Duration::from_millis(500),
};

#[derive(Default)]
struct Browser {
    session: Option<u64>,
    browsing: bool,
    readers: HashMap<u32, Reader>,
}

struct Reader {
    layout: Layout,
    active: usize,
    previous: usize,
    emphasis: Animation<f32>,
    following: Animation<f32>,
    offset: Spring,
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
            *browser = Browser {
                session: Some(session),
                ..Browser::default()
            };
            ScrollArea::set_offset(LYRICS_SCROLL_ID, 0.0);
        }
    });
}

pub(super) fn reset() {
    BROWSER.with_borrow_mut(|browser| *browser = Browser::default());
}

pub(super) fn scroll(amount: f32) -> bool {
    BROWSER.with_borrow_mut(|browser| browser.scroll(amount))
}

fn scroll_from(session: u64, amount: f32) {
    BROWSER.with_borrow_mut(|browser| {
        if browser.session == Some(session) {
            browser.scroll(amount);
        }
    });
}

impl Browser {
    fn scroll(&mut self, amount: f32) -> bool {
        if self.readers.is_empty() || !amount.is_finite() || amount == 0.0 {
            return false;
        }
        for reader in self.readers.values_mut() {
            let offset = if self.browsing {
                reader.offset.target()
            } else {
                reader.visible_offset()
            };
            reader.move_to(offset + amount);
        }
        self.browsing = true;
        amane::request_frame();
        true
    }
}

impl Reader {
    fn new(lines: &[LyricLine], active: usize, width: f32) -> Self {
        let layout = Layout::new(lines, width);
        let target = layout.centered_offset(active);
        Self {
            layout,
            active,
            previous: active,
            emphasis: Animation::new(1.0)
                .duration(motion::EFFECTS_MEDIUM)
                .easing(Easing::InOut),
            following: Animation::new(1.0)
                .duration(motion::SPATIAL_DEFAULT)
                .easing(Easing::InOut),
            offset: Spring::new(target, SCROLL_SPRING),
        }
    }

    fn move_to(&mut self, offset: f32) {
        self.offset
            .set_target(offset.clamp(0.0, self.layout.max_offset()));
    }

    fn visible_offset(&self) -> f32 {
        let sample = self.offset.sample();
        if !sample.settled {
            amane::request_frame();
        }
        sample.position.clamp(0.0, self.layout.max_offset())
    }

    fn update_active(&mut self, active: usize, browsing: bool) {
        if active != self.active {
            self.previous = self.active;
            self.active = active;
            self.emphasis = Animation::new(0.0)
                .duration(motion::EFFECTS_MEDIUM)
                .easing(Easing::InOut);
            self.emphasis.to(1.0);
        }
        self.following.to(if browsing { 0.0 } else { 1.0 });
        if !browsing {
            self.move_to(self.layout.centered_offset(active));
        }
    }
}

impl Layout {
    fn new(lines: &[LyricLine], width: f32) -> Self {
        let mut top = 0.0;
        let rows: Vec<_> = lines
            .iter()
            .map(|line| {
                // Reserve room for the highlighted type size so scrolling and
                // changing the active verse never resize surrounding rows.
                let height = Text::new(&line.text)
                    .size(type_size::HEADLINE_MEDIUM)
                    .wrap()
                    .height_in(width)
                    + 2.0 * space::SM;
                let row = RowBounds { top, height };
                top += height + VERSE_GAP;
                row
            })
            .collect();
        let first = rows
            .first()
            .expect("timed lyrics contain at least one verse");
        let last = rows
            .last()
            .expect("timed lyrics contain at least one verse");
        let padding = (VERSE_CENTER - first.height / 2.0).max(0.0);
        let end_padding = (LYRICS_VIEWPORT_HEIGHT - VERSE_CENTER - last.height / 2.0).max(0.0);
        let height = last.top + last.height + padding + end_padding;
        let rows = rows
            .into_iter()
            .map(|row| RowBounds {
                top: row.top + padding,
                ..row
            })
            .collect();
        Self { rows, height }
    }

    fn max_offset(&self) -> f32 {
        (self.height - LYRICS_VIEWPORT_HEIGHT).max(0.0)
    }

    fn centered_offset(&self, index: usize) -> f32 {
        let row = self.rows[index];
        (row.top + row.height / 2.0 - VERSE_CENTER).clamp(0.0, self.max_offset())
    }

    fn focused_rows(&self, index: usize) -> Range<usize> {
        let offset = self.centered_offset(index);
        let last = self.rows.len() - 1;
        let mut range = index..index + 1;
        for distance in 1..=CONTEXT_VERSES {
            let first = index.saturating_sub(distance);
            let end = (index + distance).min(last);
            let bottom = self.rows[end].top + self.rows[end].height;
            if self.rows[first].top < offset || bottom > offset + LYRICS_VIEWPORT_HEIGHT {
                break;
            }
            range = first..end + 1;
        }
        range
    }
}

pub(super) fn view(
    session: u64,
    lines: &[LyricLine],
    active: usize,
    width: f32,
    seek: Option<&Track>,
    theme: ThemeColors,
) -> (Rectangle, bool) {
    let text_width = width - 2.0 * space::MD;
    let (rows, browsing) = BROWSER.with_borrow_mut(|browser| {
        let browsing = browser.browsing;
        let reader = browser
            .readers
            .entry(text_width.to_bits())
            .or_insert_with(|| Reader::new(lines, active, text_width));
        reader.update_active(active, browsing);
        let offset = reader.visible_offset();
        let emphasis = reader.emphasis.value();
        let following = reader.following.value();
        let focused_rows = reader.layout.focused_rows(reader.active);
        let previous_rows = reader.layout.focused_rows(reader.previous);
        let first = reader
            .layout
            .rows
            .partition_point(|row| row.top + row.height <= offset);
        let rows = reader
            .layout
            .rows
            .iter()
            .zip(lines)
            .enumerate()
            .skip(first)
            .take_while(|(_, (row, _))| row.top < offset + LYRICS_VIEWPORT_HEIGHT)
            .filter_map(|(index, (row, line))| {
                let context_opacity = f32::blend(
                    f32::from(previous_rows.contains(&index)),
                    f32::from(focused_rows.contains(&index)),
                    emphasis,
                );
                let opacity = f32::blend(1.0, context_opacity, following);
                if opacity <= 0.0 {
                    return None;
                }
                let weight = if index == reader.active {
                    emphasis
                } else if index == reader.previous {
                    1.0 - emphasis
                } else {
                    0.0
                };
                let size = f32::blend(type_size::BODY_LARGE, type_size::HEADLINE_MEDIUM, weight);
                let color = Color::blend(theme.muted, theme.accent, weight);
                let text = Text::new(&line.text).size(size).color(color);
                let (text, align) = match text.width() {
                    Size::Fixed(natural) if natural <= text_width => (text, Align::Center),
                    _ => (text.wrap(), Align::Start),
                };
                let text_height = text.height_in(text_width);
                let content = Rectangle::new()
                    .width(Parent)
                    .height(row.height)
                    .padding(amane::Padding {
                        left: space::MD,
                        right: space::MD,
                        top: space::SM,
                        bottom: space::SM,
                    })
                    .align_child(Center, Center)
                    .child(
                        Rectangle::new()
                            .width(Parent)
                            .height(text_height)
                            .align_child(align, Center)
                            .child(text),
                    );
                let item = if let (Some(track), Some(time)) = (seek.cloned(), line.at) {
                    interaction::expressive_action(
                        content,
                        row.height,
                        format!("lyric-{session}-{index}"),
                        interaction::StateLayer {
                            color: theme.accent,
                            radius: shape::SMALL.into(),
                        },
                        move || Playback::seek(&track, time),
                    )
                } else {
                    content
                };
                Some(
                    Box::new(item.translate(0.0, row.top - offset).opacity(opacity))
                        as Box<dyn Widget>,
                )
            })
            .collect();
        (rows, browsing)
    });
    (
        Rectangle::new()
            .width(Parent)
            .height(LYRICS_VIEWPORT_HEIGHT)
            .clip()
            .child(Stack::new(rows).width(Parent).height(Parent))
            .on_scroll(move |wheel| scroll_from(session, wheel.y * space::LG)),
        browsing,
    )
}

pub(super) fn follow_button(theme: ThemeColors) -> Rectangle {
    let height = LYRICS_HEADER_HEIGHT;
    let label = Text::new("Sincronizar")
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
        .child(interaction::expressive_action(
            button,
            height,
            "lyrics-follow".to_owned(),
            interaction::StateLayer {
                color: theme.on_secondary_container,
                radius: shape::FULL.into(),
            },
            || {
                BROWSER.with_borrow_mut(|browser| browser.browsing = false);
                amane::request_frame();
            },
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ends_of_the_lyric_can_pass_through_the_same_center() {
        let lyrics = "Primeira frase. ".repeat(30) + "\n" + &"Outra frase.\n".repeat(70);
        let lines = super::super::parse_lyrics(&lyrics);
        let layout = Layout::new(&lines, 656.0);
        assert_eq!(layout.rows.len(), 71);
        assert!(layout.rows[0].height > layout.rows[1].height);
        assert!(layout.max_offset() > 0.0);
        for index in [0, 35, 70] {
            let row = layout.rows[index];
            assert!(
                (row.top + row.height / 2.0 - layout.centered_offset(index) - VERSE_CENTER).abs()
                    < 0.01
            );
        }
    }

    #[test]
    fn manual_scroll_keeps_the_row_geometry_and_holds_position_when_the_verse_changes() {
        let lines = super::super::parse_lyrics(&"Uma frase da letra\n".repeat(70));
        let mut reader = Reader::new(&lines, 35, 656.0);
        let first_offset = reader.offset.target();
        let first_row = reader.layout.rows[35];
        reader.move_to(first_offset + space::LG);
        reader.update_active(38, true);
        assert_eq!(reader.offset.target(), first_offset + space::LG);
        assert_eq!(reader.previous, 35);
        assert_eq!(reader.layout.rows[35].top, first_row.top);
        assert_eq!(reader.layout.rows[35].height, first_row.height);
        reader.update_active(38, false);
        assert_eq!(reader.offset.target(), reader.layout.centered_offset(38));
    }

    #[test]
    fn repeated_fractional_scroll_accumulates_from_the_current_verse() {
        let lines = super::super::parse_lyrics(&"Uma frase da letra\n".repeat(20));
        let reader = Reader::new(&lines, 10, 550.0);
        let start = reader.offset.target();
        let mut browser = Browser {
            readers: HashMap::from([(0, reader)]),
            ..Browser::default()
        };

        for delta in [0.5, 0.25, 1.0, -0.25] {
            assert!(browser.scroll(delta));
        }
        assert!(browser.browsing);
        assert_eq!(browser.readers[&0].offset.target(), start + 1.5);

        browser.scroll(-10_000.0);
        assert_eq!(browser.readers[&0].offset.target(), 0.0);
        browser.scroll(10_000.0);
        let reader = &browser.readers[&0];
        assert_eq!(reader.offset.target(), reader.layout.max_offset());
    }

    #[test]
    fn focused_verse_has_at_most_three_neighbors_on_each_side() {
        let lines = super::super::parse_lyrics(&"Uma frase da letra\n".repeat(15));
        let layout = Layout::new(&lines, 550.0);
        assert_eq!(layout.focused_rows(7), 4..11);
        assert_eq!(layout.focused_rows(0), 0..4);
        assert_eq!(layout.focused_rows(14), 11..15);
    }

    #[test]
    fn wrapping_reduces_context_equally_on_both_sides() {
        let mut lines = super::super::parse_lyrics(&"Uma frase da letra\n".repeat(15));
        lines[4].text = "Verso mais longo. ".repeat(20);
        let layout = Layout::new(&lines, 550.0);
        assert_eq!(layout.focused_rows(7), 5..10);
    }
}
