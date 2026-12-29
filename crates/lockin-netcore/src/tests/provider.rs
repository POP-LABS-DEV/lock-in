use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use lockin_proto::network::v1::{
    ProviderCatalog, ProviderCredentials, ProviderProtocol, ProviderServer, ServerFilter,
    VpnProvider,
};

use crate::provider::{
    CandidateEndpoint, CredentialHealthStatus, CredentialManager, MockRttProbe,
    PrivateLatencyConfig, ProviderCredentialsExt, ProviderError, calculate_ewma, calculate_jitter,
    filter_catalog, filter_servers, generate_x25519_keypair, parse_catalog, parse_ivpn_catalog,
    parse_mullvad_catalog, parse_proton_catalog, parse_surfshark_catalog,
    sample_candidates_private, select_best_server, sort_by_country_and_city, sort_by_latency,
    sort_by_load,
};

// ============================================================================
// 1. Catalog Ingestion Tests
// ============================================================================

#[test]
fn test_surfshark_catalog_ingestion() {
    let json = r#"[
        {
            "id": "us-nyc-wg01",
            "connectionName": "us-nyc.prod.surfshark.com",
            "countryCode": "US",
            "location": "New York",
            "pubKey": "xXxXSurfsharkPubKeyBase64NYC1234567890123456=",
            "entryIp": "198.51.100.10",
            "exitIp": "198.51.100.11",
            "load": 28,
            "status": "online",
            "type": "wireguard"
        },
        {
            "id": "de-fra-ovpn01",
            "connectionName": "de-fra.prod.surfshark.com",
            "countryCode": "DE",
            "location": "Frankfurt",
            "pubKey": "",
            "entryIp": "198.51.100.20",
            "exitIp": "198.51.100.21",
            "load": 64,
            "status": "online",
            "type": "openvpn"
        },
        {
            "id": "offline-node",
            "connectionName": "offline.prod.surfshark.com",
            "countryCode": "JP",
            "location": "Tokyo",
            "status": "offline"
        }
    ]"#;

    let catalog = parse_surfshark_catalog(json, 1_700_000_000_000).unwrap();
    assert_eq!(catalog.servers.len(), 2);
    assert_eq!(catalog.catalog_version, "surfshark-v1");

    let nyc = &catalog.servers[0];
    assert_eq!(nyc.server_id, "us-nyc-wg01");
    assert_eq!(nyc.hostname, "us-nyc.prod.surfshark.com");
    assert_eq!(nyc.country_code, "US");
    assert_eq!(nyc.city, "New York");
    assert_eq!(
        nyc.public_key,
        "xXxXSurfsharkPubKeyBase64NYC1234567890123456="
    );
    assert_eq!(nyc.entry_ip, "198.51.100.10");
    assert_eq!(nyc.exit_ip, "198.51.100.11");
    assert_eq!(nyc.load_percent, 28);
    assert_eq!(nyc.provider, i32::from(VpnProvider::Surfshark));
    assert!(
        nyc.supported_protocols
            .contains(&i32::from(ProviderProtocol::Wireguard))
    );

    let fra = &catalog.servers[1];
    assert_eq!(fra.server_id, "de-fra-ovpn01");
    assert_eq!(fra.country_code, "DE");
    assert_eq!(fra.city, "Frankfurt");
    assert_eq!(fra.load_percent, 64);
    assert!(
        fra.supported_protocols
            .contains(&i32::from(ProviderProtocol::Openvpn))
    );
}

