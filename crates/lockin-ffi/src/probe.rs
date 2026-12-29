//! Plain-string session controls for the harness probe.
#![allow(clippy::needless_pass_by_value)]
//!
//! The app process does not decode these messages itself. The existing
//! protobuf entry points stay for callers that already hold encoded bytes.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use lockin_netcore::PollSend;
use lockin_proto::network::v1::{
    OnDemandAction, OnDemandFacts, OnDemandMode, OnDemandRules, OnDemandTransport, TunnelSignature,
};
use prost::Message;

use crate::net::{
    bypass_token, from_egress, network_error, outcome_token, refused, sign_wg_quick, with_live,
};
use crate::{CoreError, decode_error};

const FIXTURE_ID: &str = "tailscale-fixture";
const FIXTURE_ENDPOINT: &str = "203.0.113.8:51820";
const CLIENT_SECRET: [u8; 32] = [3; 32];
const SERVER_SECRET: [u8; 32] = [4; 32];

/// One filtered packet and the decision that produced it. Read under the session lock.
#[derive(uniffi::Record)]
pub struct ProbePacket {
    pub tag: String,
    pub outcome: String,
    pub bypass: String,
    pub bytes: Vec<u8>,
}

/// Filters `packet` and returns that same decision. A later packet cannot replace it.
///
/// # Errors
///
/// A stable `Network` reason when the packet is refused.
/// `not_open` when `net_open` has not run.
#[uniffi::export]
pub fn net_probe_packet(
    uid: u32,
    packet: Vec<u8>,
    now_unix_ms: i64,
) -> Result<ProbePacket, CoreError> {
    with_live(|session, scratch| {
        let decision = session
            .on_packet(uid, "probe", &packet, now_unix_ms, scratch)
            .map_err(network_error)?;
        let outcome = outcome_token(decision.outcome).to_owned();
        let bypass = bypass_token(decision.bypass).to_owned();
        let io = from_egress(decision.egress, scratch)?;
        Ok(ProbePacket {
            tag: io.tag,
            outcome,
            bypass,
            bytes: io.bytes,
        })
    })
}

/// Drops remembered address-to-name rows. Host rules and tunnels stay.
///
/// # Errors
///
/// `not_open` when `net_open` has not run.
#[uniffi::export]
pub fn net_forget_names() -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.forget_resolved();
        Ok(())
    })
}

/// Sets domain allow mode and replaces the allow list. The block list stays.
///
/// # Errors
///
/// `not_open` when `net_open` has not run.
#[uniffi::export]
pub fn net_set_allow(enabled: bool, names: Vec<String>) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.set_domain_allow_mode(enabled);
        session.set_allow_names(&names);
        Ok(())
    })
}

/// Stores an on-demand mode and returns `connect` or `leave` for `transport`.
///
/// `mode` is `always`, `never`, or `wifi_only`. `transport` is `wifi` or `cell`.
///
/// # Errors
///
/// `bad_mode` when `mode` is not one of those tokens.
/// `not_open` when `net_open` has not run.
#[uniffi::export]
pub fn net_demand(mode: String, transport: String) -> Result<String, CoreError> {
    let parsed = match mode.as_str() {
        "always" => OnDemandMode::Always,
        "never" => OnDemandMode::Never,
        "wifi_only" => OnDemandMode::WifiOnly,
        _ => return Err(refused("bad_mode")),
    };
    let facts = OnDemandFacts {
        transport: i32::from(match transport.as_str() {
            "cell" => OnDemandTransport::Cell,
            "wifi" => OnDemandTransport::Wifi,
            _ => OnDemandTransport::Unspecified,
        }),
        screen_on: true,
        ..OnDemandFacts::default()
    };
    let rules = OnDemandRules {
        mode: i32::from(parsed),
        ..OnDemandRules::default()
    };
    with_live(|session, _scratch| {
        session.set_on_demand(rules);
        let decision = session.evaluate_on_demand(&facts);
        let action = match decision.action() {
            OnDemandAction::Leave => "leave",
            OnDemandAction::Connect => "connect",
            OnDemandAction::Unspecified => "unspecified",
        };
        Ok(action.to_owned())
    })
}

