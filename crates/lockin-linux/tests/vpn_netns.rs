//! Linux VPN namespace tests. Each case re-execs into its own namespace.

#![allow(unsafe_code, clippy::too_many_lines)]

#[path = "vpn_netns/client.rs"]
mod client;
#[path = "vpn_netns/peer.rs"]
mod peer;
#[path = "vpn_netns/probe.rs"]
mod probe;
#[path = "vpn_netns/tls.rs"]
mod tls;

use std::net::TcpStream;
use std::thread;
use std::time::Duration;

use client::{
    BLOCKED, DIRECT_HTTP_PORT, DIRECT_TUN, HOLD_PORT, HTTPS_PORT, Lab, PEER_VETH, SERVICE_IP,
    SERVICE_IP6, SITE, TUN_DNS, UDP_PORT, WG_CLIENT, WG_PEER, enter_namespace,
};
use probe::{
    dns_query, dns_rcode, http_get, http_get_path, parse_a, ping_ok, ping6_ok, sockets_from,
    tcp_connects, udp_echo,
};

#[test]
fn peer_agent() {
    if !peer::peer_requested() {
        return;
    }
    peer::run_peer();
}

pub(crate) fn lab_direct() -> Lab {
    let mut lab = Lab::open();
    lab.start_peer(false);
    lab.start_direct();
    lab
}

pub(crate) fn lab_direct_tun() -> Lab {
    let mut lab = Lab::open();
    lab.start_peer(false);
    lab.start_direct_tun();
    lab
}

pub(crate) fn lab_wg() -> Lab {
    let mut lab = Lab::open();
    lab.start_peer(true);
    lab.install_wireguard();
    lab.start_wireguard();
    lab
}

pub(crate) fn resolve_site() -> String {
    let answer = dns_query(TUN_DNS, SITE);
    parse_a(&answer).unwrap_or_else(|| panic!("no A record in {} bytes", answer.len()))
}

#[test]
fn direct_named_http_completes() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_direct();
    let body = http_get(SERVICE_IP, DIRECT_HTTP_PORT);
    assert!(body.contains("lockin-direct"), "{body}");
    let _ = lab;
}

#[test]
fn direct_dns_query_gets_an_answer() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_direct();
    let answer = dns_query(TUN_DNS, SITE);
    assert!(answer.len() > 12, "short dns answer");
    assert_eq!(parse_a(&answer).as_deref(), Some(SERVICE_IP));
    let _ = lab;
}

#[test]
fn direct_named_https_completes() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_direct();
    let body = tls::https_get(SERVICE_IP, HTTPS_PORT, SITE, &lab.cert_pem());
    assert!(body.contains("lockin-tls"), "{body}");
}

#[test]
fn direct_ipv6_tcp_and_udp_are_carried() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_direct();
    let body = http_get(SERVICE_IP6, DIRECT_HTTP_PORT);
    assert!(body.contains("lockin-direct6"), "{body}");
    assert!(udp_echo(SERVICE_IP6, UDP_PORT), "ipv6 udp");
    assert!(!ping_ok(TUN_DNS), "icmp through the tun should drop");
    // Direct capture is TCP and UDP only, so IPv6 ICMP to the underlay stays
    // on the normal route.
    let _ = lab;
}

#[test]
fn direct_download_larger_than_the_reply_cap_finishes() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_direct();
    let body = http_get_path(SERVICE_IP, DIRECT_HTTP_PORT, "/big");
    assert!(body.len() > 256 * 1024, "download {}", body.len());
    let _ = lab;
}

