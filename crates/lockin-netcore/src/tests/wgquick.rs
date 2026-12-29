use crate::wgquick::{WgConfigError, parse_wg_quick};

#[test]
fn parses_a_two_peer_config() {
    let text = "\
# comment
[Interface]
PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=
Address = 10.0.0.2/32, fd00::2/128
MTU = 1280

[Peer]
PublicKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=
PresharedKey = AwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwM=
Endpoint = 192.0.2.1:51820
AllowedIPs = 0.0.0.0/0, ::/0
PersistentKeepalive = 25

[Peer]
PublicKey = BAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQ=
Endpoint = 192.0.2.2:51820
AllowedIPs = 10.0.0.0/8
";
    let config = parse_wg_quick(text).unwrap();
    assert_eq!(config.private_key, vec![0; 32]);
    assert_eq!(config.addresses, vec!["10.0.0.2/32", "fd00::2/128"]);
    assert_eq!(config.mtu, 1280);
    assert_eq!(config.peers.len(), 2);
    assert_eq!(config.peers[0].public_key, vec![2; 32]);
    assert_eq!(config.peers[0].preshared_key, vec![3; 32]);
    assert_eq!(config.peers[0].endpoint, "192.0.2.1:51820");
    assert_eq!(config.peers[0].endpoint_host, "192.0.2.1");
    assert_eq!(config.peers[0].endpoint_port, 51820);
    assert_eq!(config.peers[0].allowed_ips, vec!["0.0.0.0/0", "::/0"]);
    assert_eq!(config.peers[0].persistent_keepalive_seconds, 25);
    assert_eq!(config.peers[1].preshared_key, Vec::<u8>::new());
}

#[test]
fn test_forbidden_config_preup() {
    let text = "\
[Interface]
PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=
Address = 10.0.0.2/32
PreUp = iptables -A FORWARD -j ACCEPT

[Peer]
PublicKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=
Endpoint = 192.0.2.1:51820
AllowedIPs = 0.0.0.0/0
";
    let err = parse_wg_quick(text).unwrap_err();
    assert_eq!(err, WgConfigError::ForbiddenDirective("PreUp".to_string()));
}

#[test]
fn test_config_dns_is_preserved() {
    let text = "\
[Interface]
PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=
Address = 10.0.0.2/32
DNS = 8.8.8.8

[Peer]
PublicKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=
Endpoint = 192.0.2.1:51820
AllowedIPs = 0.0.0.0/0
";
    let config = parse_wg_quick(text).unwrap();
    assert_eq!(config.dns, vec!["8.8.8.8"]);
    let proto: lockin_proto::network::v1::WireGuardConfig = (&config).into();
    assert_eq!(proto.dns, vec!["8.8.8.8"]);
}

#[test]
fn test_valid_config_passes() {
    let text = "\
[Interface]
PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=
Address = 10.0.0.2/32

[Peer]
PublicKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=
Endpoint = 192.0.2.1:51820
AllowedIPs = 0.0.0.0/0
";
    let config = parse_wg_quick(text).unwrap();
    assert_eq!(config.private_key, vec![0; 32]);
    assert_eq!(config.peers.len(), 1);
    assert_eq!(config.peers[0].endpoint, "192.0.2.1:51820");
    assert_eq!(config.peers[0].endpoint_host, "192.0.2.1");
    assert_eq!(config.peers[0].endpoint_port, 51820);
}

#[test]
fn test_endpoint_host_stored() {
    let text = "\
[Interface]
PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=
Address = 10.0.0.2/32

[Peer]
PublicKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=
Endpoint = vpn.example.com:51820
AllowedIPs = 0.0.0.0/0
";
    let config = parse_wg_quick(text).unwrap();
    assert_eq!(config.peers[0].endpoint_host, "vpn.example.com");
    assert_eq!(config.peers[0].endpoint_port, 51820);
    assert_eq!(config.peers[0].endpoint, "vpn.example.com:51820");
}
