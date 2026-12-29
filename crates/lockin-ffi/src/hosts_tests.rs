use super::*;
use lockin_proto::commitment::v1::{Commitment, CommitmentLevel, NetworkProtections, Protections};
use lockin_proto::common::v1::{DayOfWeek, WeeklyWindow};
use lockin_proto::extension::v1::InstalledExtension;
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::network::v1::{
    NetworkMode, NetworkPolicy, QuicHandling, ResolverPolicy, UnresolvedAction,
};
use lockin_proto::policy::v1::{Flow, Gate, ScheduleGate, SelectMode, gate};

use crate::net::{
    device_public_key, lock_session, net_activate, net_active_id, net_block_uid,
    net_import_wg_quick, net_on_packet, net_open, net_set_dns_sink_uids, net_set_mode,
    net_set_rule_uids, net_uid_counts, session_policy, sign_wg_quick,
};

const SEED: [u8; 32] = [11; 32];
const SINK: [u8; 4] = [203, 0, 113, 10];

fn host_flow(id: &str, key: &str) -> Flow {
    crate::flows::selector_flow(
        id,
        key,
        "lockin.builtin.web",
        HOST_KIND,
        key,
        "This site is blocked.",
        "detail",
    )
}

fn app_flow() -> Flow {
    crate::flows::selector_flow(
        "instagram",
        "com.instagram.android",
        "lockin.builtin.apps",
        "app",
        "com.instagram.android",
        "Instagram is blocked.",
        "detail",
    )
}

fn with_sink(flows: Vec<Flow>) -> PolicyBundle {
    PolicyBundle {
        flows,
        network: Some(NetworkPolicy {
            resolver: Some(ResolverPolicy {
                sinkhole_address: "203.0.113.10".to_owned(),
                ..ResolverPolicy::default()
            }),
            ..NetworkPolicy::default()
        }),
        ..PolicyBundle::default()
    }
}

#[test]
fn linux_namida_binary_keeps_youtube_and_other_apps_stay_blocked() {
    let _guard = lock_session();
    let public = device_public_key(SEED.to_vec()).expect("public key");
    net_open(
        public,
        NetworkPolicy {
            mode: i32::from(NetworkMode::FullVpn),
            unresolved: i32::from(UnresolvedAction::Allow),
            ..NetworkPolicy::default()
        }
        .encode_to_vec(),
        NetworkProtections::default().encode_to_vec(),
    )
    .expect("session opens");
    let mut bundle = with_sink(vec![host_flow("yt", "youtube.com")]);
    bundle.extensions.push(InstalledExtension {
        manifest: Some(lockin_proto::extension::v1::ExtensionManifest {
            id: NAMIDA_EXTENSION.to_owned(),
            ..lockin_proto::extension::v1::ExtensionManifest::default()
        }),
        enabled: true,
        ..InstalledExtension::default()
    });
    let ctx = EvalContext {
        now_unix_ms: 1_700_000_000_000,
        ..EvalContext::default()
    }
    .encode_to_vec();
    net_apply_bundle_with_context(bundle.encode_to_vec(), ctx).expect("apply");
    crate::net::with_live(|session, _scratch| {
        assert!(!session.name_blocked_for("namida", "www.youtube.com"));
        assert!(!session.name_blocked_for("namida", "rr1.googlevideo.com"));
        assert!(!session.name_blocked_for(NAMIDA_PACKAGE, "music.youtube.com"));
        let youtube = lockin_runtime::services::ServiceCatalog::global()
            .find_by_id("youtube")
            .expect("youtube service in catalog");
        for host in lockin_runtime::services::ServiceCatalog::network_hosts_for(youtube) {
            assert!(
                !session.name_blocked_for(NAMIDA_PACKAGE, &host),
                "Namida Android should allow youtube catalog host {host}"
            );
            assert!(
                !session.name_blocked_for("namida", &host),
                "Namida Linux should allow youtube catalog host {host}"
            );
            assert!(
                session.name_blocked_for("firefox", &host),
                "Other apps should still block youtube catalog host {host}"
            );
        }
        assert!(session.name_blocked_for("firefox", "www.youtube.com"));
        assert!(session.name_blocked_for("firefox", "rr1.googlevideo.com"));
        Ok(())
    })
    .expect("check");
}

#[test]
fn one_host_block_and_one_app_flow_yields_only_the_host() {
    let mut disabled = host_flow("off", "nope.example");
    disabled.enabled = false;
    let bundle = with_sink(vec![
        host_flow("site-block", "blocked.example"),
        app_flow(),
        disabled,
    ]);
    let rules = host_rules(&bundle);
    assert_eq!(rules.blocks, vec!["blocked.example".to_owned()]);
    assert_eq!(rules.exceptions, Vec::<String>::new());
    assert!(
        !rules
            .blocks
            .iter()
            .any(|name| name == "com.instagram.android")
    );
    assert!(!rules.blocks.iter().any(|name| name == "nope.example"));
}

#[test]
fn block_at_dns_false_skips_vpn_host_names() {
    let mut off = host_flow("site-block", "youtube.com");
    off.block_at_dns = Some(false);
    let on = host_flow("other", "blocked.example");
    let rules = host_rules(&with_sink(vec![off, on]));
    assert_eq!(rules.blocks, vec!["blocked.example".to_owned()]);
    assert!(!rules.blocks.iter().any(|name| name == "youtube.com"));
}

