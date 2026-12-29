//! TLS, mode, teardown, and stress cases.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::thread;
use std::time::{Duration, Instant};

use super::client::{
    BLOCKED, DIRECT_HTTP_PORT, HOLD_PORT, HTTPS_PORT, Lab, PEER_VETH, PEER_VETH6, SERVICE_IP,
    SERVICE_IP6, SITE, TUN_DNS, WG_PEER, cmd_stdout, enter_namespace, run_cmd, run_cmd_ok,
};
use super::probe::{
    dns_query, dns_query_type, http_get, parse_a, ping6_ok, tcp_connects, udp_echo,
};
use super::tls;
use super::{lab_direct, lab_direct_tun, lab_wg, resolve_site};

#[test]
fn tls_cleartext_sni_is_allowed_or_blocked_by_name() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_wg();
    let ip = resolve_site();
    let allowed =
        tls::send_hello(&ip, HTTPS_PORT, &tls::client_hello(SITE, false)).unwrap_or_default();
    assert!(!allowed.is_empty() || tcp_connects(&ip, HTTPS_PORT));
    lab.block_site(BLOCKED);
    let blocked = tls::send_hello(&ip, HTTPS_PORT, &tls::client_hello(BLOCKED, false));
    assert!(
        blocked
            .as_ref()
            .map(|b| b.is_empty() || b[0] != 0x16)
            .unwrap_or(true),
        "blocked hello {blocked:?}"
    );
}

#[test]
fn tls_firefox_grease_uses_the_cleartext_name() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_wg();
    let ip = resolve_site();
    let allowed =
        tls::send_hello(&ip, HTTPS_PORT, &tls::client_hello(SITE, true)).unwrap_or_default();
    assert!(
        !allowed.is_empty() || {
            let body = tls::https_get(&ip, HTTPS_PORT, SITE, &lab.cert_pem());
            body.contains("lockin-tls")
        }
    );
    lab.block_site(BLOCKED);
    let blocked = tls::send_hello(&ip, HTTPS_PORT, &tls::client_hello(BLOCKED, true));
    assert!(
        blocked
            .as_ref()
            .map(|b| b.is_empty() || b.first() != Some(&0x16))
            .unwrap_or(true)
    );
    let _ = allowed;
}

#[test]
fn tls_nameless_ech_hello_is_reset() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_wg();
    let ip = resolve_site();
    let reply = tls::send_hello(&ip, HTTPS_PORT, &tls::client_hello("", true));
    assert!(
        reply
            .as_ref()
            .map(|b| b.is_empty() || b.first() != Some(&0x16))
            .unwrap_or(true),
        "nameless ech {reply:?}"
    );
    let _ = lab;
}

#[test]
fn tls_split_hello_is_held_then_judged() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_wg();
    let ip = resolve_site();
    let hello = tls::client_hello(SITE, true);
    let mid = hello.len() / 2;
    let mut stream = TcpStream::connect((ip.as_str(), HTTPS_PORT)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream.write_all(&hello[..mid]).unwrap();
    thread::sleep(Duration::from_millis(150));
    stream.write_all(&hello[mid..]).unwrap();
    let mut buf = [0u8; 16];
    let n = stream.read(&mut buf).unwrap_or(0);
    assert!(n > 0, "split hello should be judged as one allowed hello");
    let _ = lab;
}

#[test]
fn tls_ech_config_is_stripped_from_https_dns() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_wg();
    let answer = dns_query_type(TUN_DNS, SITE, 65);
    assert!(
        !answer.windows(17).any(|w| w == b"ech-secret-marker"),
        "ECH config should be stripped"
    );
    let _ = lab;
}

#[test]
fn dns_only_filters_dns_and_leaves_ordinary_traffic() {
    if !enter_namespace() {
        return;
    }
    let mut lab = Lab::open();
    lab.start_peer(false);
    lab.block_site(BLOCKED);
    lab.start_dns_only();
    assert!(!run_cmd_ok("ip", &["link", "show", "dev", "lockin0"]));
    let allowed = dns_query(TUN_DNS, SITE);
    assert!(allowed.len() > 12);
    let body = http_get(SERVICE_IP, DIRECT_HTTP_PORT);
    assert!(body.contains("lockin-direct"), "{body}");
}

