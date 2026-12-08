use std::collections::HashMap;
use std::thread;
use std::time::{Duration, Instant};

use amane::{Bluetooth, Network, Service};

const CHECK_INTERVAL: Duration = Duration::from_millis(250);
const MIN_LOADING_DURATION: Duration = Duration::from_millis(250);
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(30);
const UNCONFIRMED_DURATION: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Feedback {
    #[default]
    Idle,
    Connecting,
    Disconnecting,
    Unconfirmed,
}

impl Feedback {
    pub(super) fn pending(self) -> bool {
        matches!(self, Self::Connecting | Self::Disconnecting)
    }
}

#[derive(Clone, Eq, Hash, PartialEq)]
enum Target {
    Wifi(String),
    Bluetooth(String),
}

struct Attempt {
    started: Instant,
    feedback: Feedback,
}

#[derive(Default)]
pub(super) struct Connections(HashMap<Target, Attempt>);

impl Service for Connections {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

impl Connections {
    pub(super) fn wifi(&self) -> Option<(&str, Feedback)> {
        self.0.iter().find_map(|(target, attempt)| match target {
            Target::Wifi(ssid) => Some((ssid.as_str(), attempt.feedback)),
            Target::Bluetooth(_) => None,
        })
    }

    pub(super) fn bluetooth(&self, path: &str) -> Feedback {
        self.0
            .iter()
            .find_map(|(target, attempt)| match target {
                Target::Bluetooth(device) if device == path => Some(attempt.feedback),
                _ => None,
            })
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Observation {
    Waiting,
    Finished,
    Unconfirmed,
}

fn observe_wifi(
    wifi_enabled: bool,
    active: bool,
    connecting: bool,
    saw_connecting: &mut bool,
) -> Observation {
    if !wifi_enabled || (active && !connecting) {
        return Observation::Finished;
    }
    if !connecting && *saw_connecting {
        return Observation::Unconfirmed;
    }
    *saw_connecting |= connecting;
    Observation::Waiting
}

pub(super) fn connect_wifi(ssid: &str, password: Option<&str>) -> bool {
    let watched_ssid = ssid.to_owned();
    let mut saw_connecting = false;
    track(
        Target::Wifi(ssid.to_owned()),
        Feedback::Connecting,
        || Network::connect(ssid, password),
        move || {
            let network = Network::read();
            let active = network
                .access_points()
                .iter()
                .any(|point| point.active() && point.ssid() == watched_ssid);
            observe_wifi(
                network.wifi_enabled(),
                active,
                network.connecting(),
                &mut saw_connecting,
            )
        },
    )
}

pub(super) fn toggle_bluetooth(path: &str) {
    let (connected, paired) = {
        let bluetooth = Bluetooth::read();
        let Some(device) = bluetooth
            .devices()
            .iter()
            .find(|device| device.path() == path)
        else {
            return;
        };
        (device.connected(), device.paired())
    };
    let watched_path = path.to_owned();
    track(
        Target::Bluetooth(path.to_owned()),
        if connected {
            Feedback::Disconnecting
        } else {
            Feedback::Connecting
        },
        || {
            if connected {
                Bluetooth::disconnect(path);
            } else if paired {
                Bluetooth::connect(path);
            } else {
                Bluetooth::pair(path);
            }
        },
        move || {
            let bluetooth = Bluetooth::read();
            let now_connected = bluetooth
                .devices()
                .iter()
                .any(|device| device.path() == watched_path && device.connected());
            if !bluetooth.powered() || now_connected != connected {
                Observation::Finished
            } else {
                Observation::Waiting
            }
        },
    );
}

fn track(
    target: Target,
    feedback: Feedback,
    dispatch: impl FnOnce(),
    mut observe: impl FnMut() -> Observation + Send + 'static,
) -> bool {
    let started = Instant::now();
    {
        let mut connections = Connections::write();
        let conflicts = |other: &Target| {
            target == *other || matches!((&target, other), (Target::Wifi(_), Target::Wifi(_)))
        };
        if connections
            .0
            .iter()
            .any(|(other, attempt)| conflicts(other) && attempt.feedback.pending())
        {
            return false;
        }
        connections.0.retain(|other, _| !conflicts(other));
        connections
            .0
            .insert(target.clone(), Attempt { started, feedback });
    }
    dispatch();
    thread::spawn(move || {
        let outcome = loop {
            match observe() {
                Observation::Waiting if started.elapsed() < CONNECTION_TIMEOUT => {
                    thread::sleep(CHECK_INTERVAL)
                }
                Observation::Waiting => break Observation::Unconfirmed,
                outcome => break outcome,
            }
        };
        thread::sleep(MIN_LOADING_DURATION.saturating_sub(started.elapsed()));
        if outcome == Observation::Unconfirmed {
            {
                let mut connections = Connections::write();
                if let Some(attempt) = connections
                    .0
                    .get_mut(&target)
                    .filter(|attempt| attempt.started == started)
                {
                    attempt.feedback = Feedback::Unconfirmed;
                }
            }
            thread::sleep(UNCONFIRMED_DURATION);
        }
        let mut connections = Connections::write();
        if connections
            .0
            .get(&target)
            .is_some_and(|attempt| attempt.started == started)
        {
            connections.0.remove(&target);
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wifi_stays_pending_until_the_target_finishes_associating() {
        let mut saw_connecting = false;
        assert_eq!(
            observe_wifi(true, false, false, &mut saw_connecting),
            Observation::Waiting
        );
        assert_eq!(
            observe_wifi(true, true, true, &mut saw_connecting),
            Observation::Waiting
        );
        assert_eq!(
            observe_wifi(true, true, false, &mut saw_connecting),
            Observation::Finished
        );
    }

    #[test]
    fn wifi_distinguishes_aborted_association_from_radio_power_off() {
        let mut saw_connecting = true;
        assert_eq!(
            observe_wifi(true, false, false, &mut saw_connecting),
            Observation::Unconfirmed
        );
        assert_eq!(
            observe_wifi(false, false, false, &mut saw_connecting),
            Observation::Finished
        );
    }
}