#[test]
fn applying_the_list_sinks_that_name_and_keeps_the_tunnel() {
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

    let bundle = with_sink(vec![host_flow("site-block", "blocked.example"), app_flow()]);
    let rules = host_rules(&bundle);
    assert_eq!(rules.blocks, vec!["blocked.example".to_owned()]);
    assert_eq!(rules.exceptions, Vec::<String>::new());
    net_apply_bundle(bundle.encode_to_vec()).expect("apply");

    let blocked = query("blocked.example");
    assert_eq!(blocked.tag, "inject");
    assert!(has_sink(&blocked.bytes));
    let child = query("a.blocked.example");
    assert_eq!(child.tag, "inject");
    assert!(has_sink(&child.bytes));
    let allowed = query("example.com");
    assert_eq!(allowed.tag, "inject");
    assert!(!has_sink(&allowed.bytes));
    assert_eq!(dns_rcode(&allowed.bytes), 2);

    let mut excepted = host_flow("site-block", "blocked.example");
    excepted.exceptions = vec![SelectorRef {
        extension_id: "lockin.builtin.web".to_owned(),
        kind: HOST_KIND.to_owned(),
        key: "ok.blocked.example".to_owned(),
        ..SelectorRef::default()
    }];
    net_apply_bundle(with_sink(vec![excepted, app_flow()]).encode_to_vec()).expect("except");
    assert!(has_sink(&query("blocked.example").bytes));
    let passed = query("ok.blocked.example");
    assert_eq!(passed.tag, "inject");
    assert!(!has_sink(&passed.bytes));
    assert_eq!(dns_rcode(&passed.bytes), 2);

    let body = wg_text();
    let signature = sign_wg_quick(SEED.to_vec(), body.clone(), 10).expect("sign");
    net_import_wg_quick(
        "fixture".to_owned(),
        "Fixture".to_owned(),
        body,
        signature,
        10,
        Vec::new(),
    )
    .expect("import");
    net_activate("fixture".to_owned(), 10, Vec::new()).expect("activate");
    let dropped = query_tcp();
    assert_eq!(dropped.tag, "drop");
    let counts = net_uid_counts().expect("counts");
    let active = net_active_id().expect("active");
    assert_eq!(active, "fixture");

    let mut excepted = host_flow("site-block", "blocked.example");
    excepted.exceptions = vec![SelectorRef {
        extension_id: "lockin.builtin.web".to_owned(),
        kind: HOST_KIND.to_owned(),
        key: "ok.blocked.example".to_owned(),
        ..SelectorRef::default()
    }];
    net_apply_bundle(with_sink(vec![excepted, app_flow()]).encode_to_vec()).expect("except");
    assert_eq!(net_active_id().expect("active"), active);
    assert_eq!(net_uid_counts().expect("counts"), counts);

    net_apply_bundle(
        with_sink(vec![host_flow("other", "other.example"), app_flow()]).encode_to_vec(),
    )
    .expect("replace");
    assert_eq!(net_active_id().expect("active"), active);
    assert!(!has_sink(&query("blocked.example").bytes));
    assert!(has_sink(&query("other.example").bytes));
}

#[test]
fn network_exceptions_forward_that_app_and_drop_the_other() {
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
        NetworkProtections::default().encode_to_vec(),
    )
    .expect("session opens");

    let udp = ipv4_udp([203, 0, 113, 50], 41641, &[1]);
    let mut bundle = with_sink(vec![host_flow("site-block", "blocked.example")]);
    bundle.network.as_mut().expect("network").exceptions = vec![app_exception("tailscaled")];
    net_apply_bundle(bundle.encode_to_vec()).expect("apply");
    assert_eq!(
        net_on_packet(1, "browser".to_owned(), udp.clone(), 1)
            .expect("other")
            .tag,
        "drop"
    );
    assert_eq!(
        net_on_packet(1, "tailscaled".to_owned(), udp.clone(), 1)
            .expect("excepted")
            .tag,
        "straight"
    );

    let mut by_uid = with_sink(vec![host_flow("site-block", "blocked.example")]);
    by_uid.network.as_mut().expect("network").exceptions = vec![app_exception("7")];
    net_apply_bundle(by_uid.encode_to_vec()).expect("uid");
    assert_eq!(
        net_on_packet(7, "browser".to_owned(), udp.clone(), 1)
            .expect("uid")
            .tag,
        "straight"
    );
    assert_eq!(
        net_on_packet(8, "browser".to_owned(), udp.clone(), 1)
            .expect("other uid")
            .tag,
        "drop"
    );

    net_apply_bundle(with_sink(vec![host_flow("site-block", "blocked.example")]).encode_to_vec())
        .expect("clear");
    assert_eq!(
        net_on_packet(7, "tailscaled".to_owned(), udp, 1)
            .expect("cleared")
            .tag,
        "drop"
    );
    assert!(has_sink(&query("blocked.example").bytes));
}

#[test]
fn the_startup_bundle_excepts_tailsocks_and_drops_another_app() {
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
        NetworkProtections::default().encode_to_vec(),
    )
    .expect("open");
    let encoded = crate::startup::startup_bundle(
        "Google".to_owned(),
        "Pixel 9".to_owned(),
        "com.android.settings".to_owned(),
        1,
    );
    net_apply_bundle(encoded.clone()).expect("apply");
    let udp = ipv4_udp([203, 0, 113, 50], 41641, &[1]);
    // The device lock requires the VPN, so even the excepted app does not go straight out.
    assert_eq!(
        net_on_packet(
            1,
            crate::startup::TAILSOCKS_PACKAGE.to_owned(),
            udp.clone(),
            1
        )
        .expect("tailsocks held")
        .tag,
        "drop"
    );

    let mut off = PolicyBundle::decode(encoded.as_slice()).expect("bundle");
    off.commitment.as_mut().expect("commitment").active_level_id =
        crate::startup::OFF_LEVEL_ID.to_owned();
    net_apply_bundle(off.encode_to_vec()).expect("apply off");
    assert_eq!(
        net_on_packet(1, "com.android.shell".to_owned(), udp.clone(), 1)
            .expect("shell")
            .tag,
        "drop"
    );
    assert_eq!(
        net_on_packet(1, crate::startup::TAILSOCKS_PACKAGE.to_owned(), udp, 1,)
            .expect("tailsocks")
            .tag,
        "straight"
    );
}

