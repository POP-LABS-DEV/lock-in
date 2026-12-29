use lockin_proto::network::v1::NetworkHealth;

fn fill_random(buf: &mut [u8]) {
    let mut file = fs::File::open("/dev/urandom").expect("urandom");
    file.read_exact(buf).expect("random");
}

fn wg_public(secret: [u8; 32]) -> [u8; 32] {
    boringtun::x25519::PublicKey::from(&boringtun::x25519::StaticSecret::from(secret)).to_bytes()
}

fn current_uid() -> u32 {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0)
}

fn write_cert(dir: &Path) {
    let cert = dir.join("cert.pem");
    let key = dir.join("key.pem");
    let status = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-keyout",
            key.to_str().unwrap(),
            "-out",
            cert.to_str().unwrap(),
            "-days",
            "1",
            "-nodes",
            "-subj",
            &format!("/CN={SITE}"),
            "-addext",
            &format!("subjectAltName=DNS:{SITE},DNS:{BLOCKED},DNS:dns.adguard-dns.com"),
            "-addext",
            "basicConstraints=critical,CA:FALSE",
            "-addext",
            "keyUsage=digitalSignature,keyEncipherment",
            "-addext",
            "extendedKeyUsage=serverAuth",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("openssl");
    assert!(status.success(), "openssl req failed");
}

pub fn wait_iface(name: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if run_cmd_ok("ip", &["link", "show", "dev", name]) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{name} did not come up");
}

pub fn wait_tun_addr(addr: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let text = cmd_stdout("ip", &["-4", "addr", "show", "dev", "lockin0"]);
        if text.contains(addr) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("lockin0 did not take {addr}");
}

pub fn wait_handshake() {
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if let Ok(bytes) = lockin_ffi::net::net_health(now_ms())
            && let Ok(health) = NetworkHealth::decode(bytes.as_slice())
            && health.upstream_connected
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("wireguard handshake did not complete");
}
