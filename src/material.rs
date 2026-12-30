//! Shared Material Design 3 tokens and Material Symbols glyphs.
//!
//! Keep visual choices here so components use named roles instead of
//! unrelated numeric values and private-use Unicode characters.

use amane::{Color, Text};

pub mod interaction;
pub mod vectors;

pub const ICON_FONT: &str = "Material Symbols Rounded";
/// Material 3's default UI typeface. The host provides this system font.
pub const FONT_BODY: &str = "Roboto";
pub const FONT_CLOCK: &str = "Adwaita Sans";

pub mod icon {
    pub const CHEVRON_LEFT: &str = "\u{e5cb}";
    pub const TODAY: &str = "\u{e8df}";
    pub const CHEVRON_RIGHT: &str = "\u{e5cc}";
    pub const CAPS_LOCK: &str = "\u{e318}";
    pub const NUM_LOCK: &str = "\u{e0bc}";
    pub const HOME: &str = "\u{e871}";
    pub const MUSIC_NOTE: &str = "\u{e405}";
    pub const MONITORING: &str = "\u{e9e4}";
    pub const BROKEN_IMAGE: &str = "\u{e3ad}";
    pub const WALLPAPER: &str = "\u{e1bc}";
    pub const PHOTO_CAMERA: &str = "\u{e412}";
    pub const PERSON: &str = "\u{e7fd}";
    pub const REFRESH: &str = "\u{e5d5}";
    pub const EXPAND_MORE: &str = "\u{e5c3}";
    pub const PLAY: &str = "\u{e034}";
    pub const PAUSE: &str = "\u{e037}";
    pub const SKIP_PREVIOUS: &str = "\u{e045}";
    pub const SKIP_NEXT: &str = "\u{e044}";
    pub const LYRICS: &str = "\u{e05f}";
    pub const ALBUM: &str = "\u{e04a}";
    pub const CPU: &str = "\u{e30d}";
    pub const DEVICE_THERMOSTAT: &str = "\u{f076}";
    pub const MEMORY: &str = "\u{e322}";
    pub const NETWORK: &str = "\u{e640}";
    pub const STORAGE: &str = "\u{e1db}";
    pub const BATTERY_ALERT: &str = "\u{e19c}";
    pub const BATTERY_1_BAR: &str = "\u{ebd9}";
    pub const BATTERY_2_BAR: &str = "\u{ebe0}";
    pub const BATTERY_3_BAR: &str = "\u{ebdd}";
    pub const BATTERY_4_BAR: &str = "\u{ebe2}";
    pub const BATTERY_5_BAR: &str = "\u{ebd4}";
    pub const BATTERY_6_BAR: &str = "\u{ebd2}";
    pub const BATTERY_FULL: &str = "\u{e1a4}";
    pub const DARK_MODE: &str = "\u{e518}";
    pub const BRIGHTNESS_MEDIUM: &str = "\u{e1ae}";
    pub const BRIGHTNESS_LEVELS: [&str; 7] = [
        "\u{e3fa}", "\u{f036}", "\u{e3a8}", "\u{e3a9}", "\u{e3aa}", "\u{e3ab}", "\u{e3ac}",
    ];
    pub const LIGHT_MODE: &str = "\u{e51c}";
    pub const WIFI: &str = "\u{e63e}";
    pub const WIFI_OFF: &str = "\u{e648}";
    pub const BLUETOOTH: &str = "\u{e1a7}";
    pub const BLUETOOTH_CONNECTED: &str = "\u{e1a8}";
    pub const BLUETOOTH_DISABLED: &str = "\u{e1a9}";
    pub const VOLUME_UP: &str = "\u{e050}";
    pub const VOLUME_DOWN: &str = "\u{e04d}";
    pub const VOLUME_OFF: &str = "\u{e04f}";
    pub const VOLUME_MUTE: &str = "\u{e04e}";
    pub const MIC: &str = "\u{e029}";
    pub const MIC_OFF: &str = "\u{e02b}";
    pub const BATTERY_VERTICAL_FULL: &str = "\u{f24f}";
    pub const BATTERY_FRAME_1: &str = "\u{f257}";
    pub const BATTERY_FRAME_2: &str = "\u{f256}";
    pub const BATTERY_FRAME_3: &str = "\u{f255}";
    pub const BATTERY_FRAME_4: &str = "\u{f254}";
    pub const BATTERY_FRAME_5: &str = "\u{f253}";
    pub const BATTERY_FRAME_6: &str = "\u{f252}";
    pub const BATTERY_FRAME_ALERT: &str = "\u{f251}";
    pub const BATTERY_FRAME_BOLT: &str = "\u{f250}";
    pub const BOLT: &str = "\u{e0e0}";
    pub const RESTART: &str = "\u{f053}";
    pub const POWER_SETTINGS: &str = "\u{f8c7}";
    pub const LOGOUT: &str = "\u{e879}";
    pub const BEDTIME: &str = "\u{ef44}";
    pub const LOCK: &str = "\u{e897}";
    pub const LINK: &str = "\u{e157}";
    pub const SEARCH: &str = "\u{e8b6}";
    pub const NOTIFICATIONS: &str = "\u{e7f4}";
    pub const CLOSE: &str = "\u{e5cd}";
    pub const CHECK: &str = "\u{e5ca}";
    pub const RADIO_UNCHECKED: &str = "\u{e836}";
    pub const SIGNAL_WIFI_0: &str = "\u{f0b0}";
    pub const SIGNAL_WIFI_1: &str = "\u{ebe4}";
    pub const SIGNAL_WIFI_2: &str = "\u{ebd6}";
    pub const SIGNAL_WIFI_3: &str = "\u{ebe1}";
    pub const SIGNAL_WIFI_4: &str = "\u{e1ba}";
    pub const ADD: &str = "\u{e145}";
    pub const ECO: &str = "\u{e8cd}";
    pub const BALANCE: &str = "\u{eaf6}";
    pub const ROCKET: &str = "\u{eb9b}";
}

