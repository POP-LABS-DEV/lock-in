fn start_openvpn_peer() {
    thread::spawn(ovpn_loop);
    thread::sleep(Duration::from_millis(200));
    wait_addr("10.9.0.1");
    serve_http("10.9.0.1", TUNNEL_HTTP_PORT, "ovpn");
    serve_https("10.9.0.1", HTTPS_PORT);
    serve_dns("10.9.0.1");
}

fn ovpn_loop() {
    let tun = lockin_netlinux::Tun::open("ovpnpeer").expect("ovpn tun");
    run_cmd("ip", &["addr", "add", "10.9.0.1/24", "dev", "ovpnpeer"]);
    run_cmd("ip", &["link", "set", "ovpnpeer", "up"]);
    tun.set_nonblocking(true).expect("nonblock");
    let udp = UdpSocket::bind(("192.0.2.1", 1194)).expect("ovpn udp");
    udp.set_read_timeout(Some(Duration::from_millis(50)))
        .expect("ovpn timeout");
    let mut server = lockin_netcore::openvpn::mock_server::MockServer::new();
    let mut client = None;
    let mut udp_buf = [0u8; 4096];
    let mut tun_buf = [0u8; 4096];
    loop {
        if let Ok((n, from)) = udp.recv_from(&mut udp_buf) {
            client = Some(from);
            for event in server.ingest(&udp_buf[..n]) {
                match event {
                    lockin_netcore::openvpn::mock_server::MockEvent::Reply(packet) => {
                        let _ = udp.send_to(&packet, from);
                    }
                    lockin_netcore::openvpn::mock_server::MockEvent::Tunnel(packet) => {
                        let _ = tun.write_packet_ref(&packet);
                    }
                }
            }
        }
        if let Ok(n) = tun.read_packet_ref(&mut tun_buf)
            && n > 0
            && let Some(peer) = client
            && let Some(sealed) = server.seal(&tun_buf[..n])
        {
            let _ = udp.send_to(&sealed, peer);
        }
    }
}

fn start_wireguard_peer() {
    let _ = std::process::Command::new("ip")
        .args(["link", "del", "wgpeer"])
        .status();
    let secret = decode32("LOCKIN_VPN_SERVER_SECRET");
    let client = decode32("LOCKIN_VPN_CLIENT_PUBLIC");
    thread::spawn(move || wg_loop(secret, client));
}

fn wait_addr(addr: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline {
        if std::net::TcpListener::bind((addr, 0)).is_ok() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("{addr} did not come up on the peer");
}

fn decode32(name: &str) -> [u8; 32] {
    let raw = std::env::var(name).unwrap_or_else(|_| panic!("{name}"));
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw)
        .expect("b64");
    bytes.try_into().expect("32 bytes")
}

fn wg_loop(secret: [u8; 32], client_public: [u8; 32]) {
    let tun = lockin_netlinux::Tun::open("wgpeer").expect("wgpeer tun");
    run_cmd(
        "ip",
        &["addr", "add", &format!("{WG_PEER}/16"), "dev", "wgpeer"],
    );
    run_cmd("ip", &["link", "set", "wgpeer", "up"]);
    let mut tunn = Tunn::new(
        StaticSecret::from(secret),
        PublicKey::from(client_public),
        None,
        None,
        1,
        None,
    );
    let udp = UdpSocket::bind((PEER_VETH, 51820)).expect("wg udp");
    udp.set_read_timeout(Some(Duration::from_millis(200)))
        .expect("wg timeout");
    tun.set_nonblocking(true).expect("nonblock");
    let mut udp_buf = [0u8; 2048];
    let mut tun_buf = [0u8; 2048];
    let mut out = [0u8; 2048];
    let mut client = None;
    loop {
        if let Ok((n, from)) = udp.recv_from(&mut udp_buf) {
            client = Some(from);
            match tunn.decapsulate(Some(from.ip()), &udp_buf[..n], &mut out) {
                TunnResult::WriteToNetwork(packet) => {
                    let _ = udp.send_to(packet, from);
                }
                TunnResult::WriteToTunnelV4(packet, _) | TunnResult::WriteToTunnelV6(packet, _) => {
                    let _ = tun.write_packet_ref(packet);
                }
                _ => {}
            }
            while let TunnResult::WriteToNetwork(packet) = tunn.decapsulate(None, &[], &mut out) {
                let _ = udp.send_to(packet, from);
            }
        }
        if let Ok(n) = tun.read_packet_ref(&mut tun_buf)
            && n > 0
            && let Some(peer) = client
            && let TunnResult::WriteToNetwork(packet) = tunn.encapsulate(&tun_buf[..n], &mut out)
        {
            let _ = udp.send_to(packet, peer);
        }
        if let Some(peer) = client
            && let TunnResult::WriteToNetwork(packet) = tunn.update_timers(&mut out)
        {
            let _ = udp.send_to(packet, peer);
        }
        thread::sleep(Duration::from_millis(2));
    }
}