#[test]
fn applying_a_bundle_copies_active_protections_and_resolver() {
    let _guard = lock_session();
    let public = device_public_key(SEED.to_vec()).expect("public key");
    net_open(
        public,
        NetworkPolicy {
            mode: i32::from(NetworkMode::FullVpn),
            ..NetworkPolicy::default()
        }
        .encode_to_vec(),
        NetworkProtections::default().encode_to_vec(),
    )
    .expect("session opens");

    let mut bundle = with_sink(vec![]);
    let network = bundle.network.as_mut().expect("network");
    let resolver = network.resolver.as_mut().expect("resolver");
    resolver.forwarders = vec!["https://dns.example/dns-query".to_owned()];
    resolver.max_ttl_seconds = 45;
    bundle.commitment = Some(Commitment {
        active_level_id: "strict".to_owned(),
        levels: vec![CommitmentLevel {
            id: "strict".to_owned(),
            rank: 1,
            protections: Some(Protections {
                network: Some(NetworkProtections {
                    require_vpn: true,
                    guard_upstreams: true,
                    ..NetworkProtections::default()
                }),
                ..Protections::default()
            }),
            ..CommitmentLevel::default()
        }],
        ..Commitment::default()
    });

    net_apply_bundle(bundle.encode_to_vec()).expect("apply");
    let protections =
        crate::net::with_live(|session, _scratch| Ok(*session.protections())).expect("protections");
    assert!(protections.require_vpn);
    assert!(protections.guard_upstreams);

    let policy = session_policy().expect("policy");
    let resolver = policy.resolver.expect("resolver");
    assert_eq!(
        resolver.forwarders,
        vec!["https://dns.example/dns-query".to_owned()]
    );
    assert_eq!(resolver.max_ttl_seconds, 45);

    bundle.commitment = Some(Commitment {
        active_level_id: crate::startup::OFF_LEVEL_ID.to_owned(),
        levels: Vec::new(),
        ..Commitment::default()
    });
    net_apply_bundle(bundle.encode_to_vec()).expect("off");
    let cleared =
        crate::net::with_live(|session, _scratch| Ok(*session.protections())).expect("protections");
    assert!(!cleared.require_vpn);
    assert!(!cleared.guard_upstreams);
}

fn app_exception(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: "lockin.builtin.apps".to_owned(),
        kind: "app".to_owned(),
        key: key.to_owned(),
        ..SelectorRef::default()
    }
}

fn query(name: &str) -> crate::net::NetIo {
    net_on_packet(7, "probe".to_owned(), dns_packet(name), 1).expect("dns")
}

fn query_tcp() -> crate::net::NetIo {
    net_on_packet(7, "probe".to_owned(), tcp_with_sni("example.com"), 1).expect("tcp")
}

fn has_sink(bytes: &[u8]) -> bool {
    bytes.windows(4).any(|window| window == SINK)
}

fn dns_rcode(packet: &[u8]) -> u8 {
    let header = usize::from(packet[0] & 0x0f) * 4;
    packet[header + 8 + 3] & 0x0f
}

fn dns_packet(name: &str) -> Vec<u8> {
    let mut query = vec![
        0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    for label in name.split('.') {
        let bytes = label.as_bytes();
        query.push(u8::try_from(bytes.len()).unwrap());
        query.extend_from_slice(bytes);
    }
    query.push(0);
    query.extend_from_slice(&1_u16.to_be_bytes());
    query.extend_from_slice(&1_u16.to_be_bytes());
    ipv4_udp([10, 7, 0, 1], 53, &query)
}

fn tcp_with_sni(sni: &str) -> Vec<u8> {
    let name = sni.as_bytes();
    let sni_body = 5 + name.len();
    let ext_total = 4 + sni_body;
    let mut body = Vec::new();
    body.extend_from_slice(&0x0303_u16.to_be_bytes());
    body.extend_from_slice(&[0x11; 32]);
    body.push(0);
    body.extend_from_slice(&2_u16.to_be_bytes());
    body.extend_from_slice(&0x1301_u16.to_be_bytes());
    body.push(1);
    body.push(0);
    body.extend_from_slice(&u16::try_from(ext_total).unwrap().to_be_bytes());
    body.extend_from_slice(&0_u16.to_be_bytes());
    body.extend_from_slice(&u16::try_from(sni_body).unwrap().to_be_bytes());
    body.extend_from_slice(&u16::try_from(sni_body - 2).unwrap().to_be_bytes());
    body.push(0);
    body.extend_from_slice(&u16::try_from(name.len()).unwrap().to_be_bytes());
    body.extend_from_slice(name);
    let mut handshake = vec![0x01];
    let len = u32::try_from(body.len()).unwrap().to_be_bytes();
    handshake.extend_from_slice(&len[1..]);
    handshake.extend_from_slice(&body);
    let mut record = vec![0x16, 0x03, 0x01];
    record.extend_from_slice(&u16::try_from(handshake.len()).unwrap().to_be_bytes());
    record.extend_from_slice(&handshake);
    ipv4_tcp([1, 2, 3, 4], 443, &record)
}

fn ipv4_udp(dst: [u8; 4], dport: u16, payload: &[u8]) -> Vec<u8> {
    let total = 28 + payload.len();
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&u16::try_from(total).unwrap().to_be_bytes());
    packet[8] = 64;
    packet[9] = 17;
    packet[12..16].copy_from_slice(&[10, 7, 0, 2]);
    packet[16..20].copy_from_slice(&dst);
    packet[20..22].copy_from_slice(&40_000_u16.to_be_bytes());
    packet[22..24].copy_from_slice(&dport.to_be_bytes());
    packet[24..26].copy_from_slice(&u16::try_from(8 + payload.len()).unwrap().to_be_bytes());
    packet[28..].copy_from_slice(payload);
    packet
}

fn ipv4_tcp(dst: [u8; 4], dport: u16, payload: &[u8]) -> Vec<u8> {
    let total = 40 + payload.len();
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&u16::try_from(total).unwrap().to_be_bytes());
    packet[8] = 64;
    packet[9] = 6;
    packet[12..16].copy_from_slice(&[10, 7, 0, 2]);
    packet[16..20].copy_from_slice(&dst);
    packet[20..22].copy_from_slice(&40_000_u16.to_be_bytes());
    packet[22..24].copy_from_slice(&dport.to_be_bytes());
    packet[32] = 0x50;
    packet[40..].copy_from_slice(payload);
    packet
}