pub mod shape {
    /// Material 3 shape scale, in logical pixels.
    pub const EXTRA_SMALL: f32 = 4.0;
    pub const SMALL: f32 = 8.0;
    pub const MEDIUM: f32 = 12.0;
    pub const LARGE: f32 = 16.0;
    pub const EXTRA_LARGE: f32 = 28.0;
    /// Uses Amane's bounds-aware full radius, producing a pill or circle.
    pub const FULL: amane::Full = amane::Full;

    pub const PANEL: f32 = EXTRA_LARGE;
    pub const CARD: f32 = LARGE;
    pub const CONTROL: f32 = MEDIUM;
}

pub mod space {
    /// Material 3's 4 dp spacing scale, in logical pixels.
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
}

#[allow(dead_code)] // Keep the full scale available as shared design tokens.
pub mod type_size {
    /// Material 3 baseline type scale, in logical pixels.
    pub const DISPLAY_LARGE: f32 = 57.0;
    pub const DISPLAY_MEDIUM: f32 = 45.0;
    pub const DISPLAY_SMALL: f32 = 36.0;
    pub const HEADLINE_LARGE: f32 = 32.0;
    pub const HEADLINE_MEDIUM: f32 = 28.0;
    pub const HEADLINE_SMALL: f32 = 24.0;
    pub const TITLE_LARGE: f32 = 22.0;
    pub const TITLE_MEDIUM: f32 = 16.0;
    pub const TITLE_SMALL: f32 = 14.0;
    pub const BODY_LARGE: f32 = 16.0;
    pub const BODY_MEDIUM: f32 = 14.0;
    pub const BODY_SMALL: f32 = 12.0;
    pub const LABEL_LARGE: f32 = 14.0;
    pub const LABEL_SMALL: f32 = 11.0;
    pub const LABEL_MEDIUM: f32 = 12.0;
    pub const POPOUT_INCREMENT: f32 = 1.0;
    /// Larger changing numerals use tabular digits where supported by the font.
    pub const METRIC: f32 = 36.0;
    pub const CLOCK: f32 = 48.0;
}

#[allow(dead_code)] // Keep shared component metrics available to all shell views.
pub mod component {
    /// Material 3 icon-button container and minimum comfortable hit area.
    pub const ICON_BUTTON: f32 = 40.0;
    pub const ICON: f32 = 24.0;
    pub const ICON_COMPACT: f32 = 20.0;
    pub const ICON_LARGE: f32 = 40.0;
    pub const BUTTON_HEIGHT: f32 = 40.0;
    pub const LIST_ITEM_COMPACT: f32 = 40.0;
    pub const RADIO_DIAMETER: f32 = 20.0;
    pub const RADIO_OUTLINE: f32 = 2.0;
    pub const RADIO_MARK_DIAMETER: f32 = 10.0;
    pub const SWITCH_TRACK_WIDTH: f32 = 52.0;
    pub const SWITCH_TRACK_HEIGHT: f32 = 32.0;
    pub const SWITCH_THUMB: f32 = 24.0;
    pub const SWITCH_OFF_THUMB: f32 = 16.0;
    pub const SWITCH_OUTLINE: f32 = 2.0;
    pub const SWITCH_ICON: f32 = 16.0;
    pub const SLIDER_MEDIUM_TRACK: f32 = 40.0;
    pub const SLIDER_MEDIUM_RADIUS: f32 = 12.0;
    pub const SLIDER_MEDIUM_HANDLE_HEIGHT: f32 = 44.0;
    pub const SLIDER_HANDLE_WIDTH: f32 = 4.0;
    pub const SLIDER_HANDLE_GAP: f32 = 6.0;
    pub const SLIDER_INSIDE_RADIUS: f32 = 2.0;
    pub const SLIDER_STOP_SIZE: f32 = 4.0;
    pub const SLIDER_CONTROL_HEIGHT: f32 = 48.0;
}

