//! On-demand answer. No clock and no IO. The caller connects or leaves.

use lockin_proto::network::v1::{
    OnDemandAction, OnDemandDecision, OnDemandFacts, OnDemandMode, OnDemandRules, OnDemandTransport,
};

use crate::session::Session;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Transport {
    Wifi,
    Cell,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Always,
    Never,
    WifiOnly,
    UnmeteredOnly,
    SsidAllow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rules {
    pub mode: Mode,
    pub ssids: Vec<String>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            mode: Mode::Always,
            ssids: Vec::new(),
        }
    }
}

pub(crate) struct Facts<'a> {
    pub transport: Transport,
    pub ssid: &'a str,
    pub metered: bool,
    pub screen_on: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Connect,
    Leave,
}

/// `screen_on` is part of the facts. These rules do not branch on it.
#[must_use]
pub(crate) fn evaluate(rules: &Rules, facts: &Facts<'_>) -> Action {
    let _ = facts.screen_on;
    match rules.mode {
        Mode::Always => Action::Connect,
        Mode::Never => Action::Leave,
        Mode::WifiOnly => {
            if facts.transport == Transport::Wifi {
                Action::Connect
            } else {
                Action::Leave
            }
        }
        Mode::UnmeteredOnly => {
            if facts.metered {
                Action::Leave
            } else {
                Action::Connect
            }
        }
        Mode::SsidAllow => {
            if facts.transport == Transport::Wifi && ssid_hit(&rules.ssids, facts.ssid) {
                Action::Connect
            } else {
                Action::Leave
            }
        }
    }
}

impl Session {
    pub fn set_on_demand(&mut self, rules: OnDemandRules) {
        self.demand = Rules {
            mode: mode_from(rules.mode()),
            ssids: rules.ssids,
        };
    }

    #[must_use]
    pub fn evaluate_on_demand(&self, facts: &OnDemandFacts) -> OnDemandDecision {
        let action = evaluate(
            &self.demand,
            &Facts {
                transport: transport_from(facts.transport()),
                ssid: &facts.ssid,
                metered: facts.metered,
                screen_on: facts.screen_on,
            },
        );
        OnDemandDecision {
            action: i32::from(action_from(action)),
        }
    }
}

fn mode_from(mode: OnDemandMode) -> Mode {
    match mode {
        OnDemandMode::Never => Mode::Never,
        OnDemandMode::WifiOnly => Mode::WifiOnly,
        OnDemandMode::UnmeteredOnly => Mode::UnmeteredOnly,
        OnDemandMode::SsidAllow => Mode::SsidAllow,
        _ => Mode::Always,
    }
}

fn transport_from(transport: OnDemandTransport) -> Transport {
    match transport {
        OnDemandTransport::Wifi => Transport::Wifi,
        OnDemandTransport::Cell => Transport::Cell,
        OnDemandTransport::Unspecified => Transport::Other,
    }
}

fn action_from(action: Action) -> OnDemandAction {
    match action {
        Action::Connect => OnDemandAction::Connect,
        Action::Leave => OnDemandAction::Leave,
    }
}

fn ssid_hit(ssids: &[String], ssid: &str) -> bool {
    let wanted = ssid.trim();
    if wanted.is_empty() {
        return false;
    }
    ssids.iter().any(|item| item.eq_ignore_ascii_case(wanted))
}
