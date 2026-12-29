//! On-demand VPN watcher using `networksetup` / route facts.

use std::process::Command;

use lockin_proto::network::v1::{
    OnDemandAction, OnDemandDecision, OnDemandFacts, OnDemandTransport,
};
use prost::Message;

use crate::ipc::DaemonState;

/// Read Wi-Fi / Ethernet facts and start or stop the tunnel.
pub fn evaluate_and_apply(state: &DaemonState) {
    let facts = current_facts();
    let encoded = facts.encode_to_vec();
    let Ok(bytes) = lockin_ffi::net::net_evaluate_on_demand(encoded) else {
        return;
    };
    let decision = OnDemandDecision::decode(bytes.as_slice()).unwrap_or_default();
    let action = OnDemandAction::try_from(decision.action).unwrap_or(OnDemandAction::Unspecified);
    let snapshot_state = state.clone();
    let snapshot_fn: std::sync::Arc<dyn Fn() -> Vec<u8> + Send + Sync> =
        std::sync::Arc::new(move || snapshot_state.snapshot_net_state());
    match action {
        OnDemandAction::Connect => {
            let _ = state
                .vpn
                .start(&state.net_meta, &state.events_tx, snapshot_fn);
        }
        OnDemandAction::Leave => {
            let _ = state.vpn.stop(&state.net_meta, false);
        }
        OnDemandAction::Unspecified => {}
    }
}

fn current_facts() -> OnDemandFacts {
    let wifi = Command::new("networksetup")
        .args(["-getairportnetwork", "en0"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .unwrap_or_default();
    let on_wifi = wifi.to_ascii_lowercase().contains("current wi-fi network");
    let ssid = wifi
        .split(':')
        .nth(1)
        .map(|s| s.trim().to_owned())
        .unwrap_or_default();
    OnDemandFacts {
        transport: i32::from(if on_wifi {
            OnDemandTransport::Wifi
        } else {
            OnDemandTransport::Unspecified
        }),
        ssid,
        screen_on: true,
        ..OnDemandFacts::default()
    }
}