pub mod opacity {
    pub const HOVER_STATE_LAYER: f32 = 0.08;
    pub const SHELL: f32 = 0.85;
    pub const LOCK_FIELD: f32 = 0.92;
    pub const RAIL_GROUPS: f32 = 0.78375;
    pub const LAUNCHER_SEARCH: f32 = 0.82;
    pub const DASHBOARD_CARD: f32 = 0.68835;
    pub const DASHBOARD_CALENDAR: f32 = DASHBOARD_CARD;
    pub const DASHBOARD_MEDIA_CARD: f32 = 0.735375;
    pub const CPU_TEMPERATURE: f32 = 0.58;
}

#[allow(dead_code)] // Tokens are consumed as components adopt the shared motion system.
pub mod motion {
    use std::time::Duration;

    /// Effects such as color and opacity use fast, non-overshooting motion.
    pub const EFFECTS_SHORT: Duration = Duration::from_millis(120);
    pub const EFFECTS_FAST: Duration = Duration::from_millis(180);
    pub const EFFECTS_MEDIUM: Duration = Duration::from_millis(250);
    pub const EFFECTS_DEFAULT: Duration = Duration::from_millis(300);
    pub const EFFECTS_SLOW: Duration = Duration::from_millis(700);
    /// Shared content fade while panels retract.
    pub const PANEL_EXIT_FADE_DURATION: Duration = Duration::from_millis(280);
    /// Standard acceleration keeps more of the content visible early in the exit.
    pub const PANEL_EXIT_FADE_CURVE: [(f32, f32); 2] = [(0.3, 0.0), (1.0, 1.0)];
    pub const ICON_SWAP_GAP: Duration = Duration::from_micros(500);
    /// Small spatial controls such as switches use a brief spring response.
    pub const SPATIAL_FAST: Duration = Duration::from_millis(240);
    /// Panels and section changes use the standard spatial time scale.
    pub const SPATIAL_DEFAULT: Duration = Duration::from_millis(320);
    /// Spring parameters for compact spatial controls such as switch thumbs.
    pub const CONTROL_STIFFNESS: f32 = 420.0;
    pub const CONTROL_DAMPING: f32 = 32.0;
    pub const EXPRESSIVE_DEFAULT_SPATIAL_STIFFNESS: f32 = 380.0;
    pub const EXPRESSIVE_DEFAULT_SPATIAL_DAMPING_RATIO: f32 = 0.8;
    pub const EXPRESSIVE_FAST_EFFECTS_STIFFNESS: f32 = 3800.0;
    pub const EXPRESSIVE_FAST_EFFECTS_DAMPING_RATIO: f32 = 1.0;
    /// Shared spatial spring for the independently animated workspace pills.
    pub const WORKSPACE_OMEGA: f32 = 20.0;
    pub const WORKSPACE_DAMPING: f32 = 0.82;
}

/// Builds a consistently styled Material Symbols glyph.
pub fn icon(glyph: &'static str, size: f32, color: Color) -> Text {
    Text::new(glyph).font(ICON_FONT).size(size).color(color)
}

pub fn wifi_strength_icon(strength: u8) -> &'static str {
    match strength {
        0..=19 => icon::SIGNAL_WIFI_0,
        20..=39 => icon::SIGNAL_WIFI_1,
        40..=59 => icon::SIGNAL_WIFI_2,
        60..=79 => icon::SIGNAL_WIFI_3,
        _ => icon::SIGNAL_WIFI_4,
    }
}

#[cfg(test)]
#[test]
fn wifi_signal_has_five_distinct_levels() {
    let icons = [0, 20, 40, 60, 80].map(wifi_strength_icon);
    for (i, icon) in icons.iter().enumerate() {
        assert!(!icons[..i].contains(icon));
        assert_eq!(wifi_strength_icon(i as u8 * 20 + 19), *icon);
    }
    assert_eq!(wifi_strength_icon(100), icons[4]);
}

pub fn battery_level_icon(percent: u8) -> &'static str {
    match percent {
        0..=10 => icon::BATTERY_FRAME_ALERT,
        11..=25 => icon::BATTERY_FRAME_2,
        26..=40 => icon::BATTERY_FRAME_3,
        41..=55 => icon::BATTERY_FRAME_4,
        56..=70 => icon::BATTERY_FRAME_5,
        71..=94 => icon::BATTERY_FRAME_6,
        _ => icon::BATTERY_VERTICAL_FULL,
    }
}

pub fn vertical_battery_level_icon(percent: u8) -> &'static str {
    match percent {
        0..=10 => icon::BATTERY_ALERT,
        11..=25 => icon::BATTERY_1_BAR,
        26..=40 => icon::BATTERY_2_BAR,
        41..=55 => icon::BATTERY_3_BAR,
        56..=70 => icon::BATTERY_4_BAR,
        71..=85 => icon::BATTERY_5_BAR,
        86..=99 => icon::BATTERY_6_BAR,
        _ => icon::BATTERY_FULL,
    }
}