#[test]
fn test_proton_catalog_ingestion() {
    let json = r#"{
        "Code": 1000,
        "LogicalServers": [
            {
                "ID": "US-FREE#1",
                "Name": "US-FREE#1",
                "EntryCountry": "US",
                "City": "New York",
                "Domain": "us-free-01.protonvpn.net",
                "Tier": 0,
                "Load": 45,
                "Status": 1,
                "Servers": [
                    {
                        "EntryIP": "185.159.157.1",
                        "ExitIP": "185.159.157.2",
                        "X25519PublicKey": "ProtonPublicKeyFreeNode1Base6412345678901="
                    }
                ]
            },
            {
                "ID": "CH-PLUS#1",
                "Name": "CH-PLUS#1",
                "EntryCountry": "CH",
                "City": "Zurich",
                "Domain": "ch-plus-01.protonvpn.net",
                "Tier": 2,
                "Load": 72,
                "Status": 1,
                "Servers": [
                    {
                        "EntryIP": "185.159.158.1",
                        "ExitIP": "185.159.158.2",
                        "X25519PublicKey": "ProtonPublicKeyPlusNode1Base6412345678901="
                    }
                ]
            },
            {
                "ID": "MAINTENANCE#1",
                "Name": "MAINTENANCE#1",
                "EntryCountry": "NL",
                "City": "Amsterdam",
                "Status": 0,
                "Servers": []
            }
        ]
    }"#;

    let catalog = parse_proton_catalog(json, 1_700_000_000_000).unwrap();
    assert_eq!(catalog.servers.len(), 2);
    assert_eq!(catalog.catalog_version, "proton-v1");

    let free = &catalog.servers[0];
    assert_eq!(free.server_id, "US-FREE#1");
    assert_eq!(free.country_code, "US");
    assert_eq!(free.city, "New York");
    assert_eq!(free.hostname, "us-free-01.protonvpn.net");
    assert!(!free.premium_only);
    assert_eq!(free.load_percent, 45);
    assert_eq!(free.entry_ip, "185.159.157.1");
    assert_eq!(free.exit_ip, "185.159.157.2");
    assert_eq!(
        free.public_key,
        "ProtonPublicKeyFreeNode1Base6412345678901="
    );
    assert_eq!(free.provider, i32::from(VpnProvider::Proton));

    let plus = &catalog.servers[1];
    assert_eq!(plus.server_id, "CH-PLUS#1");
    assert_eq!(plus.country_code, "CH");
    assert_eq!(plus.city, "Zurich");
    assert!(plus.premium_only);
    assert_eq!(plus.load_percent, 72);
}

#[test]
fn test_ivpn_catalog_ingestion() {
    let json = r#"{
        "servers": [
            {
                "gateway": "us-ny.wg.ivpn.net",
                "country_code": "US",
                "city": "New York",
                "wireguard_public_key": "IvpnWgPublicKeyBase64NYC1234567890123456=",
                "ip_address": "198.51.100.40",
                "load": 18,
                "is_active": true,
                "openvpn_ports": [1194, 443],
                "wireguard_ports": [2049, 53]
            },
            {
                "gateway": "gb-lon.wg.ivpn.net",
                "country_code": "GB",
                "city": "London",
                "wireguard_public_key": "IvpnWgPublicKeyBase64LON1234567890123456=",
                "ip_address": "198.51.100.50",
                "load": 52,
                "is_active": true,
                "openvpn_ports": [1194],
                "wireguard_ports": [2049]
            },
            {
                "gateway": "de-fra.wg.ivpn.net",
                "country_code": "DE",
                "city": "Frankfurt",
                "is_active": false
            }
        ]
    }"#;

    let catalog = parse_ivpn_catalog(json, 1_700_000_000_000).unwrap();
    assert_eq!(catalog.servers.len(), 2);
    assert_eq!(catalog.catalog_version, "ivpn-v1");

    let ny = &catalog.servers[0];
    assert_eq!(ny.server_id, "us-ny.wg.ivpn.net");
    assert_eq!(ny.country_code, "US");
    assert_eq!(ny.city, "New York");
    assert_eq!(ny.entry_ip, "198.51.100.40");
    assert_eq!(ny.load_percent, 18);
    assert_eq!(ny.provider, i32::from(VpnProvider::Ivpn));
    assert!(
        ny.supported_protocols
            .contains(&i32::from(ProviderProtocol::Wireguard))
    );
    assert!(
        ny.supported_protocols
            .contains(&i32::from(ProviderProtocol::Openvpn))
    );

    let lon = &catalog.servers[1];
    assert_eq!(lon.server_id, "gb-lon.wg.ivpn.net");
    assert_eq!(lon.country_code, "GB");
    assert_eq!(lon.city, "London");
    assert_eq!(lon.load_percent, 52);
}

