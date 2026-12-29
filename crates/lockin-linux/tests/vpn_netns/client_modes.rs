//! Lab start, stop, and policy helpers.

use std::fs;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use lockin_proto::network::v1::{NetworkMode, NetworkPolicy, TunnelProtocol};
use prost::Message;

use super::{
    DIRECT_HTTP_PORT, DIRECT_TUN, Lab, PEER_VETH, SERVICE_IP, WG_CLIENT, WG_PEER, now_ms,
    wait_handshake, wait_iface, wait_tun_addr, write_cert,
};

impl Lab {
    pub fn start_peer(&mut self, wireguard: bool) {
        self.start_peer_mode(wireguard, false);
    }

    pub fn start_openvpn_fixture(&mut self) {
        self.start_peer_mode(false, true);
    }

    fn start_peer_mode(&mut self, wireguard: bool, openvpn: bool) {
        self.stop_peer();
        let exe = std::env::current_exe().expect("exe");
        let cert_dir = self.dir.path().join("certs");
        fs::create_dir_all(&cert_dir).expect("certs");
        write_cert(&cert_dir);
        // The DoH client reads this once. The namespace child is still single-threaded.
        unsafe {
            std::env::set_var("LOCKIN_TEST_DNS_CA", cert_dir.join("cert.pem"));
        }
        let seen = self.dir.path().join("seen");
        fs::create_dir_all(&seen).expect("seen");
        let err_path = self.dir.path().join("peer.err");
        let err_file = fs::File::create(&err_path).expect("peer err");
        let mut cmd = Command::new("ip");
        cmd.args(["netns", "exec", &self.peer_ns])
            .arg(exe)
            .args(["--exact", "peer_agent", "--nocapture", "--test-threads=1"])
            .env("LOCKIN_VPN_NETNS", "1")
            .env("LOCKIN_VPN_PEER", "1")
            .env("LOCKIN_VPN_CERT", cert_dir.join("cert.pem"))
            .env("LOCKIN_VPN_KEY", cert_dir.join("key.pem"))
            .env("LOCKIN_VPN_SEEN", &seen)
            .env(
                "LOCKIN_VPN_DNS_A",
                if openvpn {
                    "10.9.0.1"
                } else if wireguard {
                    WG_PEER
                } else {
                    SERVICE_IP
                },
            )
            .env(
                "LOCKIN_VPN_SERVER_SECRET",
                base64::engine::general_purpose::STANDARD.encode(self.server_secret),
            )
            .env(
                "LOCKIN_VPN_CLIENT_PUBLIC",
                base64::engine::general_purpose::STANDARD.encode(self.client_wg_public),
            )
            .stdout(Stdio::null())
            .stderr(Stdio::from(err_file));
        if wireguard {
            cmd.env("LOCKIN_VPN_WG", "1");
        }
        if openvpn {
            cmd.env("LOCKIN_VPN_OVPN", "1");
        }
        let child = cmd.spawn().expect("peer agent");
        self.peer = Some(child);
        if let Err(err) = super::super::probe::wait_tcp_result(PEER_VETH, DIRECT_HTTP_PORT) {
            let mut log = fs::read_to_string(&err_path).unwrap_or_default();
            if let Some(child) = self.peer.as_mut()
                && let Some(stderr) = child.stderr.as_mut()
            {
                let _ = stderr.read_to_string(&mut log);
            }
            panic!("peer http: {err}; peer log: {log}");
        }
    }