#[test]
fn direct_flow_cap_resets_and_a_finished_connection_frees_a_seat() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_direct_tun();
    let mut held = Vec::new();
    for _ in 0..256 {
        held.push(TcpStream::connect((SERVICE_IP, HOLD_PORT)).expect("seat"));
    }
    let refused = TcpStream::connect_timeout(
        &format!("{SERVICE_IP}:{HOLD_PORT}").parse().unwrap(),
        Duration::from_secs(2),
    );
    assert!(refused.is_err(), "connection 257 should reset");
    drop(held.pop());
    let mut freed = false;
    for _ in 0..40 {
        thread::sleep(Duration::from_millis(200));
        if TcpStream::connect_timeout(
            &format!("{SERVICE_IP}:{HOLD_PORT}").parse().unwrap(),
            Duration::from_secs(1),
        )
        .is_ok()
        {
            freed = true;
            break;
        }
    }
    assert!(freed, "a finished connection should free a seat");
    let _ = lab;
}

#[test]
fn wireguard_named_https_uses_the_profile_address() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_wg();
    let ip = resolve_site();
    assert_eq!(ip, WG_PEER);
    let body = tls::https_get(&ip, HTTPS_PORT, SITE, &lab.cert_pem());
    assert!(body.contains("lockin-tls"), "{body}");
    assert_eq!(lab.seen_source(), WG_CLIENT);
}

#[test]
fn wireguard_ping_works_and_a_bare_ip_is_refused() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_wg();
    assert!(ping_ok(WG_PEER), "ping after handshake");
    assert!(
        !tcp_connects(SERVICE_IP, DIRECT_HTTP_PORT),
        "bare IP with no remembered name"
    );
    let _ = lab;
}

#[test]
fn wireguard_ipv6_is_unreachable_and_lan_stays_up() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_wg();
    assert!(!ping6_ok("2001:db8::1"), "internet ipv6");
    assert!(tcp_connects(PEER_VETH, DIRECT_HTTP_PORT), "lan");
    let _ = lab;
}

#[test]
fn wireguard_dns_is_remembered_and_a_blocked_name_is_sinkholed() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_wg();
    let ip = resolve_site();
    assert!(tcp_connects(&ip, DIRECT_HTTP_PORT) || tcp_connects(WG_PEER, 8081));
    lab.block_site(BLOCKED);
    let blocked = dns_query(TUN_DNS, BLOCKED);
    let sink = parse_a(&blocked);
    assert!(
        dns_rcode(&blocked) == 3 || sink.as_deref() == Some("203.0.113.10") || sink.is_none(),
        "blocked dns {sink:?} rcode {}",
        dns_rcode(&blocked)
    );
    let blocked_connect = tls::send_hello(WG_PEER, HTTPS_PORT, &tls::client_hello(BLOCKED, false));
    assert!(
        blocked_connect
            .as_ref()
            .map(|reply| reply.is_empty() || reply.first() != Some(&0x16))
            .unwrap_or(true),
        "blocked name should not complete TLS"
    );
}

#[test]
fn mode_switch_drops_sockets_from_the_previous_tunnel_address() {
    if !enter_namespace() {
        return;
    }
    let mut lab = Lab::open();
    lab.start_peer(true);
    lab.start_direct();
    let held = TcpStream::connect((SERVICE_IP, HOLD_PORT)).expect("direct hold");
    assert!(
        sockets_from(DIRECT_TUN).contains(DIRECT_TUN)
            || sockets_from(SERVICE_IP).contains(SERVICE_IP)
    );
    lab.install_wireguard();
    lab.start_wireguard();
    thread::sleep(Duration::from_millis(300));
    let leftover = sockets_from(DIRECT_TUN);
    assert!(
        leftover.is_empty() || !leftover.contains("ESTAB"),
        "stale direct sockets: {leftover}"
    );
    let ip = resolve_site();
    let body = http_get(&ip, 8081);
    assert!(body.contains("lockin-tunnel"), "{body}");
    lab.switch_direct();
    thread::sleep(Duration::from_millis(300));
    let leftover = sockets_from(WG_CLIENT);
    assert!(
        leftover.is_empty() || !leftover.contains("ESTAB"),
        "stale wg sockets: {leftover}"
    );
    let body = http_get(SERVICE_IP, DIRECT_HTTP_PORT);
    assert!(body.contains("lockin-direct"), "{body}");
    drop(held);
}

#[path = "vpn_netns/cases.rs"]
mod cases;