#[test]
fn dns_only_and_strip_ech_survive_apply_and_startup() {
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
        NetworkProtections::default().encode_to_vec(),
    )
    .expect("session opens");

    let mut unspecified = with_sink(vec![]);
    unspecified.network.as_mut().unwrap().strip_ech = true;
    net_apply_bundle(unspecified.encode_to_vec()).expect("apply");
    let kept = session_policy().expect("policy");
    assert_eq!(kept.mode(), NetworkMode::FullVpn);
    assert!(kept.strip_ech);

    let mut dns = with_sink(vec![]);
    dns.network.as_mut().unwrap().mode = i32::from(NetworkMode::DnsOnly);
    dns.network.as_mut().unwrap().strip_ech = true;
    net_apply_bundle(dns.encode_to_vec()).expect("apply");
    let applied = session_policy().expect("policy");
    assert_eq!(applied.mode(), NetworkMode::DnsOnly);
    assert!(applied.strip_ech);

    let mut later = with_sink(vec![]);
    later.network.as_mut().unwrap().strip_ech = false;
    net_apply_bundle(later.encode_to_vec()).expect("apply");
    let still = session_policy().expect("policy");
    assert_eq!(still.mode(), NetworkMode::DnsOnly);
    assert!(!still.strip_ech);

    net_set_mode(i32::from(NetworkMode::FullVpn)).expect("full vpn");
    assert_eq!(
        session_policy().expect("policy").mode(),
        NetworkMode::FullVpn
    );

    let dir = std::env::temp_dir().join(format!("lockin-dns-mode-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let stored = PolicyBundle {
        network: Some(NetworkPolicy {
            mode: i32::from(NetworkMode::DnsOnly),
            strip_ech: true,
            ..NetworkPolicy::default()
        }),
        ..PolicyBundle::default()
    };
    std::fs::write(
        dir.join(crate::flow_edit::BUNDLE_NAME),
        stored.encode_to_vec(),
    )
    .expect("write bundle");
    let rebuilt = crate::startup::device_startup_bundle(
        dir.to_string_lossy().into_owned(),
        "Google".to_owned(),
        "Pixel 9".to_owned(),
        "com.android.settings".to_owned(),
        1,
    )
    .expect("startup bundle");
    let bundle = PolicyBundle::decode(rebuilt.as_slice()).expect("decode");
    let network = bundle.network.expect("network");
    assert_eq!(network.mode(), NetworkMode::DnsOnly);
    assert!(network.strip_ech);
    assert!(
        network
            .exceptions
            .iter()
            .any(|item| item.key.contains("tailscaled"))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_app_block_flow_names_that_package_and_a_closed_window_does_not() {
    let monday = 1_704_067_200_000_i64;
    let inside = monday + i64::from(22 * 60 + 30) * 60_000;
    let outside = monday + i64::from(12 * 60) * 60_000;
    let mut night = app_flow();
    night.id = "night".to_owned();
    night.gate = Some(Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                days: vec![i32::from(DayOfWeek::Monday)],
                start_minute: 22 * 60,
                end_minute: 23 * 60,
                all_day: false,
            }],
        })),
        ..Gate::default()
    });
    let mut excepted = app_flow();
    excepted.id = "except".to_owned();
    excepted.selects[0].key = "com.excepted.app".to_owned();
    excepted.exceptions = vec![SelectorRef {
        extension_id: "lockin.builtin.apps".to_owned(),
        kind: "app".to_owned(),
        key: "com.excepted.app".to_owned(),
        ..SelectorRef::default()
    }];
    let mut everyone = app_flow();
    everyone.id = "everyone".to_owned();
    everyone.select_mode = i32::from(SelectMode::AllExceptListed);
    let mut disabled = app_flow();
    disabled.id = "off".to_owned();
    disabled.enabled = false;
    let surface = crate::flows::selector_flow(
        "shade",
        "shade",
        "lockin.builtin.apps",
        "surface",
        "com.instagram.android",
        "headline",
        "detail",
    );
    let bundle = with_sink(vec![
        app_flow(),
        night.clone(),
        disabled,
        surface,
        host_flow("site", "blocked.example"),
    ]);
    let packages = app_block_packages(&bundle, inside);
    assert_eq!(packages, vec!["com.instagram.android".to_owned()]);
    let quiet = app_block_packages(&with_sink(vec![night]), outside);
    assert_eq!(quiet, Vec::<String>::new());
    assert_eq!(
        app_block_packages(&with_sink(vec![everyone]), inside),
        Vec::<String>::new()
    );
    assert_eq!(
        app_block_packages(&with_sink(vec![excepted]), inside),
        Vec::<String>::new()
    );

    let _guard = lock_session();
    let public = device_public_key(SEED.to_vec()).expect("public key");
    net_open(
        public,
        NetworkPolicy {
            mode: i32::from(NetworkMode::FullVpn),
            unresolved: i32::from(UnresolvedAction::Allow),
            ..NetworkPolicy::default()
        }
        .encode_to_vec(),
        NetworkProtections::default().encode_to_vec(),
    )
    .expect("session opens");
    net_set_rule_uids(vec![42]).expect("rule uids");
    let packet = ipv4_udp([1, 2, 3, 9], 9, b"z");
    let dropped = net_on_packet(42, "app".to_owned(), packet.clone(), inside).expect("drop");
    assert_eq!(dropped.tag, "drop");
    let passed = net_on_packet(7, "other".to_owned(), packet.clone(), inside).expect("pass");
    assert_eq!(passed.tag, "straight");
    net_set_mode(i32::from(NetworkMode::DnsOnly)).expect("dns only");
    let copied = net_on_packet(42, "app".to_owned(), packet, inside).expect("copy");
    assert_eq!(copied.tag, "straight");
}