/// True when any uid has allowed or dropped bytes.
///
/// # Errors
///
/// `not_open` when `net_open` has not run.
#[uniffi::export]
pub fn net_saw_counts() -> Result<bool, CoreError> {
    with_live(|session, _scratch| {
        Ok(session
            .uid_byte_counts()
            .counts
            .iter()
            .any(|row| row.allowed_bytes > 0 || row.dropped_bytes > 0))
    })
}

/// Imports `text` with one flipped signature byte and returns the refusal token.
///
/// `accepted` means the session stored it. A refusal leaves the active id alone.
///
/// # Errors
///
/// `bad_device_key` or `bad_config` from signing.
/// [`CoreError::Decode`] when the signature bytes are not a `TunnelSignature`.
/// `not_open` when `net_open` has not run.
#[uniffi::export]
pub fn net_reject_flipped(
    id: String,
    text: String,
    seed: Vec<u8>,
    now_unix_ms: i64,
) -> Result<String, CoreError> {
    let encoded = sign_wg_quick(seed, text.clone(), now_unix_ms)?;
    let mut signature = TunnelSignature::decode(encoded.as_slice())
        .map_err(|error| decode_error("TunnelSignature", &error))?;
    let Some(first) = signature.signature.first_mut() else {
        return Err(refused("bad_signature"));
    };
    *first ^= 1;
    match with_live(|session, _scratch| {
        session
            .import_wg_quick(&id, &id, &text, signature, now_unix_ms, None)
            .map_err(network_error)
    }) {
        Ok(()) => Ok("accepted".to_owned()),
        Err(CoreError::Network { reason }) => Ok(reason),
        Err(error) => Err(error),
    }
}

/// Imports a local `WireGuard` peer, completes its handshake, and leaves it active.
///
/// The peer is not a tailnet. It only exists so an excepted UDP packet can be
/// encapsulated. `seed` is the device ed25519 seed that signs the config.
///
/// # Errors
///
/// `bad_device_key` or `bad_config` when the seed or the fixture config is refused.
/// `handshake` when the local peer does not finish.
/// `not_open` when `net_open` has not run.
#[uniffi::export]
pub fn net_raise_fixture(seed: Vec<u8>, now_unix_ms: i64) -> Result<(), CoreError> {
    let text = fixture_text();
    let encoded = sign_wg_quick(seed, text.clone(), now_unix_ms)?;
    let signature = TunnelSignature::decode(encoded.as_slice())
        .map_err(|error| decode_error("TunnelSignature", &error))?;
    with_live(|session, scratch| {
        match session.import_wg_quick(FIXTURE_ID, FIXTURE_ID, &text, signature, now_unix_ms, None) {
            Ok(()) | Err(lockin_netcore::Error::DuplicateTunnel) => {}
            Err(error) => return Err(network_error(error)),
        }
        session
            .activate(FIXTURE_ID, now_unix_ms, None)
            .map_err(network_error)?;
        answer_handshake(session, scratch, now_unix_ms)
    })
}

fn fixture_text() -> String {
    let client = STANDARD.encode(CLIENT_SECRET);
    let server = STANDARD.encode(public_key(SERVER_SECRET));
    format!(
        "\
[Interface]
PrivateKey = {client}
Address = 10.0.0.2/32
MTU = 1280

[Peer]
PublicKey = {server}
Endpoint = {FIXTURE_ENDPOINT}
AllowedIPs = 0.0.0.0/0
PersistentKeepalive = 25
"
    )
}