#[test]
fn test_mullvad_catalog_ingestion() {
    let json = r#"[
        {
            "hostname": "us-nyc-wg-001",
            "country_code": "us",
            "country_name": "USA",
            "city_code": "nyc",
            "city_name": "New York",
            "active": true,
            "owned": true,
            "provider": "m247",
            "ipv4_addr_in": "198.51.100.60",
            "ipv6_addr_in": "2001:db8::60",
            "network_port_speed": 10,
            "pubkey": "MullvadWgPublicKeyBase64NYC1234567890123=",
            "type": "wireguard",
            "load": 22
        },
        {
            "hostname": "se-mma-ovpn-001",
            "country_code": "se",
            "country_name": "Sweden",
            "city_code": "mma",
            "city_name": "Malmo",
            "active": true,
            "owned": true,
            "ipv4_addr_in": "198.51.100.70",
            "type": "openvpn",
            "load": 40
        },
        {
            "hostname": "inactive-relay",
            "country_code": "de",
            "active": false
        }
    ]"#;

    let catalog = parse_mullvad_catalog(json, 1_700_000_000_000).unwrap();
    assert_eq!(catalog.servers.len(), 2);
    assert_eq!(catalog.catalog_version, "mullvad-v1");

    let nyc = &catalog.servers[0];
    assert_eq!(nyc.server_id, "us-nyc-wg-001");
    assert_eq!(nyc.country_code, "US");
    assert_eq!(nyc.city, "New York");
    assert_eq!(nyc.entry_ip, "198.51.100.60");
    assert_eq!(nyc.public_key, "MullvadWgPublicKeyBase64NYC1234567890123=");
    assert_eq!(nyc.load_percent, 22);
    assert_eq!(nyc.ip_addresses, vec!["198.51.100.60", "2001:db8::60"]);
    assert_eq!(nyc.provider, i32::from(VpnProvider::Mullvad));
    assert!(
        nyc.supported_protocols
            .contains(&i32::from(ProviderProtocol::Wireguard))
    );

    let mma = &catalog.servers[1];
    assert_eq!(mma.server_id, "se-mma-ovpn-001");
    assert_eq!(mma.country_code, "SE");
    assert_eq!(mma.city, "Malmo");
    assert_eq!(mma.load_percent, 40);
    assert!(
        mma.supported_protocols
            .contains(&i32::from(ProviderProtocol::Openvpn))
    );
}

#[test]
fn test_polymorphic_parse_catalog_and_errors() {
    let json = r#"[{"hostname": "nl-ams-01", "country_code": "nl", "city_name": "Amsterdam", "active": true, "ipv4_addr_in": "1.2.3.4", "type": "wireguard"}]"#;
    let catalog = parse_catalog(VpnProvider::Mullvad, json, 1_000).unwrap();
    assert_eq!(catalog.servers.len(), 1);
    assert_eq!(catalog.servers[0].country_code, "NL");

    let bad_json = "{ this is not json";
    let err = parse_catalog(VpnProvider::Mullvad, bad_json, 1_000).unwrap_err();
    assert!(matches!(err, ProviderError::InvalidCatalogJson(_)));

    let err_unsupported = parse_catalog(VpnProvider::Unspecified, json, 1_000).unwrap_err();
    assert!(matches!(
        err_unsupported,
        ProviderError::UnsupportedProvider(_)
    ));
}

// ============================================================================
// 2. Server Filtering and Sorting Tests
// ============================================================================