#[test]
fn a_site_list_sinks_dns_and_drops_sni_and_quic_including_a_subdomain() {
    let dir = std::env::temp_dir().join(format!("lockin-list-net-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("site-lists")).expect("dir");
    let hosts = vec!["ads.example".to_owned()];
    std::fs::write(
        dir.join("site-lists/ads.idx"),
        lockin_netcore::encode_hosts(&hosts),
    )
    .expect("idx");
    let _guard = lock_session();
    crate::lists::note_site_list_dir(dir.to_string_lossy().into_owned());
    let public = device_public_key(SEED.to_vec()).expect("public key");
    net_open(
        public,
        NetworkPolicy {
            mode: i32::from(NetworkMode::FullVpn),
            unresolved: i32::from(UnresolvedAction::Allow),
            quic: i32::from(QuicHandling::ParseInitial),
            ..NetworkPolicy::default()
        }
        .encode_to_vec(),
        NetworkProtections::default().encode_to_vec(),
    )
    .expect("open");

    net_apply_bundle(list_bundle(true, &[], &[]).encode_to_vec()).expect("apply");
    assert!(has_sink(&query("ads.example").bytes));
    assert!(has_sink(&query("a.ads.example").bytes));
    assert!(!has_sink(&query("example.com").bytes));
    assert_eq!(
        net_on_packet(7, "probe".into(), tcp_with_sni("ads.example"), 1)
            .expect("sni")
            .tag,
        "drop"
    );
    assert_eq!(
        net_on_packet(7, "probe".into(), tcp_with_sni("a.ads.example"), 1)
            .expect("child")
            .tag,
        "drop"
    );
    assert_ne!(
        net_on_packet(7, "probe".into(), tcp_with_sni("other.example"), 1)
            .expect("open sni")
            .tag,
        "drop"
    );
    assert_eq!(
        net_on_packet(7, "probe".into(), quic_packet("ads.example"), 1)
            .expect("quic")
            .tag,
        "drop"
    );
    assert_ne!(
        net_on_packet(7, "probe".into(), quic_packet("other.example"), 1)
            .expect("open quic")
            .tag,
        "drop"
    );

    net_apply_bundle(list_bundle(true, &["ok.ads.example"], &["skip.ads.example"]).encode_to_vec())
        .expect("except");
    assert!(has_sink(&query("ads.example").bytes));
    assert!(!has_sink(&query("ok.ads.example").bytes));
    assert!(!has_sink(&query("skip.ads.example").bytes));

    net_apply_bundle(list_bundle(false, &[], &[]).encode_to_vec()).expect("removed");
    assert!(!has_sink(&query("ads.example").bytes));
    let _ = std::fs::remove_file(dir.join("site-lists/ads.idx"));
    net_apply_bundle(list_bundle(true, &[], &[]).encode_to_vec()).expect("missing");
    assert!(!has_sink(&query("ads.example").bytes));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn level_off_pauses_host_and_uid_blocks_until_a_higher_level() {
    let _guard = lock_session();
    let public = device_public_key(SEED.to_vec()).expect("public key");
    net_open(
        public,
        NetworkPolicy {
            mode: i32::from(NetworkMode::FullVpn),
            unresolved: i32::from(UnresolvedAction::Allow),
            ..NetworkPolicy::default()
        }
        .encode_to_vec(),
        NetworkProtections::default().encode_to_vec(),
    )
    .expect("session opens");

    let on = accountability_bundle(crate::startup::DEMO_LEVEL_ID);
    let off = accountability_bundle(crate::startup::OFF_LEVEL_ID);
    push_accountability(&on);
    assert!(has_sink(&query("blocked.example").bytes));
    let packet = ipv4_udp([1, 2, 3, 9], 9, b"z");
    assert_eq!(
        net_on_packet(42, "app".to_owned(), packet.clone(), 1)
            .expect("blocked uid")
            .tag,
        "drop"
    );

    push_accountability(&off);
    assert!(!has_sink(&query("blocked.example").bytes));
    assert_eq!(
        net_app_block_packages(off.encode_to_vec(), 1, 0).expect("off packages"),
        Vec::<String>::new()
    );
    assert_eq!(
        net_on_packet(42, "app".to_owned(), packet.clone(), 1)
            .expect("paused uid")
            .tag,
        "straight"
    );

    push_accountability(&on);
    assert!(has_sink(&query("blocked.example").bytes));
    assert_eq!(
        net_app_block_packages(on.encode_to_vec(), 1, 0).expect("on packages"),
        vec!["com.instagram.android".to_owned()]
    );
    assert_eq!(
        net_on_packet(42, "app".to_owned(), packet, 1)
            .expect("uid again")
            .tag,
        "drop"
    );

    let body = wg_text();
    let signature = sign_wg_quick(SEED.to_vec(), body.clone(), 10).expect("sign");
    net_import_wg_quick(
        "fixture".to_owned(),
        "Fixture".to_owned(),
        body,
        signature,
        10,
        Vec::new(),
    )
    .expect("import");
    net_activate("fixture".to_owned(), 10, Vec::new()).expect("activate");
    push_accountability(&off);
    assert_eq!(net_active_id().expect("active"), "fixture");
}

#[test]
fn level_off_pauses_browser_blocks_and_keeps_a_manual_block() {
    let _guard = lock_session();
    let public = device_public_key(SEED.to_vec()).expect("public key");
    net_open(
        public,
        NetworkPolicy {
            mode: i32::from(NetworkMode::FullVpn),
            unresolved: i32::from(UnresolvedAction::Allow),
            ..NetworkPolicy::default()
        }
        .encode_to_vec(),
        NetworkProtections::default().encode_to_vec(),
    )
    .expect("session opens");

    let on = accountability_bundle(crate::startup::DEMO_LEVEL_ID);
    let off = accountability_bundle(crate::startup::OFF_LEVEL_ID);
    push_accountability(&on);
    net_set_dns_sink_uids(vec![77]).expect("browser sink");
    net_block_uid(9).expect("manual block");

    let browser_dns = net_on_packet(
        77,
        "com.example.cromite".to_owned(),
        dns_packet("anywhere.example"),
        1,
    )
    .expect("browser dns");
    assert!(has_sink(&browser_dns.bytes));
    let browser_udp = ipv4_udp([1, 2, 3, 9], 9, b"z");
    assert_eq!(
        net_on_packet(77, "com.example.cromite".to_owned(), browser_udp.clone(), 1)
            .expect("browser packet")
            .tag,
        "drop"
    );
    assert_eq!(
        net_on_packet(9, "com.notes".to_owned(), browser_udp.clone(), 1)
            .expect("manual packet")
            .tag,
        "drop"
    );

    push_accountability(&off);
    let paused_dns = net_on_packet(
        77,
        "com.example.cromite".to_owned(),
        dns_packet("anywhere.example"),
        1,
    )
    .expect("paused dns");
    assert!(!has_sink(&paused_dns.bytes));
    assert_eq!(
        net_on_packet(77, "com.example.cromite".to_owned(), browser_udp.clone(), 1)
            .expect("paused browser")
            .tag,
        "straight"
    );
    assert_eq!(
        net_on_packet(9, "com.notes".to_owned(), browser_udp.clone(), 1)
            .expect("manual stays")
            .tag,
        "drop"
    );

    push_accountability(&on);
    let again = net_on_packet(
        77,
        "com.example.cromite".to_owned(),
        dns_packet("anywhere.example"),
        1,
    )
    .expect("browser dns again");
    assert!(has_sink(&again.bytes));
    assert_eq!(
        net_on_packet(77, "com.example.cromite".to_owned(), browser_udp.clone(), 1)
            .expect("browser packet again")
            .tag,
        "drop"
    );
    assert_eq!(
        net_on_packet(9, "com.notes".to_owned(), browser_udp, 1)
            .expect("manual still")
            .tag,
        "drop"
    );
}

fn accountability_bundle(active: &str) -> PolicyBundle {
    let mut bundle = with_sink(vec![host_flow("site-block", "blocked.example"), app_flow()]);
    bundle.commitment = Some(lockin_proto::commitment::v1::Commitment {
        active_level_id: active.to_owned(),
        levels: vec![
            lockin_proto::commitment::v1::CommitmentLevel {
                id: crate::startup::OFF_LEVEL_ID.to_owned(),
                rank: 0,
                ..lockin_proto::commitment::v1::CommitmentLevel::default()
            },
            lockin_proto::commitment::v1::CommitmentLevel {
                id: crate::startup::DEMO_LEVEL_ID.to_owned(),
                rank: 1,
                ..lockin_proto::commitment::v1::CommitmentLevel::default()
            },
        ],
        ..lockin_proto::commitment::v1::Commitment::default()
    });
    bundle
}

fn push_accountability(bundle: &PolicyBundle) {
    net_apply_bundle(bundle.encode_to_vec()).expect("apply");
    let packages = net_app_block_packages(bundle.encode_to_vec(), 1, 0).expect("packages");
    let uids = if packages.is_empty() {
        Vec::new()
    } else {
        vec![42]
    };
    net_set_rule_uids(uids).expect("uids");
}

fn list_bundle(installed: bool, allowed: &[&str], except: &[&str]) -> PolicyBundle {
    let mut flow = crate::flows::selector_flow(
        "ads",
        "Ads",
        "lock-in.extension.list.ads",
        "list",
        "ads",
        "This list is blocked.",
        "detail",
    );
    flow.exceptions = allowed
        .iter()
        .chain(except)
        .map(|key| SelectorRef {
            extension_id: "lock-in.extension.list.ads".to_owned(),
            kind: HOST_KIND.to_owned(),
            key: (*key).to_owned(),
            ..SelectorRef::default()
        })
        .collect();
    let mut bundle = with_sink(vec![flow]);
    if installed {
        bundle.extensions.push(InstalledExtension {
            enabled: true,
            manifest: Some(lockin_proto::extension::v1::ExtensionManifest {
                id: "lock-in.extension.list.ads".to_owned(),
                ..lockin_proto::extension::v1::ExtensionManifest::default()
            }),
            ..InstalledExtension::default()
        });
    }
    bundle
}

fn quic_packet(name: &str) -> Vec<u8> {
    ipv4_udp([1, 2, 3, 4], 443, &lockin_netcore::client_initial(name))
}

#[test]
fn context_aware_bundle_and_packages_respect_prayer_signal_and_local_offset() {
    use lockin_proto::common::v1::{
        Comparison, ComparisonOp, DayOfWeek, Value, WeeklyWindow, value,
    };
    use lockin_proto::extension::v1::SignalValue;
    use lockin_proto::policy::v1::{Gate, ScheduleGate, SignalGate, gate};

    let _guard = lock_session();
    let public = device_public_key(SEED.to_vec()).expect("public key");
    net_open(
        public,
        NetworkPolicy {
            mode: i32::from(NetworkMode::FullVpn),
            unresolved: i32::from(UnresolvedAction::Allow),
            ..NetworkPolicy::default()
        }
        .encode_to_vec(),
        NetworkProtections::default().encode_to_vec(),
    )
    .expect("session opens");

    // Fail-closed morning prayer rule blocking Discord app and host until morning_done=true.
    let mut prayer_flow = host_flow("morning_prayers", "discord.com");
    prayer_flow.selects.push(SelectorRef {
        extension_id: APPS_EXTENSION.to_owned(),
        kind: APP_KIND.to_owned(),
        key: "com.discord".to_owned(),
        ..SelectorRef::default()
    });
    prayer_flow.gate = Some(Gate {
        kind: Some(gate::Kind::Signal(SignalGate {
            extension_id: "lock-in.extension.com.lychnikon.app".to_owned(),
            signal_id: "morning_done".to_owned(),
            key: String::new(),
            comparison: Some(Comparison {
                op: ComparisonOp::Eq.into(),
                operand: Some(Value {
                    kind: Some(value::Kind::BoolValue(false)),
                }),
            }),
            when_missing: true,
        })),
        ..Gate::default()
    });

    let bundle = PolicyBundle {
        flows: vec![prayer_flow],
        ..with_sink(Vec::new())
    };
    let encoded = bundle.encode_to_vec();

    // Missing signal -> fail-closed: blocks both DNS and app UID.
    let missing_ctx = EvalContext {
        now_unix_ms: 1_700_000_000_000,
        ..EvalContext::default()
    }
    .encode_to_vec();
    net_apply_bundle_with_context(encoded.clone(), missing_ctx.clone()).expect("apply missing");
    assert!(has_sink(&query("discord.com").bytes));
    assert_eq!(
        net_app_block_packages_with_context(encoded.clone(), missing_ctx).expect("missing"),
        vec!["com.discord".to_owned()]
    );

    // morning_done = true -> unblocks both DNS and app UID immediately.
    let done_ctx = EvalContext {
        now_unix_ms: 1_700_000_000_000,
        signals: vec![SignalValue {
            extension_id: "lock-in.extension.com.lychnikon.app".to_owned(),
            signal_id: "morning_done".to_owned(),
            key: String::new(),
            value: Some(Value {
                kind: Some(value::Kind::BoolValue(true)),
            }),
            ..SignalValue::default()
        }],
        ..EvalContext::default()
    }
    .encode_to_vec();
    net_apply_bundle_with_context(encoded.clone(), done_ctx.clone()).expect("apply done");
    assert!(!has_sink(&query("discord.com").bytes));
    assert!(
        net_app_block_packages_with_context(encoded, done_ctx)
            .expect("done")
            .is_empty()
    );

    // Local-timezone schedule rule: 08:00-10:00 local time.
    // 14:00 UTC is 09:00 at UTC-5 (-300 min -> inside window) and 14:00 at UTC+0 (outside).
    let mut sched_flow = host_flow("morning_focus", "discord.com");
    sched_flow.selects.push(SelectorRef {
        extension_id: APPS_EXTENSION.to_owned(),
        kind: APP_KIND.to_owned(),
        key: "com.discord".to_owned(),
        ..SelectorRef::default()
    });
    sched_flow.gate = Some(Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                days: vec![
                    DayOfWeek::Sunday.into(),
                    DayOfWeek::Monday.into(),
                    DayOfWeek::Tuesday.into(),
                    DayOfWeek::Wednesday.into(),
                    DayOfWeek::Thursday.into(),
                    DayOfWeek::Friday.into(),
                    DayOfWeek::Saturday.into(),
                ],
                start_minute: 8 * 60,
                end_minute: 10 * 60,
                all_day: false,
            }],
        })),
        ..Gate::default()
    });
    let sched_bundle = PolicyBundle {
        flows: vec![sched_flow],
        ..with_sink(Vec::new())
    }
    .encode_to_vec();
    let utc_14_00_ms: i64 = 14 * 3_600 * 1_000;
    let est_ctx = EvalContext {
        now_unix_ms: utc_14_00_ms,
        utc_offset_minutes: -300,
        ..EvalContext::default()
    }
    .encode_to_vec();
    net_apply_bundle_with_context(sched_bundle.clone(), est_ctx.clone()).expect("apply est");
    assert!(has_sink(&query("discord.com").bytes));
    assert_eq!(
        net_app_block_packages_with_context(sched_bundle.clone(), est_ctx).expect("est"),
        vec!["com.discord".to_owned()]
    );

    let utc_ctx = EvalContext {
        now_unix_ms: utc_14_00_ms,
        utc_offset_minutes: 0,
        ..EvalContext::default()
    }
    .encode_to_vec();
    net_apply_bundle_with_context(sched_bundle.clone(), utc_ctx.clone()).expect("apply utc");
    assert!(!has_sink(&query("discord.com").bytes));
    assert!(
        net_app_block_packages_with_context(sched_bundle, utc_ctx)
            .expect("utc")
            .is_empty()
    );
}