#[test]
fn coexist_with_no_other_vpn_keeps_the_tun_up() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_direct_tun();
    thread::sleep(Duration::from_secs(6));
    assert!(run_cmd_ok("ip", &["link", "show", "dev", "lockin0"]));
    let body = http_get(SERVICE_IP, DIRECT_HTTP_PORT);
    assert!(body.contains("lockin-direct"), "{body}");
    let _ = lab;
}

#[test]
fn openvpn_named_connection_uses_the_fixture_hop() {
    if !enter_namespace() {
        return;
    }
    let mut lab = Lab::open();
    lab.start_openvpn_fixture();
    lab.start_openvpn();
    let answer = dns_query(TUN_DNS, SITE);
    let ip = parse_a(&answer).unwrap_or_else(|| "10.9.0.1".to_owned());
    let body = http_get(&ip, 8081);
    assert!(body.contains("lockin-ovpn"), "{body}");
}

#[test]
fn direct_capture_marks_tcp_and_udp_separately() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_direct_tun();
    let rules = cmd_stdout("ip", &["rule"]);
    assert!(rules.contains("ipproto tcp"), "{rules}");
    assert!(rules.contains("ipproto udp"), "{rules}");
    assert!(rules.contains("fwmark 0x4c49"), "{rules}");
    let marked = cmd_stdout("ip", &["route", "get", SERVICE_IP, "mark", "0x4c49"]);
    assert!(marked.contains("dev vethc"), "{marked}");
    let _ = lab;
}

#[test]
fn stop_removes_the_tun_table_and_firewall() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_direct();
    lab.stop_vpn();
    assert!(!run_cmd_ok("ip", &["link", "show", "dev", "lockin0"]));
    let rules = cmd_stdout("ip", &["rule"]);
    assert!(!rules.contains("51820"), "{rules}");
    assert!(!run_cmd_ok("nft", &["list", "table", "inet", "lockin_net"]));
}

#[test]
fn handshake_loss_fails_closed_then_direct_carries_tcp() {
    if !enter_namespace() {
        return;
    }
    let mut lab = lab_wg();
    lab.stop_peer();
    thread::sleep(Duration::from_millis(400));
    assert!(!tcp_connects(WG_PEER, HTTPS_PORT));
    lab.start_peer(false);
    lab.switch_direct();
    let body = http_get(SERVICE_IP, DIRECT_HTTP_PORT);
    assert!(body.contains("lockin-direct"), "{body}");
}

#[test]
fn handshake_recovers_and_a_named_connection_works() {
    if !enter_namespace() {
        return;
    }
    let mut lab = lab_wg();
    lab.stop_peer();
    thread::sleep(Duration::from_millis(300));
    lab.start_peer(true);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut ok = false;
    while Instant::now() < deadline {
        if let Ok(answer) = std::panic::catch_unwind(|| dns_query(TUN_DNS, SITE))
            && parse_a(&answer).as_deref() == Some(WG_PEER)
            && tcp_connects(WG_PEER, 8081)
        {
            ok = true;
            break;
        }
        thread::sleep(Duration::from_millis(300));
    }
    assert!(ok, "handshake did not recover");
}

#[test]
fn parallel_named_connections_and_a_burst_past_the_cap() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_direct_tun();
    let mut joins = Vec::new();
    for _ in 0..200 {
        joins.push(thread::spawn(|| http_get(SERVICE_IP, DIRECT_HTTP_PORT)));
    }
    for join in joins {
        let body = join.join().expect("join");
        assert!(body.contains("lockin-direct"), "{body}");
    }
    let mut held = Vec::new();
    for _ in 0..256 {
        if let Ok(stream) = TcpStream::connect((SERVICE_IP, HOLD_PORT)) {
            held.push(stream);
        }
    }
    let extra = TcpStream::connect_timeout(
        &format!("{SERVICE_IP}:{HOLD_PORT}").parse().unwrap(),
        Duration::from_secs(2),
    );
    assert!(extra.is_err() || held.len() < 256);
    let _ = lab;
}