    pub fn stop_peer(&mut self) {
        if let Some(mut child) = self.peer.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn start_direct(&self) {
        {
            let mut meta = self.meta.lock().expect("meta");
            meta.active_id.clear();
            meta.dns_only = false;
            meta.coexist_mode = true;
        }
        let _guard = self.runtime.enter();
        let (events, _) = tokio::sync::broadcast::channel(8);
        self.vpn
            .start(&self.meta, &events, Arc::new(Vec::new))
            .unwrap_or_else(|err| panic!("direct start: {err}"));
        if std::env::var("LOCKIN_LINUX_DIRECT_TUN").as_deref() == Ok("1") {
            wait_iface("lockin0");
            wait_tun_addr(DIRECT_TUN);
        } else {
            super::super::probe::wait_tcp_result(
                "127.0.0.1",
                lockin_netlinux::DEFAULT_DNS_SINK_PORT,
            )
            .expect("nfqueue dns sink");
        }
    }

    pub fn start_direct_tun(&self) {
        // Test-only opt-in to exercise the Tier 1 TUN fallback inside this isolated namespace process.
        unsafe {
            std::env::set_var("LOCKIN_LINUX_DIRECT_TUN", "1");
        }
        self.start_direct();
    }

    pub fn install_wireguard(&self) {
        let text = format!(
            "[Interface]\nPrivateKey = {}\nAddress = {WG_CLIENT}/16\nDNS = {WG_PEER}\nMTU = 1280\n\n[Peer]\nPublicKey = {}\nEndpoint = {PEER_VETH}:51820\nAllowedIPs = 0.0.0.0/0\n",
            base64::engine::general_purpose::STANDARD.encode(self.client_wg_secret),
            base64::engine::general_purpose::STANDARD.encode(self.server_public),
        );
        let sig = lockin_ffi::net::sign_wg_quick(self.seed.to_vec(), text.clone(), now_ms())
            .expect("sign");
        lockin_ffi::net::net_reload_wg_quick(
            "lab".to_owned(),
            "lab".to_owned(),
            text.clone(),
            sig,
            now_ms(),
        )
        .expect("import");
        let mut meta = self.meta.lock().expect("meta");
        meta.tunnel_configs.insert("lab".to_owned(), text);
        meta.tunnel_names.insert("lab".to_owned(), "lab".to_owned());
        meta.tunnel_protocols
            .insert("lab".to_owned(), TunnelProtocol::Wireguard as i32);
        meta.active_id = "lab".to_owned();
    }

    pub fn start_openvpn(&self) {
        let text = lockin_netcore::openvpn::mock_server::MockServer::client_profile("192.0.2.1");
        lockin_ffi::net::net_import_openvpn(
            "ovpn".to_owned(),
            "ovpn".to_owned(),
            text.clone(),
            now_ms(),
        )
        .expect("import ovpn");
        {
            let mut meta = self.meta.lock().expect("meta");
            meta.tunnel_configs.insert("ovpn".to_owned(), text);
            meta.tunnel_names
                .insert("ovpn".to_owned(), "ovpn".to_owned());
            meta.tunnel_protocols.insert(
                "ovpn".to_owned(),
                lockin_proto::network::v1::TunnelProtocol::Openvpn as i32,
            );
            meta.active_id = "ovpn".to_owned();
        }
        lockin_ffi::net::net_activate("ovpn".to_owned(), now_ms(), Vec::new()).expect("activate");
        let _guard = self.runtime.enter();
        let (events, _) = tokio::sync::broadcast::channel(8);
        self.vpn
            .start(&self.meta, &events, Arc::new(Vec::new))
            .unwrap_or_else(|err| panic!("openvpn start: {err}"));
        wait_iface("lockin0");
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            if lockin_ffi::net::net_openvpn_status().ok().as_deref() == Some("ready") {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let log = fs::read_to_string(self.dir.path().join("peer.err")).unwrap_or_default();
        panic!(
            "openvpn did not become ready: {}; peer log: {log}",
            lockin_ffi::net::net_openvpn_status().unwrap_or_default()
        );
    }

    pub fn start_wireguard(&self) {
        lockin_ffi::net::net_activate("lab".to_owned(), now_ms(), Vec::new()).expect("activate");
        let _guard = self.runtime.enter();
        let (events, _) = tokio::sync::broadcast::channel(8);
        self.vpn
            .start(&self.meta, &events, Arc::new(Vec::new))
            .unwrap_or_else(|err| panic!("wireguard start: {err}"));
        wait_iface("lockin0");
        wait_tun_addr(WG_CLIENT);
        wait_handshake();
    }

    pub fn switch_direct(&self) {
        lockin_ffi::net::net_deactivate(now_ms(), Vec::new()).expect("deactivate");
        self.start_direct();
    }

    pub fn start_dns_only(&self) {
        {
            let mut meta = self.meta.lock().expect("meta");
            meta.dns_only = true;
            meta.coexist_mode = false;
            meta.active_id.clear();
        }
        let _guard = self.runtime.enter();
        let (events, _) = tokio::sync::broadcast::channel(8);
        self.vpn
            .start(&self.meta, &events, Arc::new(Vec::new))
            .unwrap_or_else(|err| panic!("dns-only start: {err}"));
    }

    pub fn stop_vpn(&self) {
        let _guard = self.runtime.enter();
        self.vpn.stop(&self.meta, true).expect("stop");
    }

    pub fn cert_pem(&self) -> Vec<u8> {
        fs::read(self.dir.path().join("certs/cert.pem")).expect("cert")
    }

    pub fn seen_source(&self) -> String {
        fs::read_to_string(self.dir.path().join("seen/source")).unwrap_or_default()
    }

    pub fn block_site(&self, name: &str) {
        use lockin_proto::extension::v1::SelectorRef;
        use lockin_proto::policy::v1::{
            BlockAction, Explanation, Flow, ResponseLadder, ResponseStep, response_step,
        };
        use lockin_proto::sync::v1::PolicyBundle;
        let bundle = PolicyBundle {
            flows: vec![Flow {
                id: "site-block".to_owned(),
                title: name.to_owned(),
                enabled: true,
                selects: vec![SelectorRef {
                    extension_id: "lockin.builtin.web".to_owned(),
                    kind: "host".to_owned(),
                    key: name.to_owned(),
                    ..SelectorRef::default()
                }],
                respond: Some(ResponseLadder {
                    steps: vec![ResponseStep {
                        from_attempt: 1,
                        action: Some(response_step::Action::Block(BlockAction::default())),
                        explanation: Some(Explanation {
                            headline: "blocked".to_owned(),
                            ..Explanation::default()
                        }),
                        ..ResponseStep::default()
                    }],
                    ..ResponseLadder::default()
                }),
                ..Flow::default()
            }],
            network: Some(NetworkPolicy {
                strip_ech: true,
                mode: i32::from(NetworkMode::FullVpn),
                ..NetworkPolicy::default()
            }),
            ..PolicyBundle::default()
        };
        let bytes = bundle.encode_to_vec();
        lockin_ffi::hosts::net_apply_bundle(bytes.clone()).expect("block");
        self.vpn.refresh_dns_block_table(&bytes);
    }
}
