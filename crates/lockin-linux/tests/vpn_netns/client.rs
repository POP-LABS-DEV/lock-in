//! Client-namespace setup: re-exec, routes, controller, and probes.

use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lockin_linux::ipc::LinuxNetMeta;
use lockin_linux::net_controller::LinuxVpnController;
use lockin_proto::network::v1::{NetworkMode, NetworkPolicy};
use prost::Message;
use ring::signature::{Ed25519KeyPair, KeyPair};

pub const CLIENT_VETH: &str = "192.168.99.1";
pub const PEER_VETH: &str = "192.168.99.2";
pub const SERVICE_IP: &str = "198.51.100.2";
pub const SERVICE_IP6: &str = "2001:db8:aa::2";
pub const CLIENT_VETH6: &str = "2001:db8:99::1";
pub const PEER_VETH6: &str = "2001:db8:99::2";
pub const HOLD_PORT: u16 = 8082;
pub const UDP_PORT: u16 = 9090;
pub const DOH_IP: &str = "94.140.14.14";
pub const DIRECT_HTTP_PORT: u16 = 8080;
pub const TUNNEL_HTTP_PORT: u16 = 8081;
pub const TUNNEL_HTTPS_PORT: u16 = 8443;
pub const HTTPS_PORT: u16 = 443;
pub const WG_CLIENT: &str = "10.14.0.2";
pub const WG_PEER: &str = "10.14.0.1";
pub const SITE: &str = "ok.example";
pub const BLOCKED: &str = "evil.example";
pub const DIRECT_TUN: &str = "10.7.0.2";
pub const TUN_DNS: &str = "10.7.0.1";

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Re-exec this test inside a fresh user, network, and mount namespace.
/// Returns false in the parent after the child finishes.
pub fn enter_namespace() -> bool {
    if std::env::var_os("LOCKIN_VPN_NETNS").is_some() {
        return true;
    }
    let exe = std::env::current_exe().expect("test binary");
    let name = std::thread::current()
        .name()
        .expect("cargo test name")
        .to_owned();
    let status = Command::new("unshare")
        .args(["-Urnm", "--"])
        .arg(exe)
        .args(["--exact", &name, "--nocapture", "--test-threads=1"])
        .env("LOCKIN_VPN_NETNS", "1")
        .status()
        .expect("unshare -Urnm");
    if !status.success() {
        panic!("namespace test {name} failed: {status}");
    }
    false
}