#[test]
fn rapid_start_stop_and_mode_switch_leave_no_tun() {
    if !enter_namespace() {
        return;
    }
    let mut lab = Lab::open();
    lab.start_peer(true);
    for _ in 0..10 {
        lab.start_direct();
        let _ = http_get(SERVICE_IP, DIRECT_HTTP_PORT);
        lab.install_wireguard();
        lab.start_wireguard();
        lab.switch_direct();
        lab.stop_vpn();
    }
    assert!(!run_cmd_ok("ip", &["link", "show", "dev", "lockin0"]));
    assert!(!cmd_stdout("ip", &["rule"]).contains("51820"));
}

#[test]
fn a_slow_reader_still_receives_the_whole_download() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_direct();
    let mut stream = TcpStream::connect((SERVICE_IP, DIRECT_HTTP_PORT)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    write!(
        stream,
        "GET /big HTTP/1.1\r\nHost: {SITE}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut body = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                body.extend_from_slice(&buf[..n]);
                thread::sleep(Duration::from_millis(2));
            }
            Err(_) => break,
        }
    }
    assert!(body.len() > 256 * 1024, "slow download {}", body.len());
    let _ = lab;
}

#[test]
fn direct_nfqueue_uses_ct_mark_without_tun_and_filters_sni_and_split_hello() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_direct();
    // Kernel-native NFQUEUE Direct must NOT create lockin0.
    assert!(
        !run_cmd_ok("ip", &["link", "show", "dev", "lockin0"]),
        "NFQUEUE Direct should not create lockin0"
    );
    let table = cmd_stdout("nft", &["list", "table", "inet", "lockin_net"]);
    assert!(
        table.contains("queue") && table.contains("48754"),
        "{table}"
    );
    assert!(table.contains("ct mark @allow_gen counter"), "{table}");
    assert!(table.contains("chain output_post"), "{table}");

    // Allowed cleartext SNI and split ClientHello both succeed.
    let body = tls::https_get(SERVICE_IP, HTTPS_PORT, SITE, &lab.cert_pem());
    assert!(body.contains("lockin-tls"), "{body}");

    // Verify `output_post` actually stamped `ct mark` AND subsequent packets took the
    // kernel `ct mark @allow_gen` fast-path without re-entering NFQUEUE.
    let after_https = cmd_stdout("nft", &["list", "table", "inet", "lockin_net"]);
    let stamped_pkts = nft_rule_packets(&after_https, "meta mark @allow_gen ct mark set meta mark");
    let fastpath_pkts = nft_rule_packets(&after_https, "ct mark @allow_gen counter");
    assert!(
        stamped_pkts > 0,
        "output_post should have stamped ct mark on allowed flow: {after_https}"
    );
    assert!(
        fastpath_pkts > 0,
        "subsequent packets should have hit kernel ct mark @allow_gen fast-path: {after_https}"
    );

    let hello = tls::client_hello(SITE, true);
    let mid = hello.len() / 2;
    let mut split_ok = TcpStream::connect((SERVICE_IP, HTTPS_PORT)).expect("split connect");
    split_ok
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    split_ok.set_nodelay(true).unwrap();
    split_ok.write_all(&hello[..mid]).unwrap();
    thread::sleep(Duration::from_millis(100));
    split_ok.write_all(&hello[mid..]).unwrap();
    let mut buf = [0u8; 16];
    let n = split_ok.read(&mut buf).unwrap_or(0);
    assert!(
        n > 0,
        "split allowed ClientHello should succeed in NFQUEUE Direct"
    );

    // Blocked SNI and nameless ECH are rejected cleanly.
    lab.block_site(BLOCKED);
    let blocked = tls::send_hello(SERVICE_IP, HTTPS_PORT, &tls::client_hello(BLOCKED, false));
    assert!(
        blocked
            .as_ref()
            .map(|b| b.is_empty() || b[0] != 0x16)
            .unwrap_or(true),
        "blocked SNI should be reset in NFQUEUE Direct: {blocked:?}"
    );
    let ech = tls::send_hello(SERVICE_IP, HTTPS_PORT, &tls::client_hello("", true));
    assert!(
        ech.as_ref()
            .map(|b| b.is_empty() || b[0] != 0x16)
            .unwrap_or(true),
        "nameless ECH should be reset in NFQUEUE Direct: {ech:?}"
    );

    // Split ClientHello for a blocked domain is held and rejected.
    let bad_hello = tls::client_hello(BLOCKED, false);
    let bad_mid = bad_hello.len() / 2;
    let mut split_bad = TcpStream::connect((SERVICE_IP, HTTPS_PORT)).expect("split bad connect");
    split_bad
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    split_bad.set_nodelay(true).unwrap();
    let _ = split_bad.write_all(&bad_hello[..bad_mid]);
    thread::sleep(Duration::from_millis(100));
    let _ = split_bad.write_all(&bad_hello[bad_mid..]);
    let mut bad_buf = [0u8; 16];
    let bad_reply = split_bad.read(&mut bad_buf);
    assert!(
        bad_reply.is_err() || matches!(bad_reply, Ok(0)) || bad_buf[0] != 0x16,
        "split blocked ClientHello should not get ServerHello: {bad_reply:?}"
    );
}

