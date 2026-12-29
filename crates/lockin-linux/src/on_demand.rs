//! Linux On-Demand VPN watcher (NetworkManager `nmcli` + session lock state).
//!
//! Mirrors Android's `OnDemandWatch.kt`: reads active physical transport, Wi-Fi SSID,
//! metered status, and screen-on state, evaluates `lockin_ffi::net::net_evaluate_on_demand`,
//! and starts or stops `LinuxVpnController` while respecting `require_vpn` and manual hold.

use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use lockin_proto::ipc::v1::{WatchEventsResponse, watch_events_response};
use lockin_proto::network::v1::{
    OnDemandAction, OnDemandDecision, OnDemandFacts, OnDemandTransport,
};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;
use tokio::sync::watch;

use crate::ipc::DaemonState;
use crate::window::session_lock::session_is_locked;

/// Parses `nmcli -t -f DEVICE,TYPE,STATE,CONNECTION dev status` and optional metered text
/// into `OnDemandFacts`.
#[must_use]
pub fn parse_nmcli_facts(
    dev_status: &str,
    active_ssid: &str,
    metered_text: &str,
    screen_on: bool,
) -> OnDemandFacts {
    let mut wifi = false;
    let mut ethernet = false;
    let mut cellular = false;
    for line in dev_status.lines() {
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() < 3 {
            continue;
        }
        let dev_type = parts[1].trim();
        let state = parts[2].trim();
        if !state.eq_ignore_ascii_case("connected") {
            continue;
        }
        match dev_type {
            "wifi" => wifi = true,
            "ethernet" => ethernet = true,
            "gsm" | "cdma" | "wwan" => cellular = true,
            _ => {}
        }
    }
    let transport = if wifi {
        OnDemandTransport::Wifi
    } else if cellular {
        OnDemandTransport::Cell
    } else if ethernet {
        // Ethernet counts as unmetered underlay; netcore treats unspecified+unmetered as eligible.
        OnDemandTransport::Unspecified
    } else {
        OnDemandTransport::Unspecified
    };
    let metered = metered_text
        .lines()
        .any(|l| l.to_ascii_lowercase().contains("yes"));
    let ssid = if wifi {
        active_ssid.trim().to_owned()
    } else {
        String::new()
    };
    OnDemandFacts {
        transport: i32::from(transport),
        ssid,
        metered,
        screen_on,
    }
}

/// Queries NetworkManager (`nmcli`) for the live physical underlay facts.
#[must_use]
pub fn read_live_on_demand_facts(state: &DaemonState) -> OnDemandFacts {
    let dev_status = Command::new("nmcli")
        .args(["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "dev", "status"])
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();

    let active_ssid = Command::new("nmcli")
        .args(["-t", "-f", "ACTIVE,SSID", "dev", "wifi"])
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .find_map(|line| {
                    let (active, ssid) = line.split_once(':')?;
                    active
                        .eq_ignore_ascii_case("yes")
                        .then(|| ssid.trim().to_owned())
                })
                .unwrap_or_default()
        })
        .unwrap_or_default();

    let metered_text = Command::new("nmcli")
        .args(["-t", "-f", "GENERAL.METERED", "dev", "show"])
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();

    let uid = state.session.as_ref().map_or(1000, |s| s.uid);
    let screen_on = !session_is_locked(uid);
    parse_nmcli_facts(&dev_status, &active_ssid, &metered_text, screen_on)
}