fn sample_servers() -> Vec<ProviderServer> {
    vec![
        ProviderServer {
            server_id: "us-nyc-01".to_string(),
            provider: i32::from(VpnProvider::Surfshark),
            country_code: "US".to_string(),
            city: "New York".to_string(),
            hostname: "us-nyc-01.vpn".to_string(),
            ip_addresses: vec!["198.51.100.1".to_string()],
            public_key: "key1".to_string(),
            supported_protocols: vec![i32::from(ProviderProtocol::Wireguard)],
            entry_ip: "198.51.100.1".to_string(),
            exit_ip: "198.51.100.1".to_string(),
            load_percent: 25,
            premium_only: false,
            favorite: true,
        },
        ProviderServer {
            server_id: "us-lax-01".to_string(),
            provider: i32::from(VpnProvider::Surfshark),
            country_code: "US".to_string(),
            city: "Los Angeles".to_string(),
            hostname: "us-lax-01.vpn".to_string(),
            ip_addresses: vec!["198.51.100.2".to_string()],
            public_key: "key2".to_string(),
            supported_protocols: vec![
                i32::from(ProviderProtocol::Wireguard),
                i32::from(ProviderProtocol::Openvpn),
            ],
            entry_ip: "198.51.100.2".to_string(),
            exit_ip: "198.51.100.2".to_string(),
            load_percent: 65,
            premium_only: false,
            favorite: false,
        },
        ProviderServer {
            server_id: "de-fra-01".to_string(),
            provider: i32::from(VpnProvider::Mullvad),
            country_code: "DE".to_string(),
            city: "Frankfurt".to_string(),
            hostname: "de-fra-01.vpn".to_string(),
            ip_addresses: vec!["198.51.100.3".to_string()],
            public_key: "key3".to_string(),
            supported_protocols: vec![i32::from(ProviderProtocol::Openvpn)],
            entry_ip: "198.51.100.3".to_string(),
            exit_ip: "198.51.100.3".to_string(),
            load_percent: 15,
            premium_only: false,
            favorite: false,
        },
    ]
}

#[test]
fn test_filter_by_country_and_city() {
    let servers = sample_servers();

    let us_filter = ServerFilter {
        country_code: "us".to_string(), // case-insensitive
        ..Default::default()
    };
    let us_matches = filter_servers(&servers, &us_filter);
    assert_eq!(us_matches.len(), 2);
    assert!(us_matches.iter().all(|s| s.country_code == "US"));

    let catalog = ProviderCatalog {
        servers: servers.clone(),
        updated_at_unix_ms: 1_000,
        catalog_version: "v1".to_string(),
    };
    let cat_matches = filter_catalog(&catalog, &us_filter);
    assert_eq!(cat_matches.len(), 2);

    let city_filter = ServerFilter {
        city: "angeles".to_string(), // substring match
        ..Default::default()
    };
    let city_matches = filter_servers(&servers, &city_filter);
    assert_eq!(city_matches.len(), 1);
    assert_eq!(city_matches[0].server_id, "us-lax-01");
}

#[test]
fn test_filter_by_max_load_and_protocol() {
    let servers = sample_servers();

    let load_filter = ServerFilter {
        max_load: 30,
        ..Default::default()
    };
    let low_load = filter_servers(&servers, &load_filter);
    assert_eq!(low_load.len(), 2);
    assert!(low_load.iter().all(|s| s.load_percent <= 30));

    let wg_filter = ServerFilter {
        supported_protocol: i32::from(ProviderProtocol::Wireguard),
        ..Default::default()
    };
    let wg_servers = filter_servers(&servers, &wg_filter);
    assert_eq!(wg_servers.len(), 2);
    assert!(wg_servers.iter().all(|s| {
        s.supported_protocols
            .contains(&i32::from(ProviderProtocol::Wireguard))
    }));

    let ovpn_filter = ServerFilter {
        supported_protocol: i32::from(ProviderProtocol::Openvpn),
        ..Default::default()
    };
    let ovpn_servers = filter_servers(&servers, &ovpn_filter);
    assert_eq!(ovpn_servers.len(), 2);
    assert!(ovpn_servers.iter().any(|s| s.server_id == "de-fra-01"));
}