#[test]
fn direct_nfqueue_policy_rotation_kills_active_connection_mid_session() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_direct();
    // Resolve BLOCKED while it is still allowed so Session remembers SERVICE_IP -> evil.example.
    let answer = dns_query(TUN_DNS, BLOCKED);
    assert_eq!(parse_a(&answer).as_deref(), Some(SERVICE_IP));

    // Open a live TCP stream and send initial bytes so ct mark is stamped with gen 1 (0x4c490001).
    let mut stream = TcpStream::connect((SERVICE_IP, HOLD_PORT)).expect("hold connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    stream.write_all(b"hello-before-block\n").unwrap();
    thread::sleep(Duration::from_millis(150));

    // Block evil.example mid-session: allow_gen rotates from 0x4c490001 to 0x4c490002.
    let before = cmd_stdout("nft", &["list", "table", "inet", "lockin_net"]);
    assert!(before.contains("0x4c490001"), "{before}");
    lab.block_site(BLOCKED);
    let table = cmd_stdout("nft", &["list", "table", "inet", "lockin_net"]);
    assert!(
        !table.contains("0x4c490001") && table.contains("0x4c490002"),
        "policy rotation should advance allow_gen to 0x4c490002: {table}"
    );

    // Next packet on the already-open socket misses @allow_gen, re-enters NFQUEUE,
    // and `output_post` stamps @block_gen + sends a real kernel TCP RST (not just timeout).
    let mut reset = false;
    for _ in 0..8 {
        if let Err(err) = stream.write_all(b"after-block\n")
            && matches!(
                err.kind(),
                std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::BrokenPipe
                    | std::io::ErrorKind::ConnectionAborted
            )
        {
            reset = true;
            break;
        }
        let mut probe = [0u8; 16];
        match stream.read(&mut probe) {
            Ok(0) => {
                reset = true;
                break;
            }
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::BrokenPipe
                        | std::io::ErrorKind::ConnectionAborted
                ) =>
            {
                reset = true;
                break;
            }
            Ok(_) | Err(_) => {}
        }
        thread::sleep(Duration::from_millis(50));
    }
    let after_reset = cmd_stdout("nft", &["list", "table", "inet", "lockin_net"]);
    let rst_pkts = nft_rule_packets(
        &after_reset,
        "meta mark @block_gen ct mark set meta mark meta l4proto tcp",
    );
    assert!(
        reset && rst_pkts > 0,
        "already-open TCP connection should receive a real kernel TCP RST (reset={reset}, rst_pkts={rst_pkts}): {after_reset}"
    );
}