pub fn run_cmd(prog: &str, args: &[&str]) {
    let out = Command::new(prog)
        .args(args)
        .output()
        .unwrap_or_else(|err| panic!("{prog} {args:?}: {err}"));
    if !out.status.success() {
        panic!(
            "{prog} {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

pub fn run_cmd_ok(prog: &str, args: &[&str]) -> bool {
    Command::new(prog)
        .args(args)
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

pub fn cmd_stdout(prog: &str, args: &[&str]) -> String {
    let out = Command::new(prog)
        .args(args)
        .output()
        .unwrap_or_else(|err| panic!("{prog} {args:?}: {err}"));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn isolate_host_files(dir: &Path) {
    let resolv = dir.join("resolv.conf");
    fs::write(&resolv, format!("nameserver {TUN_DNS}\n")).expect("resolv");
    run_cmd(
        "mount",
        &[
            "--bind",
            resolv.to_str().expect("resolv path"),
            "/etc/resolv.conf",
        ],
    );
    let hosts = dir.join("hosts");
    fs::write(&hosts, "127.0.0.1 localhost\n").expect("hosts");
    run_cmd(
        "mount",
        &["--bind", hosts.to_str().expect("hosts path"), "/etc/hosts"],
    );
    let state = dir.join("var-lib-lockin");
    fs::create_dir_all(&state).expect("state");
    if !Path::new("/var/lib/lockin").exists() {
        let _ = fs::create_dir_all("/var/lib/lockin");
    }
    run_cmd(
        "mount",
        &[
            "--bind",
            state.to_str().expect("state path"),
            "/var/lib/lockin",
        ],
    );
    let stub = dir.join("resolvectl");
    fs::write(&stub, "#!/bin/sh\nexit 1\n").expect("resolvectl stub");
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).expect("chmod");
    if Path::new("/usr/bin/resolvectl").exists() {
        run_cmd(
            "mount",
            &[
                "--bind",
                stub.to_str().expect("stub path"),
                "/usr/bin/resolvectl",
            ],
        );
    }
}

pub struct Lab {
    pub dir: tempfile::TempDir,
    pub peer_ns: String,
    pub vpn: LinuxVpnController,
    pub meta: Arc<Mutex<LinuxNetMeta>>,
    pub runtime: tokio::runtime::Runtime,
    peer: Option<Child>,
    seed: [u8; 32],
    server_secret: [u8; 32],
    server_public: [u8; 32],
    client_wg_secret: [u8; 32],
    client_wg_public: [u8; 32],
}

impl Lab {
    pub fn open() -> Self {
        assert!(
            std::env::var_os("LOCKIN_VPN_NETNS").is_some(),
            "VPN namespace tests must run inside unshare"
        );
        let dir = tempfile::tempdir().expect("temp");
        isolate_host_files(dir.path());
        run_cmd("ip", &["link", "set", "lo", "up"]);
        let _ = fs::write("/proc/sys/net/ipv6/conf/all/disable_ipv6", "0\n");
        // Marked Direct dials leave on the veth while the reverse route is lockin0.
        let _ = fs::write("/proc/sys/net/ipv4/conf/all/rp_filter", "0\n");
        let _ = fs::write("/proc/sys/net/ipv4/conf/default/rp_filter", "0\n");
        run_cmd("mount", &["-t", "tmpfs", "tmpfs", "/run"]);
        fs::create_dir_all("/run/netns").expect("netns dir");
        let peer_ns = format!("lnp{}", std::process::id());
        let _ = Command::new("ip")
            .args(["netns", "del", &peer_ns])
            .stderr(Stdio::null())
            .status();
        run_cmd("ip", &["netns", "add", &peer_ns]);
        run_cmd(
            "ip",
            &[
                "link", "add", "vethc", "type", "veth", "peer", "name", "vethp",
            ],
        );
        run_cmd("ip", &["link", "set", "vethp", "netns", &peer_ns]);
        run_cmd(
            "ip",
            &["addr", "add", &format!("{CLIENT_VETH}/24"), "dev", "vethc"],
        );
        run_cmd("ip", &["link", "set", "vethc", "up"]);
        run_cmd(
            "ip",
            &[
                "-6",
                "addr",
                "add",
                &format!("{CLIENT_VETH6}/64"),
                "dev",
                "vethc",
                "nodad",
            ],
        );
        run_cmd(
            "ip",
            &["netns", "exec", &peer_ns, "ip", "link", "set", "lo", "up"],
        );
        run_cmd(
            "ip",
            &[
                "netns",
                "exec",
                &peer_ns,
                "ip",
                "addr",
                "add",
                &format!("{PEER_VETH}/24"),
                "dev",
                "vethp",
            ],
        );
        run_cmd(
            "ip",
            &[
                "netns",
                "exec",
                &peer_ns,
                "ip",
                "addr",
                "add",
                &format!("{SERVICE_IP}/32"),
                "dev",
                "vethp",
            ],
        );
        run_cmd(
            "ip",
            &[
                "netns",
                "exec",
                &peer_ns,
                "ip",
                "addr",
                "add",
                &format!("{DOH_IP}/32"),
                "dev",
                "vethp",
            ],
        );
        run_cmd(
            "ip",
            &[
                "netns",
                "exec",
                &peer_ns,
                "ip",
                "addr",
                "add",
                "1.1.1.1/32",
                "dev",
                "vethp",
            ],
        );
        run_cmd(
            "ip",
            &[
                "netns",
                "exec",
                &peer_ns,
                "ip",
                "addr",
                "add",
                "192.0.2.1/32",
                "dev",
                "vethp",
            ],
        );
        run_cmd(
            "ip",
            &[
                "netns", "exec", &peer_ns, "ip", "link", "set", "vethp", "up",
            ],
        );
        run_cmd(
            "ip",
            &[
                "netns",
                "exec",
                &peer_ns,
                "ip",
                "-6",
                "addr",
                "add",
                &format!("{PEER_VETH6}/64"),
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
                &peer_ns,
                "ip",
                "-6",
                "addr",
                "add",
                &format!("{SERVICE_IP6}/128"),
                "dev",
                "vethp",
                "nodad",
            ],
        );
        run_cmd(
            "ip",
            &[
                "route", "replace", "default", "via", PEER_VETH, "dev", "vethc",
            ],
        );
        // Keep these destinations on the default route so coexist's
        // suppress_prefixlength 0 lookup cannot send them around lockin0.
        run_cmd(
            "ip",
            &[
                "-6", "route", "replace", "default", "via", PEER_VETH6, "dev", "vethc",
            ],
        );
        run_cmd(
            "ip",
            &[
                "route",
                "replace",
                "192.0.2.1/32",
                "via",
                PEER_VETH,
                "dev",
                "vethc",
            ],
        );

        let mut seed = [0u8; 32];
        fill_random(&mut seed);
        let pair = Ed25519KeyPair::from_seed_unchecked(&seed).expect("device key");
        let mut device_public = [0u8; 32];
        device_public.copy_from_slice(pair.public_key().as_ref());
        let mut server_secret = [0u8; 32];
        fill_random(&mut server_secret);
        let server_public = wg_public(server_secret);
        let mut client_wg_secret = [0u8; 32];
        fill_random(&mut client_wg_secret);
        let client_wg_public = wg_public(client_wg_secret);

        let mut policy = lockin_netcore::full_vpn_policy();
        policy.strip_ech = true;
        policy.mode = i32::from(NetworkMode::FullVpn);
        lockin_ffi::net::net_open(device_public.to_vec(), policy.encode_to_vec(), Vec::new())
            .expect("net_open");
        let _ = lockin_ffi::net::net_set_own_uid(current_uid());

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .build()
            .expect("runtime");
        let vpn = LinuxVpnController::new(dir.path().to_path_buf(), true);
        let meta = Arc::new(Mutex::new(LinuxNetMeta {
            lan_bypass: true,
            coexist_mode: true,
            ..LinuxNetMeta::default()
        }));
        Self {
            dir,
            peer_ns,
            vpn,
            meta,
            runtime,
            peer: None,
            seed,
            server_secret,
            server_public,
            client_wg_secret,
            client_wg_public,
        }
    }
}

#[path = "client_modes.rs"]
mod modes;

impl Drop for Lab {
    fn drop(&mut self) {
        let _guard = self.runtime.enter();
        let _ = self.vpn.stop(&self.meta, true);
        drop(_guard);
        self.stop_peer();
        let _ = Command::new("ip")
            .args(["netns", "del", &self.peer_ns])
            .stderr(Stdio::null())
            .status();
    }
}

include!("client_util.rs");