#[test]
fn test_filter_by_favorites() {
    let servers = sample_servers();

    let fav_filter = ServerFilter {
        favorites_only: true,
        ..Default::default()
    };
    let favs = filter_servers(&servers, &fav_filter);
    assert_eq!(favs.len(), 1);
    assert_eq!(favs[0].server_id, "us-nyc-01");
}

#[test]
fn test_sorting_servers() {
    let mut servers = sample_servers();

    sort_by_load(&mut servers);
    assert_eq!(servers[0].server_id, "de-fra-01"); // load 15
    assert_eq!(servers[1].server_id, "us-nyc-01"); // load 25
    assert_eq!(servers[2].server_id, "us-lax-01"); // load 65

    sort_by_country_and_city(&mut servers);
    assert_eq!(servers[0].country_code, "DE");
    assert_eq!(servers[1].city, "Los Angeles");
    assert_eq!(servers[2].city, "New York");

    let mut latencies = HashMap::new();
    latencies.insert("us-nyc-01".to_string(), 12);
    latencies.insert("de-fra-01".to_string(), 95);
    latencies.insert("us-lax-01".to_string(), 45);

    sort_by_latency(&mut servers, &latencies);
    assert_eq!(servers[0].server_id, "us-nyc-01"); // 12ms
    assert_eq!(servers[1].server_id, "us-lax-01"); // 45ms
    assert_eq!(servers[2].server_id, "de-fra-01"); // 95ms

    let best = select_best_server(&servers, Some(&latencies)).unwrap();
    assert_eq!(best.server_id, "us-nyc-01");
}

// ============================================================================
// 3. Private Latency Measurement Tests
// ============================================================================

#[test]
fn test_calculate_ewma_and_jitter() {
    let ewma1 = calculate_ewma(None, 100.0, 0.3);
    assert!((ewma1 - 100.0).abs() < f64::EPSILON);

    let ewma2 = calculate_ewma(Some(100.0), 50.0, 0.3);
    // 0.3 * 50.0 + 0.7 * 100.0 = 15.0 + 70.0 = 85.0
    assert!((ewma2 - 85.0).abs() < f64::EPSILON);

    let identical_rtts = [30, 30, 30];
    assert_eq!(calculate_jitter(&identical_rtts), 0);

    let varying_rtts = [20, 30, 25];
    // |20 - 30| = 10, |30 - 25| = 5. Avg = (10 + 5) / 2 = 7
    assert_eq!(calculate_jitter(&varying_rtts), 7);
}

#[test]
fn test_private_sampling_bounds_candidate_pool() {
    let mut candidates = Vec::new();
    for i in 0..12 {
        candidates.push(CandidateEndpoint::new(
            format!("server-{i}"),
            IpAddr::V4(Ipv4Addr::new(198, 51, 100, i)),
            51820,
        ));
    }

    let config = PrivateLatencyConfig {
        max_candidates: 3,
        probes_per_candidate: 1,
        probe_timeout: Duration::from_millis(50),
        inter_probe_delay: Duration::ZERO,
        ewma_alpha: 0.3,
    };

    let mut mock_rtts = HashMap::new();
    for c in &candidates {
        mock_rtts.insert(c.endpoint, vec![Some(Duration::from_millis(20))]);
    }
    let probe = MockRttProbe::new(mock_rtts);

    let samples = sample_candidates_private(&candidates, &config, &probe, 1_000).unwrap();
    // Clamped strictly to max_candidates (3)
    assert_eq!(samples.len(), 3);
    assert_eq!(samples[0].server_id, "server-0");
    assert_eq!(samples[1].server_id, "server-1");
    assert_eq!(samples[2].server_id, "server-2");
}