fn nft_rule_packets(table: &str, needle: &str) -> u64 {
    table
        .lines()
        .find(|line| line.contains(needle))
        .and_then(|line| {
            let after = line.split("packets ").nth(1)?;
            after.split_whitespace().next()?.parse().ok()
        })
        .unwrap_or(0)
}

#[test]
fn direct_nfqueue_large_ipv4_and_ipv6_uploads_succeed() {
    if !enter_namespace() {
        return;
    }
    let lab = lab_direct();
    let payload = vec![b'U'; 1024 * 1024];
    for host in [SERVICE_IP, SERVICE_IP6] {
        let addr = if host.contains(':') {
            format!("[{host}]:{DIRECT_HTTP_PORT}")
        } else {
            format!("{host}:{DIRECT_HTTP_PORT}")
        };
        let mut stream =
            TcpStream::connect_timeout(&addr.parse().expect("addr"), Duration::from_secs(3))
                .unwrap_or_else(|err| panic!("connect {addr}: {err}"));
        stream
            .set_write_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        // Send headers + first >2048 bytes in one write so IPv6 immediately triggers >1420B
        // MTU / GSO packets on the very first payload segment entering NFQUEUE.
        let header = format!(
            "POST /upload HTTP/1.1\r\nHost: {SITE}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload.len()
        );
        let mut first = Vec::with_capacity(header.len() + 4096);
        first.extend_from_slice(header.as_bytes());
        first.extend_from_slice(&payload[..4096]);
        stream
            .write_all(&first)
            .unwrap_or_else(|err| panic!("first upload chunk {host}: {err}"));
        stream
            .write_all(&payload[4096..])
            .unwrap_or_else(|err| panic!("remaining upload {host}: {err}"));
        let mut reply = Vec::new();
        stream
            .read_to_end(&mut reply)
            .unwrap_or_else(|err| panic!("upload reply {host}: {err}"));
        let text = String::from_utf8_lossy(&reply);
        assert!(
            text.contains(&format!("uploaded={}", payload.len())),
            "upload to {host} failed: {text}"
        );
    }
    let table = cmd_stdout("nft", &["list", "table", "inet", "lockin_net"]);
    assert!(
        nft_rule_packets(&table, "ct mark @allow_gen counter") > 100,
        "large uploads should ride the kernel ct mark fast-path: {table}"
    );
    let _ = lab;
}