fn answer_handshake(
    session: &mut lockin_netcore::Session,
    scratch: &mut [u8],
    now_unix_ms: i64,
) -> Result<(), CoreError> {
    let sent = session.poll(now_unix_ms, scratch).map_err(network_error)?;
    let PollSend::Datagram { len, endpoint } = sent else {
        return Err(refused("handshake"));
    };
    let init = scratch[..len].to_vec();
    let mut server = Tunn::new(
        StaticSecret::from(SERVER_SECRET),
        PublicKey::from(public_key(CLIENT_SECRET)),
        None,
        None,
        9,
        None,
    );
    let mut server_buf = [0_u8; 2048];
    let response = match server.decapsulate(None, &init, &mut server_buf) {
        TunnResult::WriteToNetwork(buf) => buf.to_vec(),
        _ => return Err(refused("handshake")),
    };
    session
        .receive_upstream(endpoint, &response, now_unix_ms, scratch)
        .map_err(network_error)?;
    if session.health(now_unix_ms).upstream_connected {
        Ok(())
    } else {
        Err(refused("handshake"))
    }
}

fn public_key(secret: [u8; 32]) -> [u8; 32] {
    PublicKey::from(&StaticSecret::from(secret)).to_bytes()
}

#[cfg(test)]
mod tests {
    use lockin_proto::commitment::v1::NetworkProtections;
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::network::v1::{NetworkMode, NetworkPolicy, UnresolvedAction};
    use lockin_proto::sync::v1::PolicyBundle;
    use prost::Message;

    use super::net_raise_fixture;
    use crate::hosts::net_apply_bundle;
    use crate::net::{device_public_key, lock_session, net_on_packet, net_open};

    const SEED: [u8; 32] = [5; 32];

    #[test]
    fn fixture_handshake_forwards_the_excepted_udp_and_drops_the_other() {
        let _guard = lock_session();
        let public = device_public_key(SEED.to_vec()).expect("public key");
        net_open(
            public,
            NetworkPolicy {
                mode: i32::from(NetworkMode::FullVpn),
                unresolved: i32::from(UnresolvedAction::Inspect),
                ..NetworkPolicy::default()
            }
            .encode_to_vec(),
            NetworkProtections {
                require_vpn: true,
                ..NetworkProtections::default()
            }
            .encode_to_vec(),
        )
        .expect("session opens");
        let bundle = PolicyBundle {
            network: Some(NetworkPolicy {
                exceptions: vec![SelectorRef {
                    extension_id: "lockin.builtin.apps".to_owned(),
                    kind: "app".to_owned(),
                    key: "tailscaled".to_owned(),
                    ..SelectorRef::default()
                }],
                ..NetworkPolicy::default()
            }),
            ..PolicyBundle::default()
        };
        net_apply_bundle(bundle.encode_to_vec()).expect("apply");
        net_raise_fixture(SEED.to_vec(), 5_000).expect("handshake");
        // Inside a live tunnel, non-web UDP (not 53/443/853) is allowed. UDP/443 stays inspected.
        let udp = udp_packet(443);
        assert_eq!(
            net_on_packet(1, "browser".to_owned(), udp.clone(), 5_000)
                .expect("other")
                .tag,
            "drop"
        );
        assert_eq!(
            net_on_packet(1, "tailscaled".to_owned(), udp, 5_000)
                .expect("excepted")
                .tag,
            "upstream"
        );
    }

    fn udp_packet(dst_port: u16) -> Vec<u8> {
        let payload = [1_u8];
        let total = 28 + payload.len();
        let mut packet = vec![0_u8; total];
        packet[0] = 0x45;
        packet[2..4].copy_from_slice(&u16::try_from(total).unwrap().to_be_bytes());
        packet[8] = 64;
        packet[9] = 17;
        packet[12..16].copy_from_slice(&[10, 7, 0, 2]);
        packet[16..20].copy_from_slice(&[203, 0, 113, 50]);
        packet[20..22].copy_from_slice(&40_000_u16.to_be_bytes());
        packet[22..24].copy_from_slice(&dst_port.to_be_bytes());
        packet[24..26].copy_from_slice(&u16::try_from(8 + payload.len()).unwrap().to_be_bytes());
        packet[28..].copy_from_slice(&payload);
        packet
    }
}