#[test]
fn test_private_sampling_measurements_and_loss() {
    let c1 = CandidateEndpoint::new("good-server", IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 51820);
    let c2 = CandidateEndpoint::new(
        "lossy-server",
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)),
        51820,
    );
    let candidates = vec![c1.clone(), c2.clone()];

    let mut mock_rtts = HashMap::new();
    mock_rtts.insert(c1.endpoint, vec![Some(Duration::from_millis(25))]);
    mock_rtts.insert(
        c2.endpoint,
        vec![None], // Timeout
    );

    let probe = MockRttProbe::new(mock_rtts);
    let config = PrivateLatencyConfig {
        max_candidates: 4,
        probes_per_candidate: 1,
        probe_timeout: Duration::from_millis(100),
        inter_probe_delay: Duration::ZERO,
        ewma_alpha: 0.3,
    };

    let samples = sample_candidates_private(&candidates, &config, &probe, 5_000).unwrap();
    assert_eq!(samples.len(), 2);

    let good = &samples[0];
    assert_eq!(good.server_id, "good-server");
    assert_eq!(good.min_rtt_ms, 25);
    assert_eq!(good.median_rtt_ms, 25);
    assert_eq!(good.packet_loss_percent, 0.0);

    let lossy = &samples[1];
    assert_eq!(lossy.server_id, "lossy-server");
    assert_eq!(lossy.min_rtt_ms, u32::MAX);
    assert_eq!(lossy.packet_loss_percent, 100.0);
}

// ============================================================================
// 4. WireGuard Key Rotation & Credential Lifecycle Tests
// ============================================================================

#[test]
fn test_generate_x25519_keypair_validity_and_clamping() {
    let now = 1_700_000_000_000;
    let keypair1 = generate_x25519_keypair(now).unwrap();
    let keypair2 = generate_x25519_keypair(now).unwrap();

    // Verify uniqueness
    assert_ne!(keypair1.private_key, keypair2.private_key);
    assert_ne!(keypair1.public_key, keypair2.public_key);

    // Verify RFC 7748 clamping
    assert_eq!(
        keypair1.private_key[0] & 0b1111_1000,
        keypair1.private_key[0]
    );
    assert_eq!(
        keypair1.private_key[31] & 0b0111_1111,
        keypair1.private_key[31]
    );
    assert_eq!(keypair1.private_key[31] & 0b0100_0000, 0b0100_0000);

    // Verify Base64 outputs are 44 characters (32 bytes standard base64)
    assert_eq!(keypair1.private_key_base64.len(), 44);
    assert_eq!(keypair1.public_key_base64.len(), 44);
    assert_eq!(keypair1.rotated_at_unix_ms, now);
}

#[test]
fn test_wireguard_key_rotation_in_credentials() {
    let mut creds = ProviderCredentials {
        provider: i32::from(VpnProvider::Surfshark),
        auth_token: "token123".to_string(),
        username: "user".to_string(),
        password: "pw".to_string(),
        private_key: Vec::new(),
        certificate: Vec::new(),
        expires_at_unix_ms: 0,
        rotated_at_unix_ms: 0,
    };

    assert!(creds.needs_key_rotation(1_000_000, 30 * 86_400_000));

    let now = 5_000_000;
    let pair = creds.rotate_wireguard_key(now).unwrap();

    assert_eq!(creds.rotated_at_unix_ms, now);
    assert_eq!(creds.private_key, pair.private_key.to_vec());
    assert!(!creds.needs_key_rotation(now + 1_000, 30 * 86_400_000));
    assert!(creds.needs_key_rotation(now + (31 * 86_400_000), 30 * 86_400_000));
}