#[test]
fn direct_tun_blocks_internet_ipv6_while_lan_ula_and_tailscale_stay_up() {
    if !enter_namespace() {
        return;
    }
    let mut lab = Lab::open();
    lab.start_peer(false);
    let (ula_peer, ll_peer, ts_peer) = setup_lan_ula_and_tailscale(&lab);

    // Baseline before protection: internet IPv6, ULA, link-local, and Tailscale are all reachable.
    assert!(ping6_ok(SERVICE_IP6), "baseline internet ipv6");
    assert!(ping6_ok(ula_peer), "baseline ula lan");
    assert!(ping6_ok(ll_peer), "baseline link-local lan");
    assert!(ping6_ok(ts_peer), "baseline tailscale ipv6");

    // 1. Direct TUN in coexist mode.
    lab.start_direct_tun();
    assert!(
        !ping6_ok(SERVICE_IP6),
        "coexist direct TUN must block internet ICMPv6"
    );
    assert!(
        !tcp6_connects(SERVICE_IP6, DIRECT_HTTP_PORT),
        "coexist direct TUN must block internet IPv6 TCP"
    );
    assert!(
        !udp_echo(SERVICE_IP6, super::client::UDP_PORT),
        "coexist direct TUN must block internet IPv6 UDP"
    );
    assert!(tcp_connects(PEER_VETH, DIRECT_HTTP_PORT), "ipv4 lan");
    assert!(ping6_ok(ula_peer), "coexist direct TUN ula lan");
    assert!(ping6_ok(ll_peer), "coexist direct TUN link-local lan");
    assert!(ping6_ok(ts_peer), "coexist direct TUN tailscale ipv6");

    // 2. Direct TUN in full-tunnel (non-coexist, no-upstream) mode.
    // Inside `unshare -Urnm`, `/etc` is read-only (unmapped root), so swap the test namespace's
    // `/usr/bin/resolvectl` stub to exit 0 so `apply_host_full_tunnel` exercises routing and
    // nftables without trying to create `/etc/resolv.lockin.tmp`.
    let resolved_ok = lab.dir.path().join("resolvectl-ok");
    std::fs::write(&resolved_ok, "#!/bin/sh\nexit 0\n").expect("resolvectl ok stub");
    std::fs::set_permissions(
        &resolved_ok,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .expect("chmod resolvectl ok stub");
    if std::path::Path::new("/usr/bin/resolvectl").exists() {
        run_cmd(
            "mount",
            &[
                "--bind",
                resolved_ok.to_str().expect("stub path"),
                "/usr/bin/resolvectl",
            ],
        );
    }
    lab.stop_vpn();
    {
        let mut meta = lab.meta.lock().expect("meta");
        meta.coexist_mode = false;
        meta.active_id.clear();
        meta.dns_only = false;
    }
    {
        let _guard = lab.runtime.enter();
        let (events, _) = tokio::sync::broadcast::channel(8);
        lab.vpn
            .start(&lab.meta, &events, std::sync::Arc::new(Vec::new))
            .unwrap_or_else(|err| panic!("non-coexist direct TUN start: {err}"));
    }
    assert!(
        run_cmd_ok("ip", &["link", "show", "dev", "lockin0"]),
        "non-coexist direct TUN should bring up lockin0"
    );
    assert!(
        !ping6_ok(SERVICE_IP6),
        "non-coexist direct TUN must block internet ICMPv6"
    );
    assert!(
        !tcp6_connects(SERVICE_IP6, DIRECT_HTTP_PORT),
        "non-coexist direct TUN must block internet IPv6 TCP"
    );
    assert!(
        !udp_echo(SERVICE_IP6, super::client::UDP_PORT),
        "non-coexist direct TUN must block internet IPv6 UDP"
    );
    assert!(tcp_connects(PEER_VETH, DIRECT_HTTP_PORT), "ipv4 lan");
    assert!(ping6_ok(ula_peer), "non-coexist direct TUN ula lan");
    assert!(ping6_ok(ll_peer), "non-coexist direct TUN link-local lan");
    assert!(ping6_ok(ts_peer), "non-coexist direct TUN tailscale ipv6");
}

#[test]
fn direct_nfqueue_blocks_non_tcp_udp_internet_ipv6_while_lan_ula_and_tailscale_stay_up() {
    if !enter_namespace() {
        return;
    }
    let mut lab = Lab::open();
    lab.start_peer(false);
    let (ula_peer, ll_peer, ts_peer) = setup_lan_ula_and_tailscale(&lab);
    assert!(ping6_ok(SERVICE_IP6), "baseline internet ipv6");

    lab.start_direct();
    let table = cmd_stdout("nft", &["list", "table", "inet", "lockin_net"]);
    assert!(table.contains("meta nfproto ipv6 drop"), "{table}");
    assert!(
        !ping6_ok(SERVICE_IP6),
        "NFQUEUE Direct must block non-TCP/UDP internet IPv6"
    );
    // TCP and UDP internet IPv6 remain captured by NFQUEUE Direct.
    let body = http_get(SERVICE_IP6, DIRECT_HTTP_PORT);
    assert!(body.contains("lockin-direct6"), "{body}");
    assert!(udp_echo(SERVICE_IP6, super::client::UDP_PORT), "ipv6 udp");
    // LAN, ULA, link-local, and Tailscale remain reachable.
    assert!(tcp_connects(PEER_VETH, DIRECT_HTTP_PORT), "ipv4 lan");
    assert!(ping6_ok(ula_peer), "nfqueue direct ula lan");
    assert!(ping6_ok(ll_peer), "nfqueue direct link-local lan");
    assert!(ping6_ok(ts_peer), "nfqueue direct tailscale ipv6");
}

#[test]
fn wireguard_ipv4_only_blocks_internet_ipv6_while_ula_and_tailscale_stay_up() {
    if !enter_namespace() {
        return;
    }
    let mut lab = Lab::open();
    lab.start_peer(true);
    let (ula_peer, ll_peer, ts_peer) = setup_lan_ula_and_tailscale(&lab);
    lab.install_wireguard();
    lab.start_wireguard();

    assert!(
        !ping6_ok(SERVICE_IP6),
        "ipv4-only wg must block internet ICMPv6"
    );
    assert!(
        !udp_echo(SERVICE_IP6, super::client::UDP_PORT),
        "ipv4-only wg must block internet IPv6 UDP"
    );
    assert!(tcp_connects(PEER_VETH, DIRECT_HTTP_PORT), "ipv4 lan");
    assert!(ping6_ok(ula_peer), "ipv4-only wg ula lan");
    assert!(ping6_ok(ll_peer), "ipv4-only wg link-local lan");
    assert!(ping6_ok(ts_peer), "ipv4-only wg tailscale ipv6");
}

fn setup_lan_ula_and_tailscale(lab: &Lab) -> (&'static str, &'static str, &'static str) {
    const ULA_CLIENT: &str = "fd00:db8:99::1/64";
    const ULA_PEER_CIDR: &str = "fd00:db8:99::2/64";
    const ULA_PEER: &str = "fd00:db8:99::2";
    const LL_CLIENT: &str = "fe80::1/64";
    const LL_PEER_CIDR: &str = "fe80::2/64";
    const LL_PEER_PROBE: &str = "fe80::2%vethc";
    const TS_PEER_CIDR: &str = "fd7a:115c:a1e0::2/128";
    const TS_PEER: &str = "fd7a:115c:a1e0::2";

    run_cmd(
        "ip",
        &["-6", "addr", "add", ULA_CLIENT, "dev", "vethc", "nodad"],
    );
    run_cmd(
        "ip",
        &["-6", "addr", "replace", LL_CLIENT, "dev", "vethc", "nodad"],
    );
    run_cmd(
        "ip",
        &[
            "netns",
            "exec",
            &lab.peer_ns,
            "ip",
            "-6",
            "addr",
            "add",
            ULA_PEER_CIDR,
            "dev",
            "vethp",
            "nodad",
        ],
    );
    run_cmd(
        "ip",
        &[
            "netns",
            "exec",
            &lab.peer_ns,
            "ip",
            "-6",
            "addr",
            "replace",
            LL_PEER_CIDR,
            "dev",
            "vethp",
            "nodad",
        ],
    );
    run_cmd(
        "ip",
        &[
            "netns",
            "exec",
            &lab.peer_ns,
            "ip",
            "-6",
            "addr",
            "add",
            TS_PEER_CIDR,
            "dev",
            "vethp",
            "nodad",
        ],
    );
    run_cmd(
        "ip",
        &[
            "-6",
            "route",
            "replace",
            "fd7a:115c:a1e0::/48",
            "via",
            PEER_VETH6,
            "dev",
            "vethc",
            "table",
            "52",
        ],
    );
    (ULA_PEER, LL_PEER_PROBE, TS_PEER)
}

fn tcp6_connects(host: &str, port: u16) -> bool {
    TcpStream::connect_timeout(
        &format!("[{host}]:{port}").parse().expect("v6 addr"),
        Duration::from_secs(2),
    )
    .is_ok()
}

#[test]
fn tor_stays_on_unit_tests_without_a_local_socks_hop() {
    // The Linux Tor hop bootstraps Arti against the real Tor network.
    // A local SOCKS fixture cannot stand in for that hop, so Tor stays on
    // the existing unit tests.
}