#[test]
fn stale_site_list_index_cannot_sinkhole_gateway_discord_gg_while_explicit_rule_still_can() {
    let _guard = lock_session();
    let public = device_public_key(SEED.to_vec()).expect("public key");
    net_open(
        public,
        NetworkPolicy {
            mode: i32::from(NetworkMode::FullVpn),
            unresolved: i32::from(UnresolvedAction::Allow),
            ..NetworkPolicy::default()
        }
        .encode_to_vec(),
        NetworkProtections::default().encode_to_vec(),
    )
    .expect("session opens");

    let dir = std::env::temp_dir().join(format!("lockin-stale-discord-gg-{}", std::process::id()));
    let list_dir = dir.join("site-lists");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&list_dir).expect("mkdir");
    std::fs::write(
        list_dir.join("anime-sites.idx"),
        lockin_netcore::encode_hosts(&["anime.example".to_owned(), "discord.gg".to_owned()]),
    )
    .expect("write stale idx");
    crate::lists::note_site_list_dir(dir.to_string_lossy().into_owned());

    let mut bundle = with_sink(Vec::new());
    bundle
        .extensions
        .push(lockin_proto::extension::v1::InstalledExtension {
            manifest: Some(lockin_proto::extension::v1::ExtensionManifest {
                id: "lock-in.extension.list.anime-sites".to_owned(),
                ..lockin_proto::extension::v1::ExtensionManifest::default()
            }),
            enabled: true,
            ..lockin_proto::extension::v1::InstalledExtension::default()
        });
    bundle.flows.push(crate::flows::selector_flow(
        "anime",
        "Anime Sites",
        "lock-in.extension.list.anime-sites",
        "list",
        "anime-sites",
        "Blocked",
        "detail",
    ));

    let ctx = EvalContext {
        now_unix_ms: 1_700_000_000_000,
        ..EvalContext::default()
    }
    .encode_to_vec();
    net_apply_bundle_with_context(bundle.encode_to_vec(), ctx.clone()).expect("apply");

    // Stale discord.gg entry in anime-sites.idx must NOT sinkhole gateway.discord.gg,
    // while real anime.example in the same index stays sinkholed.
    assert!(has_sink(&query("anime.example").bytes));
    assert!(!has_sink(&query("gateway.discord.gg").bytes));
    assert!(!has_sink(&query("discord.gg").bytes));

    // Explicit host rule for discord.gg MUST still sinkhole gateway.discord.gg.
    bundle
        .flows
        .push(host_flow("explicit_discord_gg", "discord.gg"));
    net_apply_bundle_with_context(bundle.encode_to_vec(), ctx).expect("apply explicit");
    assert!(has_sink(&query("gateway.discord.gg").bytes));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn youtube_whole_host_block_expands_media_alt_frontends_and_respects_scopes_and_exceptions() {
    let dir = std::env::temp_dir().join(format!("lockin-hosts-alt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("site-lists")).expect("mkdir");
    let dir_str = dir.to_string_lossy().into_owned();
    crate::lists::note_site_list_dir(dir_str.clone());

    std::fs::write(
        dir.join("site-lists/alt-src-libredirect.body.tmp"),
        r#"{"invidious": {"clearnet": ["https://inv.nadeko.net", "https://inv.exempt.example"]}}"#,
    )
    .expect("write");
    crate::alt_frontends::sync_alt_frontends(
        dir_str.clone(),
        "libredirect".to_owned(),
        String::new(),
        1000,
    )
    .expect("sync");
    crate::domain_profiles::record_frontend_detection(
        dir_str.clone(),
        "latched-inv.example.org".to_owned(),
        "youtube".to_owned(),
        "invidious".to_owned(),
        1000,
    )
    .expect("latch");

    // 1. Path-scoped youtube.com/shorts must NOT expand to googlevideo.com or alt-frontends.
    let mut shorts_flow = host_flow("yt_shorts", "youtube.com");
    shorts_flow.selects[0]
        .params
        .insert("path".to_owned(), "/shorts".to_owned());
    let shorts_rules = host_rules_at(
        &PolicyBundle {
            flows: vec![shorts_flow],
            ..PolicyBundle::default()
        },
        &EvalContext::default(),
    );
    assert!(shorts_rules.blocked_services.is_empty());
    assert!(!shorts_rules.blocks.iter().any(|h| h == "googlevideo.com"));

    // 2. App-only com.google.android.youtube must NOT sinkhole youtube.com or alt-frontends.
    let app_only = crate::flows::selector_flow(
        "yt_app",
        "YouTube App",
        APPS_EXTENSION,
        APP_KIND,
        "com.google.android.youtube",
        "Blocked",
        "detail",
    );
    let app_rules = host_rules_at(
        &PolicyBundle {
            flows: vec![app_only],
            ..PolicyBundle::default()
        },
        &EvalContext::default(),
    );
    assert!(app_rules.blocked_services.is_empty());
    assert!(app_rules.blocks.is_empty());

    // 3. Whole-host youtube.com block expands media_hosts, synced alt-frontends,
    // farside.link, and latched domain-profiles.pb, while honoring exceptions & NAMIDA_ALLOW_HOSTS.
    let mut yt_flow = host_flow("yt_web", "youtube.com");
    yt_flow.exceptions.push(SelectorRef {
        extension_id: "lockin.builtin.web".to_owned(),
        kind: HOST_KIND.to_owned(),
        key: "inv.exempt.example".to_owned(),
        ..SelectorRef::default()
    });
    let mut bundle = with_sink(vec![yt_flow]);
    let _guard = lock_session();
    let public = device_public_key(SEED.to_vec()).expect("public key");
    net_open(
        public,
        NetworkPolicy {
            mode: i32::from(NetworkMode::FullVpn),
            unresolved: i32::from(UnresolvedAction::Allow),
            ..NetworkPolicy::default()
        }
        .encode_to_vec(),
        NetworkProtections::default().encode_to_vec(),
    )
    .expect("session opens");
    let ctx_bytes = EvalContext {
        now_unix_ms: 1_700_000_000_000,
        ..EvalContext::default()
    }
    .encode_to_vec();
    net_apply_bundle_with_context(bundle.encode_to_vec(), ctx_bytes.clone()).expect("apply");

    assert!(has_sink(&query("youtube.com").bytes));
    assert!(has_sink(&query("youtube-nocookie.com").bytes));
    assert!(has_sink(&query("rr1.googlevideo.com").bytes));
    assert!(has_sink(&query("inv.nadeko.net").bytes));
    assert!(has_sink(&query("latched-inv.example.org").bytes));
    assert!(has_sink(&query("farside.link").bytes));
    // Flow exception exempts inv.exempt.example.
    assert!(!has_sink(&query("inv.exempt.example").bytes));

    // Namida keeps googlevideo.com access via NAMIDA_ALLOW_HOSTS while other apps remain blocked.
    bundle
        .extensions
        .push(lockin_proto::extension::v1::InstalledExtension {
            manifest: Some(lockin_proto::extension::v1::ExtensionManifest {
                id: NAMIDA_EXTENSION.to_owned(),
                ..lockin_proto::extension::v1::ExtensionManifest::default()
            }),
            enabled: true,
            ..lockin_proto::extension::v1::InstalledExtension::default()
        });
    net_apply_bundle_with_context(bundle.encode_to_vec(), ctx_bytes).expect("apply namida");
    crate::net::with_live(|session, _scratch| {
        assert!(session.name_blocked_for("probe", "rr1.googlevideo.com"));
        assert!(!session.name_blocked_for(NAMIDA_PACKAGE, "rr1.googlevideo.com"));
        assert!(!session.name_blocked_for("namida", "rr1.googlevideo.com"));
        Ok(())
    })
    .expect("session check");

    // 4. App profile service_ids propagates into VPN UID block packages.
    crate::hold::apply_app_classification(
        dir_str,
        "com.example.newyt".to_owned(),
        vec!["entertainment".to_owned()],
        false,
        1000,
        vec!["youtube".to_owned()],
    )
    .expect("classify");
    let yt_app_bundle = PolicyBundle {
        flows: vec![crate::flows::selector_flow(
            "yt_app",
            "YouTube",
            APPS_EXTENSION,
            APP_KIND,
            "com.google.android.youtube",
            "Blocked",
            "detail",
        )],
        ..PolicyBundle::default()
    };
    let blocked_pkgs = block_packages_at(&yt_app_bundle, &EvalContext::default());
    assert!(blocked_pkgs.iter().any(|p| p == "com.example.newyt"));

    let _ = std::fs::remove_dir_all(&dir);
}

fn wg_text() -> String {
    "\
[Interface]
PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=
Address = 10.0.0.2/32
MTU = 1280

[Peer]
PublicKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=
Endpoint = 203.0.113.10:51820
AllowedIPs = 0.0.0.0/0
PersistentKeepalive = 25
"
    .to_owned()
}
