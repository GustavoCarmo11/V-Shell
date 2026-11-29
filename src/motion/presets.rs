use std::time::Duration;

use super::spring::SpringConfig;

/// Shared opening profile: responsive, with a restrained overshoot.
pub const PANEL_OPEN: SpringConfig = SpringConfig::panel_open();

/// Quicker closing profile with controlled damping.
pub const PANEL_CLOSE: SpringConfig = SpringConfig::panel_close();

/// Status pop-outs return to the rail a little faster than full-size panels.
pub const STATUS_CLOSE: SpringConfig = SpringConfig {
    stiffness: 240.0,
    damping: 30.0,
    mass: 1.0,
    rest_delta: 0.0015,
    rest_speed: 0.02,
    max_duration: Duration::from_millis(1000),
};

/// A light rebound for the compact power menu.
pub const POWER_MENU: SpringConfig = SpringConfig {
    stiffness: 125.0,
    damping: 19.4,
    mass: 1.0,
    rest_delta: 0.0015,
    rest_speed: 0.02,
    max_duration: Duration::from_millis(760),
};

/// Launcher opening is about 25% slower than the previous Launcher profile.
pub const LAUNCHER_OPEN: SpringConfig = SpringConfig {
    stiffness: 165.0,
    damping: 20.0,
    mass: 1.0,
    rest_delta: 0.0015,
    rest_speed: 0.02,
    max_duration: Duration::from_millis(3600),
};

/// Launcher closing is about 25% slower than the previous Launcher profile.
pub const LAUNCHER_CLOSE: SpringConfig = SpringConfig {
    stiffness: 150.0,
    damping: 19.0,
    mass: 1.0,
    rest_delta: 0.0015,
    rest_speed: 0.02,
    max_duration: Duration::from_millis(7600),
};