#[test]
fn test_credential_expiry_and_renewal_evaluation() {
    let mut creds = ProviderCredentials {
        provider: i32::from(VpnProvider::Mullvad),
        auth_token: "account-1234".to_string(),
        username: String::new(),
        password: String::new(),
        private_key: vec![1; 32],
        certificate: Vec::new(),
        expires_at_unix_ms: 10_000_000,
        rotated_at_unix_ms: 5_000_000,
    };

    let window_ms = 1_000_000; // 1000s window
    let max_age_ms = 10_000_000;

    // Healthy (at 8_000_000, 2000s left)
    assert!(!creds.is_expired(8_000_000));
    assert!(!creds.needs_renewal(8_000_000, window_ms));
    assert_eq!(
        creds.evaluate_health(8_000_000, window_ms, max_age_ms),
        CredentialHealthStatus::Healthy
    );

    // Expiring soon (at 9_500_000, 500s left <= 1000s window)
    assert!(!creds.is_expired(9_500_000));
    assert!(creds.needs_renewal(9_500_000, window_ms));
    assert_eq!(
        creds.evaluate_health(9_500_000, window_ms, max_age_ms),
        CredentialHealthStatus::ExpiringSoon {
            remaining_ms: 500_000
        }
    );

    // Expired (at 10_100_000, 100s past expiration)
    assert!(creds.is_expired(10_100_000));
    assert_eq!(
        creds.evaluate_health(10_100_000, window_ms, max_age_ms),
        CredentialHealthStatus::Expired {
            expired_by_ms: 100_000
        }
    );

    // Renew auth token
    creds.update_auth_token("account-1234-renewed", 20_000_000);
    assert_eq!(creds.auth_token, "account-1234-renewed");
    assert_eq!(creds.expires_at_unix_ms, 20_000_000);
    assert!(!creds.is_expired(10_100_000));

    // Update OpenVPN credentials
    creds.update_openvpn_credentials(
        "openvpn_user",
        "openvpn_pass",
        Some(b"cert_data".to_vec()),
        30_000_000,
    );
    assert_eq!(creds.username, "openvpn_user");
    assert_eq!(creds.password, "openvpn_pass");
    assert_eq!(creds.certificate, b"cert_data");
    assert_eq!(creds.expires_at_unix_ms, 30_000_000);
}

#[test]
fn test_credential_manager_multi_provider() {
    let mut manager = CredentialManager::with_policy(3_600_000, 86_400_000);

    let surfshark_creds = ProviderCredentials {
        provider: i32::from(VpnProvider::Surfshark),
        auth_token: "surf-token".to_string(),
        private_key: vec![2; 32],
        expires_at_unix_ms: 50_000_000,
        rotated_at_unix_ms: 1_000_000,
        ..Default::default()
    };

    let ivpn_creds = ProviderCredentials {
        provider: i32::from(VpnProvider::Ivpn),
        auth_token: "ivpn-token".to_string(),
        private_key: vec![3; 32],
        expires_at_unix_ms: 10_000_000,
        rotated_at_unix_ms: 1_000_000,
        ..Default::default()
    };

    manager.set_credentials(surfshark_creds);
    manager.set_credentials(ivpn_creds);

    assert!(manager.get_credentials(VpnProvider::Surfshark).is_some());
    assert!(manager.get_credentials(VpnProvider::Ivpn).is_some());
    assert!(manager.get_credentials(VpnProvider::Mullvad).is_none());

    // Rotate WireGuard key for IVPN
    let rotated = manager
        .rotate_wireguard_key(VpnProvider::Ivpn, 10_000_000)
        .unwrap();
    assert_eq!(
        manager
            .get_credentials(VpnProvider::Ivpn)
            .unwrap()
            .rotated_at_unix_ms,
        10_000_000
    );
    assert_eq!(
        manager
            .get_credentials(VpnProvider::Ivpn)
            .unwrap()
            .private_key,
        rotated.private_key
    );

    // Audit all credentials
    let reports = manager.audit_all(10_000_000);
    assert_eq!(reports.len(), 2);
}