/// Evaluates stored On-Demand rules against current Linux network facts and starts/stops VPN.
pub fn evaluate_and_apply(state: &DaemonState) {
    let has_rules = !state
        .net_meta
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .on_demand_bytes
        .is_empty();
    if !has_rules {
        return;
    }

    let facts = read_live_on_demand_facts(state);
    let Ok(decision_bytes) = lockin_ffi::net::net_evaluate_on_demand(facts.encode_to_vec()) else {
        return;
    };
    let Ok(decision) = OnDemandDecision::decode(decision_bytes.as_slice()) else {
        return;
    };
    let action = OnDemandAction::try_from(decision.action).unwrap_or(OnDemandAction::Unspecified);

    let bundle = PolicyBundle::decode(state.read_bundle_bytes().as_slice()).unwrap_or_default();
    let protection_on = lockin_ffi::flows::protection_active(bundle.commitment.as_ref());
    let require_vpn = protection_on
        && bundle
            .commitment
            .as_ref()
            .and_then(|c| c.levels.iter().find(|l| l.id == c.active_level_id))
            .and_then(|l| l.protections.as_ref())
            .and_then(|p| p.network)
            .is_some_and(|n| n.require_vpn);

    let (running, manual_disconnect) = {
        let meta = state
            .net_meta
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (meta.running, meta.manual_disconnect)
    };

    match action {
        OnDemandAction::Connect => {
            if !running && (!manual_disconnect || require_vpn) {
                let snap_state = state.clone();
                let snap_fn: Arc<dyn Fn() -> Vec<u8> + Send + Sync> =
                    Arc::new(move || snap_state.snapshot_net_state());
                if state.vpn.start_on_demand(
                    &state.net_meta,
                    &state.events_tx,
                    snap_fn,
                    require_vpn,
                ) {
                    let _ = state.events_tx.send(WatchEventsResponse {
                        event: Some(watch_events_response::Event::NetState(
                            state.snapshot_net_state(),
                        )),
                    });
                }
            }
        }
        OnDemandAction::Leave => {
            if running && !require_vpn && !protection_on {
                if let Err(err) = state.vpn.stop(&state.net_meta, false) {
                    tracing::warn!(%err, "On-Demand VPN cleanup failed");
                }
                let _ = state.events_tx.send(WatchEventsResponse {
                    event: Some(watch_events_response::Event::NetState(
                        state.snapshot_net_state(),
                    )),
                });
            }
        }
        OnDemandAction::Unspecified => {}
    }
}

/// Spawns the background NetworkManager watcher loop for `lockind`.
pub fn spawn_on_demand_watcher(state: DaemonState, mut shutdown: watch::Receiver<bool>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        let mut last_facts: Option<OnDemandFacts> = None;
        loop {
            tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                }
                _ = tick.tick() => {
                    let has_rules = !state
                        .net_meta
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .on_demand_bytes
                        .is_empty();
                    if !has_rules {
                        last_facts = None;
                        continue;
                    }
                    let probe_state = state.clone();
                    let facts = tokio::task::spawn_blocking(move || read_live_on_demand_facts(&probe_state))
                        .await
                        .ok();
                    if let Some(facts) = facts
                        && last_facts.as_ref() != Some(&facts)
                    {
                        last_facts = Some(facts);
                        let eval_state = state.clone();
                        let _ = tokio::task::spawn_blocking(move || evaluate_and_apply(&eval_state)).await;
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wifi_ssid_and_metered_from_nmcli() {
        let dev = "wlan0:wifi:connected:HomeWiFi\nlo:loopback:connected:lo\n";
        let facts = parse_nmcli_facts(dev, "HomeWiFi", "GENERAL.METERED:no (guessed)\n", true);
        assert_eq!(facts.transport, i32::from(OnDemandTransport::Wifi));
        assert_eq!(facts.ssid, "HomeWiFi");
        assert!(!facts.metered);
        assert!(facts.screen_on);

        let metered_facts = parse_nmcli_facts(dev, "PhoneHotspot", "GENERAL.METERED:yes\n", false);
        assert!(metered_facts.metered);
        assert!(!metered_facts.screen_on);
        assert_eq!(metered_facts.ssid, "PhoneHotspot");
    }

    #[test]
    fn parses_ethernet_unmetered_without_ssid() {
        let dev = "enp4s0:ethernet:connected:Wired connection 1\n";
        let facts = parse_nmcli_facts(dev, "IgnoredSsid", "GENERAL.METERED:no\n", true);
        assert_eq!(facts.transport, i32::from(OnDemandTransport::Unspecified));
        assert_eq!(facts.ssid, "");
        assert!(!facts.metered);
    }
}
