//! Flow-sticky socket attribution.
//!
//! The kernel is asked for the exact 5-tuple over `SOCK_DIAG`. An inode maps to
//! a pid through `/proc/<pid>/fd`, refreshed only when that inode is missing.
//! Owners stay on the flow for 20 seconds so a teardown or RST does not become
//! unidentified. A TCP SYN on a reused 5-tuple always asks again.
//!
//! `app_id` and `binary_name` stay the executable basename. The desktop id is a
//! second key and never replaces the binary.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const O_NONBLOCK: i32 = 0o4_000;
#[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
const O_NOFOLLOW: i32 = 0o100_000;
#[cfg(not(any(target_arch = "aarch64", target_arch = "arm")))]
const O_NOFOLLOW: i32 = 0o400_000;
const PACKAGE_JSON_MAX: u64 = 64 * 1024;

use lockin_proto::network::v1::AttributionKind;

use crate::sock_diag::{
    FlowKey, LiveProcs, MonoNow, NetlinkDiag, ProcInfo, ProcLookup, SocketDiag, SocketHit,
    SocketQuery,
};

/// Who sent one packet. `app_id` is the policy key (`binary_name`, or `uid:N`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PacketOwner {
    pub uid: u32,
    pub pid: Option<u32>,
    /// Executable basename when known, `uid:N` when only the socket uid remains,
    /// otherwise empty. Never the desktop id and never a display name.
    pub app_id: String,
    pub cgroup: Option<String>,
    pub binary_name: String,
    pub desktop_id: String,
    pub attribution_kind: i32,
    pub display_name: String,
    pub safe_target: String,
    pub icon_key: String,
}

impl Default for PacketOwner {
    fn default() -> Self {
        nonsocket()
    }
}

/// How long a resolved owner is reused after the last packet of that flow.
const FLOW_GRACE: Duration = Duration::from_secs(20);
const TCP_SYN: u8 = 0x02;

struct Sticky {
    owner: Arc<PacketOwner>,
    seen: Instant,
}

struct SystemClock;

impl MonoNow for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// Cached 5-tuple owners. The diag backend and the proc view are replaceable.
pub struct SocketOwnerCache {
    diag: Box<dyn SocketDiag>,
    procs: Box<dyn ProcLookup>,
    clock: Box<dyn MonoNow>,
    flows: HashMap<FlowKey, Sticky>,
    ports: HashMap<(u8, u16), Sticky>,
}

impl Default for SocketOwnerCache {
    fn default() -> Self {
        Self {
            diag: Box::new(NetlinkDiag::open()),
            procs: Box::new(LiveProcs::default()),
            clock: Box::new(SystemClock),
            flows: HashMap::new(),
            ports: HashMap::new(),
        }
    }
}

impl SocketOwnerCache {
    #[cfg(test)]
    fn from_parts(
        diag: Box<dyn SocketDiag>,
        procs: Box<dyn ProcLookup>,
        clock: Box<dyn MonoNow>,
    ) -> Self {
        Self {
            diag,
            procs,
            clock,
            flows: HashMap::new(),
            ports: HashMap::new(),
        }
    }

    /// Owner of one raw IPv4 or IPv6 packet from the tun.
    #[must_use]
    pub fn resolve_packet(&mut self, packet: &[u8]) -> PacketOwner {
        (*self.resolve_packet_shared(packet)).clone()
    }

    /// Shared handle to the owner of one raw IPv4 or IPv6 packet, avoiding
    /// per-packet string clones on cached flows.
    #[must_use]
    pub fn resolve_packet_shared(&mut self, packet: &[u8]) -> Arc<PacketOwner> {
        let Some(parsed) = parse_packet(packet) else {
            return Arc::new(nonsocket());
        };
        if !parsed.tcp_syn
            && let Some(owner) = self.fresh_flow(&parsed.flow)
        {
            return owner;
        }
        // A SYN on a reused 5-tuple must not keep the previous process.
        self.flows.remove(&parsed.flow);
        if let Ok(SocketHit::Found { uid, inode }) =
            self.diag.lookup(&SocketQuery::Exact(parsed.flow))
        {
            let owner = Arc::new(self.identify(uid, inode));
            return self.store_flow(parsed.flow, owner);
        }
        if parsed.flow.proto == 17
            && let Some(owner) = self.udp_port_fallback(parsed.flow)
        {
            return self.store_flow(parsed.flow, Arc::new(owner));
        }
        Arc::new(unidentified())
    }

    /// Owner of a local client socket by protocol and source port.
    ///
    /// The DNS sink is redirected onto this process and only sees the client
    /// port, so it cannot build a 5-tuple. The answer is still a diag dump,
    /// not a `/proc/net` scan.
    #[must_use]
    pub fn resolve_port(&mut self, proto: u8, src_port: u16) -> PacketOwner {
        (*self.resolve_port_shared(proto, src_port)).clone()
    }

    /// Shared handle to the owner of a local client socket by protocol and source port.
    #[must_use]
    pub fn resolve_port_shared(&mut self, proto: u8, src_port: u16) -> Arc<PacketOwner> {
        if !matches!(proto, 6 | 17) {
            return Arc::new(nonsocket());
        }
        let key = (proto, src_port);
        if let Some(owner) = self.fresh_port(key) {
            return owner;
        }
        if let Ok(SocketHit::Found { uid, inode }) = self
            .diag
            .lookup(&SocketQuery::SourcePort { proto, src_port })
        {
            let owner = Arc::new(self.identify(uid, inode));
            return self.store_port(key, owner);
        }
        Arc::new(unidentified())
    }

    fn udp_port_fallback(&mut self, flow: FlowKey) -> Option<PacketOwner> {
        // Exact UDP lookup misses a socket bound to 0.0.0.0. One port dump
        // covers that. TCP stays exact so two flows that share a port stay apart.
        if let Ok(SocketHit::Found { uid, inode }) = self.diag.lookup(&SocketQuery::SourcePort {
            proto: flow.proto,
            src_port: flow.src_port,
        }) {
            return Some(self.identify(uid, inode));
        }
        None
    }

    fn identify(&mut self, uid: u32, inode: u64) -> PacketOwner {
        let Some(pid) = self.procs.pid_for_inode_uid(inode, Some(uid)) else {
            return uid_only(uid);
        };
        let Some(info) = self.procs.inspect(pid) else {
            return uid_only(uid);
        };
        let Some(binary) = binary_name(&info) else {
            return uid_only(uid);
        };
        let desktop_id = desktop_id_from_cgroup(&info.cgroup).unwrap_or_default();
        if !desktop_id.is_empty() {
            return desktop_owner(uid, pid, &binary, info.cgroup, desktop_id);
        }
        if is_runtime(&binary) {
            let args = self.procs.cmdline(pid);
            let target = safe_runtime_target(&binary, &args);
            return runtime_owner(uid, pid, &binary, info.cgroup, &target);
        }
        cli_owner(uid, pid, &binary, info.cgroup)
    }

    fn fresh_flow(&mut self, key: &FlowKey) -> Option<Arc<PacketOwner>> {
        let fresh = self
            .flows
            .get(key)
            .is_some_and(|slot| self.fresh(slot.seen));
        if !fresh {
            return None;
        }
        let now = self.clock.now();
        let slot = self.flows.get_mut(key)?;
        slot.seen = now;
        Some(Arc::clone(&slot.owner))
    }

    fn fresh_port(&mut self, key: (u8, u16)) -> Option<Arc<PacketOwner>> {
        let fresh = self
            .ports
            .get(&key)
            .is_some_and(|slot| self.fresh(slot.seen));
        if !fresh {
            return None;
        }
        let now = self.clock.now();
        let slot = self.ports.get_mut(&key)?;
        slot.seen = now;
        Some(Arc::clone(&slot.owner))
    }

    fn fresh(&self, seen: Instant) -> bool {
        self.clock.now().saturating_duration_since(seen) < FLOW_GRACE
    }

    fn store_flow(&mut self, key: FlowKey, owner: Arc<PacketOwner>) -> Arc<PacketOwner> {
        self.flows.insert(
            key,
            Sticky {
                owner: Arc::clone(&owner),
                seen: self.clock.now(),
            },
        );
        if self.flows.len() > 4096 {
            let now = self.clock.now();
            self.flows
                .retain(|_, slot| now.saturating_duration_since(slot.seen) < FLOW_GRACE);
        }
        owner
    }

    fn store_port(&mut self, key: (u8, u16), owner: Arc<PacketOwner>) -> Arc<PacketOwner> {
        self.ports.insert(
            key,
            Sticky {
                owner: Arc::clone(&owner),
                seen: self.clock.now(),
            },
        );
        if self.ports.len() > 2048 {
            let now = self.clock.now();
            self.ports
                .retain(|_, slot| now.saturating_duration_since(slot.seen) < FLOW_GRACE);
        }
        owner
    }
}

/// Desktop id from a systemd user scope, if the cgroup names one.
///
/// `app-gnome-<id>-<pid>.scope`, `app-flatpak-<id>-<pid>.scope`, and
/// `app-<id>.service` / `app-<id>@<instance>.service`.
#[must_use]
pub fn desktop_id_from_cgroup(text: &str) -> Option<String> {
    let mut fallback = None;
    for line in text.lines() {
        let (prefix, path) = line.split_once("::").unwrap_or(("", line));
        let id = path.split('/').find_map(scope_segment);
        if prefix == "0" && id.is_some() {
            return id;
        } else if prefix != "0" && fallback.is_none() {
            fallback = id;
        }
    }
    fallback
}

fn scope_segment(segment: &str) -> Option<String> {
    if let Some(rest) = segment.strip_prefix("app-gnome-") {
        return scope_pid_suffix(rest);
    }
    if let Some(rest) = segment.strip_prefix("app-flatpak-") {
        return scope_pid_suffix(rest);
    }
    let rest = segment.strip_prefix("app-")?;
    if let Some((id, instance)) = rest.split_once('@') {
        let instance = instance.strip_suffix(".service")?;
        if id.is_empty() || instance.is_empty() {
            return None;
        }
        return Some(id.to_owned());
    }
    let id = rest.strip_suffix(".service")?;
    if id.is_empty() {
        None
    } else {
        Some(id.to_owned())
    }
}

fn scope_pid_suffix(rest: &str) -> Option<String> {
    let rest = rest.strip_suffix(".scope")?;
    let (id, digits) = rest.rsplit_once('-')?;
    if id.is_empty() || !digits.chars().all(|ch| ch.is_ascii_digit()) {
        None
    } else {
        Some(id.to_owned())
    }
}

fn binary_name(info: &ProcInfo) -> Option<String> {
    info.binary_name
        .clone()
        .filter(|name| !name.is_empty())
        .or_else(|| info.comm.clone().filter(|name| !name.is_empty()))
}

fn kind(value: AttributionKind) -> i32 {
    i32::from(value)
}

fn nonsocket() -> PacketOwner {
    PacketOwner {
        uid: 0,
        pid: None,
        app_id: String::new(),
        cgroup: None,
        binary_name: String::new(),
        desktop_id: String::new(),
        attribution_kind: kind(AttributionKind::NonSocket),
        display_name: "Non-socket".to_owned(),
        safe_target: String::new(),
        icon_key: String::new(),
    }
}

fn unidentified() -> PacketOwner {
    PacketOwner {
        uid: 0,
        pid: None,
        app_id: String::new(),
        cgroup: None,
        binary_name: String::new(),
        desktop_id: String::new(),
        attribution_kind: kind(AttributionKind::Unidentified),
        display_name: "Unidentified process".to_owned(),
        safe_target: String::new(),
        icon_key: String::new(),
    }
}

fn uid_only(uid: u32) -> PacketOwner {
    let label = format!("uid:{uid}");
    PacketOwner {
        uid,
        pid: None,
        app_id: label.clone(),
        cgroup: None,
        binary_name: String::new(),
        desktop_id: String::new(),
        attribution_kind: kind(AttributionKind::UidOnly),
        display_name: label,
        safe_target: String::new(),
        icon_key: String::new(),
    }
}

fn cgroup_field(text: String) -> Option<String> {
    if text.is_empty() { None } else { Some(text) }
}

fn desktop_owner(
    uid: u32,
    pid: u32,
    binary: &str,
    cgroup: String,
    desktop_id: String,
) -> PacketOwner {
    PacketOwner {
        uid,
        pid: Some(pid),
        app_id: binary.to_owned(),
        cgroup: cgroup_field(cgroup),
        binary_name: binary.to_owned(),
        desktop_id: desktop_id.clone(),
        attribution_kind: kind(AttributionKind::DesktopApp),
        display_name: desktop_id,
        safe_target: String::new(),
        icon_key: String::new(),
    }
}

fn runtime_owner(uid: u32, pid: u32, binary: &str, cgroup: String, target: &str) -> PacketOwner {
    PacketOwner {
        uid,
        pid: Some(pid),
        app_id: binary.to_owned(),
        cgroup: cgroup_field(cgroup),
        binary_name: binary.to_owned(),
        desktop_id: String::new(),
        attribution_kind: kind(AttributionKind::Runtime),
        display_name: format!("{binary} ({target})"),
        safe_target: target.to_owned(),
        icon_key: String::new(),
    }
}

fn cli_owner(uid: u32, pid: u32, binary: &str, cgroup: String) -> PacketOwner {
    PacketOwner {
        uid,
        pid: Some(pid),
        app_id: binary.to_owned(),
        cgroup: cgroup_field(cgroup),
        binary_name: binary.to_owned(),
        desktop_id: String::new(),
        attribution_kind: kind(AttributionKind::CliTool),
        display_name: binary.to_owned(),
        safe_target: String::new(),
        icon_key: String::new(),
    }
}

fn runtime_family(binary: &str) -> Option<&'static str> {
    match binary {
        "node" => Some("node"),
        "bun" => Some("bun"),
        "deno" => Some("deno"),
        "ruby" => Some("ruby"),
        "java" => Some("java"),
        "python" | "python3" => Some("python"),
        other if other.starts_with("python3.") || other.starts_with("python2.") => Some("python"),
        _ => None,
    }
}

fn is_runtime(binary: &str) -> bool {
    runtime_family(binary).is_some()
}

/// Sanitized runtime label. The raw command line is not returned.
fn safe_runtime_target(binary: &str, args: &[String]) -> String {
    let Some(family) = runtime_family(binary) else {
        return "inline".to_owned();
    };
    let mut positionals: Vec<&str> = Vec::new();
    let mut index = 1;
    let mut ended = false;
    while index < args.len() {
        let token = args[index].as_str();
        if !ended && token == "--" {
            ended = true;
            index += 1;
            continue;
        }
        if !ended && is_flag(token) {
            let name = flag_name(token);
            if is_inline_flag(family, name) {
                index += 1;
                if !flag_has_value(token) {
                    index += 1;
                }
                continue;
            }
            if is_target_flag(name) && !flag_has_value(token) {
                if let Some(next) = args.get(index + 1) {
                    positionals.push(next.as_str());
                }
                index += 2;
                continue;
            }
            if flag_has_value(token) || discards_next(family, name) {
                index += 1;
                if !flag_has_value(token) {
                    index += 1;
                }
                continue;
            }
            index += 1;
            continue;
        }
        positionals.push(token);
        index += 1;
    }
    if family == "deno" && positionals.first().is_some_and(|token| *token == "eval") {
        positionals.remove(0);
        if !positionals.is_empty() {
            positionals.remove(0);
        }
    }
    for token in positionals {
        if let Some(safe) = safe_positional(family, token) {
            return safe;
        }
    }
    "inline".to_owned()
}

fn is_flag(token: &str) -> bool {
    token.starts_with('-') && token != "-" && token != "--"
}

fn flag_name(token: &str) -> &str {
    token
        .trim_start_matches('-')
        .split('=')
        .next()
        .unwrap_or("")
}

fn flag_has_value(token: &str) -> bool {
    token.trim_start_matches('-').contains('=')
}

fn is_inline_flag(family: &str, name: &str) -> bool {
    match family {
        "node" | "bun" => matches!(name, "e" | "eval"),
        "python" => name == "c",
        "ruby" => name == "e",
        _ => false,
    }
}

fn is_target_flag(name: &str) -> bool {
    matches!(name, "m" | "module" | "jar")
}

fn discards_next(family: &str, name: &str) -> bool {
    match family {
        "node" | "bun" => matches!(
            name,
            "r" | "require"
                | "import"
                | "loader"
                | "experimental-loader"
                | "C"
                | "conditions"
                | "cpu-prof-dir"
                | "heap-prof-dir"
                | "redirect-warnings"
                | "env-file"
                | "experimental-policy"
                | "policy"
                | "input-type"
        ),
        "python" => matches!(name, "W" | "X" | "check-hash-based-pycs"),
        "ruby" => matches!(name, "r" | "I"),
        "java" => matches!(
            name,
            "cp" | "classpath"
                | "class-path"
                | "p"
                | "module-path"
                | "add-modules"
                | "add-exports"
                | "add-opens"
                | "add-reads"
                | "patch-module"
        ),
        "deno" => matches!(name, "config" | "import-map" | "lock"),
        _ => false,
    }
}

fn safe_positional(family: &str, token: &str) -> Option<String> {
    if is_url(token) || is_assignment(token) {
        return None;
    }
    if token.contains('/') {
        if matches!(family, "node" | "bun" | "deno")
            && let Some(name) = package_name_near(token)
            && !mentions_secret(&name)
        {
            return Some(name);
        }
        return sanitize_basename(token);
    }
    if is_jwt(token) || is_hex_blob(token) || is_base64_blob(token) || mentions_secret(token) {
        return None;
    }
    sanitize_token(token)
}

fn is_url(token: &str) -> bool {
    token.contains("://")
}

fn is_assignment(token: &str) -> bool {
    token.contains('=') && !token.contains('/') && !token.contains("://")
}

fn mentions_secret(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    lower.contains("secret")
        || lower.contains("password")
        || lower.contains("bearer")
        || token.contains(':')
}

fn is_jwt(token: &str) -> bool {
    let mut parts = token.split('.');
    let Some(header) = parts.next() else {
        return false;
    };
    let Some(body) = parts.next() else {
        return false;
    };
    let Some(sig) = parts.next() else {
        return false;
    };
    parts.next().is_none()
        && [header, body, sig].iter().all(|part| {
            part.len() >= 8
                && part
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
        })
}

fn is_hex_blob(token: &str) -> bool {
    token.len() >= 32 && token.chars().all(|ch| ch.is_ascii_hexdigit())
}

fn is_base64_blob(token: &str) -> bool {
    token.len() >= 32
        && !token.contains('/')
        && !token.contains('.')
        && token.chars().all(|ch| {
            ch.is_ascii_alphanumeric() || ch == '+' || ch == '=' || ch == '-' || ch == '_'
        })
        && token.chars().any(c_is_mixed)
}

fn c_is_mixed(ch: char) -> bool {
    ch.is_ascii_digit() || ch == '+' || ch == '='
}

fn sanitize_basename(path: &str) -> Option<String> {
    let name = Path::new(path).file_name()?.to_str()?;
    let name = name.strip_suffix(" (deleted)").unwrap_or(name);
    sanitize_token(strip_script_ext(name))
}

fn strip_script_ext(name: &str) -> &str {
    const EXTS: &[&str] = &[
        ".js", ".mjs", ".cjs", ".ts", ".tsx", ".jsx", ".py", ".rb", ".jar", ".class",
    ];
    for ext in EXTS {
        if let Some(stem) = name.strip_suffix(ext)
            && !stem.is_empty()
        {
            return stem;
        }
    }
    name
}

fn sanitize_token(raw: &str) -> Option<String> {
    let mut out = String::new();
    for ch in raw.chars() {
        if out.len() >= 40 {
            break;
        }
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
            out.push(ch);
        }
    }
    let out = out.trim_matches('.').to_owned();
    if out.is_empty() { None } else { Some(out) }
}

fn package_name_near(script: &str) -> Option<String> {
    let mut dir = Path::new(script).parent()?.to_path_buf();
    for _ in 0..6 {
        if let Some(name) = read_package_name(&dir.join("package.json")) {
            return Some(name);
        }
        if !dir.pop() {
            break;
        }
    }
    None
}

fn read_package_name(path: &Path) -> Option<String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOFOLLOW)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.file_type().is_file() || meta.file_type().is_fifo() || meta.len() > PACKAGE_JSON_MAX {
        return None;
    }
    if meta.mode() & 0o17_0000 != 0o10_0000 {
        return None;
    }
    let mut text = String::new();
    file.take(PACKAGE_JSON_MAX).read_to_string(&mut text).ok()?;
    let head = text.get(..4096).unwrap_or(&text);
    let name = json_string_field(head, "name")?;
    let last = name.rsplit('/').next().unwrap_or(name);
    let last = last.trim_start_matches('@');
    sanitize_token(last)
}

fn json_string_field<'a>(text: &'a str, field: &str) -> Option<&'a str> {
    let key = format!("\"{field}\"");
    let idx = text.find(&key)?;
    let rest = text[idx + key.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(&rest[..end])
}

struct Parsed {
    flow: FlowKey,
    tcp_syn: bool,
}

fn parse_packet(packet: &[u8]) -> Option<Parsed> {
    if packet.is_empty() {
        return None;
    }
    match packet[0] >> 4 {
        4 => parse_v4(packet),
        6 => parse_v6(packet),
        _ => None,
    }
}

fn parse_v4(packet: &[u8]) -> Option<Parsed> {
    if packet.len() < 20 {
        return None;
    }
    let ihl = usize::from(packet[0] & 0x0f) * 4;
    if ihl < 20 || packet.len() < ihl + 4 {
        return None;
    }
    let frag = u16::from_be_bytes([packet[6], packet[7]]);
    if frag & 0x1fff != 0 {
        return None;
    }
    let proto = packet[9];
    if !matches!(proto, 6 | 17) {
        return None;
    }
    let src = IpAddr::V4(Ipv4Addr::new(
        packet[12], packet[13], packet[14], packet[15],
    ));
    let dst = IpAddr::V4(Ipv4Addr::new(
        packet[16], packet[17], packet[18], packet[19],
    ));
    let src_port = u16::from_be_bytes([packet[ihl], packet[ihl + 1]]);
    let dst_port = u16::from_be_bytes([packet[ihl + 2], packet[ihl + 3]]);
    let tcp_syn = proto == 6 && packet.len() >= ihl + 14 && packet[ihl + 13] & TCP_SYN != 0;
    Some(Parsed {
        flow: FlowKey {
            proto,
            src,
            src_port,
            dst,
            dst_port,
        },
        tcp_syn,
    })
}

fn parse_v6(packet: &[u8]) -> Option<Parsed> {
    let (proto, at) = ipv6_l4(packet)?;
    if packet.len() < at + 4 {
        return None;
    }
    let src = IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(&packet[8..24]).ok()?));
    let dst = IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(&packet[24..40]).ok()?));
    let src_port = u16::from_be_bytes([packet[at], packet[at + 1]]);
    let dst_port = u16::from_be_bytes([packet[at + 2], packet[at + 3]]);
    let tcp_syn = proto == 6 && packet.len() >= at + 14 && packet[at + 13] & TCP_SYN != 0;
    Some(Parsed {
        flow: FlowKey {
            proto,
            src,
            src_port,
            dst,
            dst_port,
        },
        tcp_syn,
    })
}

fn ipv6_l4(packet: &[u8]) -> Option<(u8, usize)> {
    if packet.len() < 40 {
        return None;
    }
    let mut next = packet[6];
    let mut off = 40_usize;
    for _ in 0..8 {
        match next {
            6 | 17 => return Some((next, off)),
            0 | 43 | 60 => {
                if packet.len() < off + 2 {
                    return None;
                }
                let hdr = (usize::from(packet[off + 1]) + 1) * 8;
                next = packet[off];
                off = off.saturating_add(hdr);
            }
            44 => {
                if packet.len() < off + 8 {
                    return None;
                }
                let frag = u16::from_be_bytes([packet[off + 2], packet[off + 3]]);
                if frag & 0xfff8 != 0 {
                    return None;
                }
                next = packet[off];
                off = off.saturating_add(8);
            }
            _ => return None,
        }
        if off > packet.len() {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, VecDeque};
    use std::fs;
    use std::net::Ipv4Addr;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
    use std::time::Instant;

    use super::*;

    struct SeqDiag {
        exact: VecDeque<SocketHit>,
        ports: VecDeque<SocketHit>,
        calls: Arc<AtomicU32>,
    }

    impl SocketDiag for SeqDiag {
        fn lookup(&mut self, query: &SocketQuery) -> std::io::Result<SocketHit> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            let hit = match query {
                SocketQuery::Exact(_) => self.exact.pop_front(),
                SocketQuery::SourcePort { .. } => self.ports.pop_front(),
            };
            Ok(hit.unwrap_or(SocketHit::Absent))
        }
    }

    struct FakeProc {
        pids: HashMap<u64, u32>,
        infos: HashMap<u32, ProcInfo>,
        cmdlines: HashMap<u32, Vec<String>>,
        cmdline_reads: Arc<AtomicU32>,
    }

    impl ProcLookup for FakeProc {
        fn pid_for_inode(&mut self, inode: u64) -> Option<u32> {
            self.pids.get(&inode).copied()
        }

        fn inspect(&mut self, pid: u32) -> Option<ProcInfo> {
            self.infos.get(&pid).cloned()
        }

        fn cmdline(&mut self, pid: u32) -> Vec<String> {
            self.cmdline_reads.fetch_add(1, Ordering::Relaxed);
            self.cmdlines.get(&pid).cloned().unwrap_or_default()
        }
    }

    struct ManualClock {
        origin: Instant,
        offset_ms: Arc<AtomicU64>,
    }

    impl MonoNow for ManualClock {
        fn now(&self) -> Instant {
            self.origin + Duration::from_millis(self.offset_ms.load(Ordering::Relaxed))
        }
    }

    struct Harness {
        cache: SocketOwnerCache,
        calls: Arc<AtomicU32>,
        cmdline_reads: Arc<AtomicU32>,
        offset_ms: Arc<AtomicU64>,
    }

    fn harness(exact: Vec<SocketHit>, proc: FakeProc) -> Harness {
        let calls = Arc::new(AtomicU32::new(0));
        let cmdline_reads = proc.cmdline_reads.clone();
        let offset_ms = Arc::new(AtomicU64::new(0));
        let cache = SocketOwnerCache::from_parts(
            Box::new(SeqDiag {
                exact: exact.into(),
                ports: VecDeque::new(),
                calls: Arc::clone(&calls),
            }),
            Box::new(proc),
            Box::new(ManualClock {
                origin: Instant::now(),
                offset_ms: Arc::clone(&offset_ms),
            }),
        );
        Harness {
            cache,
            calls,
            cmdline_reads,
            offset_ms,
        }
    }

    fn proc_one(inode: u64, pid: u32, info: ProcInfo, cmdline: Vec<String>) -> FakeProc {
        let mut pids = HashMap::new();
        pids.insert(inode, pid);
        let mut infos = HashMap::new();
        infos.insert(pid, info);
        let mut cmdlines = HashMap::new();
        cmdlines.insert(pid, cmdline);
        FakeProc {
            pids,
            infos,
            cmdlines,
            cmdline_reads: Arc::new(AtomicU32::new(0)),
        }
    }

    fn info(binary: &str, cgroup: &str) -> ProcInfo {
        ProcInfo {
            binary_name: Some(binary.to_owned()),
            comm: Some(binary.to_owned()),
            cgroup: cgroup.to_owned(),
        }
    }

    fn tcp(syn: bool) -> Vec<u8> {
        let mut packet = vec![0_u8; 40];
        packet[0] = 0x45;
        packet[9] = 6;
        packet[12..16].copy_from_slice(&Ipv4Addr::new(192, 168, 1, 20).octets());
        packet[16..20].copy_from_slice(&Ipv4Addr::new(149, 88, 98, 48).octets());
        packet[20..22].copy_from_slice(&44321_u16.to_be_bytes());
        packet[22..24].copy_from_slice(&443_u16.to_be_bytes());
        packet[32] = 0x50;
        packet[33] = if syn { TCP_SYN } else { 0x10 };
        packet
    }

    #[test]
    fn syn_invalidates_a_sticky_owner_and_grace_keeps_teardown() {
        let mut rig = harness(
            vec![
                SocketHit::Found { uid: 1, inode: 10 },
                SocketHit::Found { uid: 1, inode: 20 },
                SocketHit::Absent,
            ],
            FakeProc {
                pids: HashMap::from([(10, 100), (20, 200)]),
                infos: HashMap::from([(100, info("old-bin", "")), (200, info("new-bin", ""))]),
                cmdlines: HashMap::new(),
                cmdline_reads: Arc::new(AtomicU32::new(0)),
            },
        );
        let first = rig.cache.resolve_packet(&tcp(false));
        assert_eq!(first.binary_name, "old-bin");
        assert_eq!(first.app_id, "old-bin");
        assert_eq!(rig.calls.load(Ordering::Relaxed), 1);
        let again = rig.cache.resolve_packet(&tcp(false));
        assert_eq!(again.binary_name, "old-bin");
        assert_eq!(rig.calls.load(Ordering::Relaxed), 1, "sticky skip");
        let syn = rig.cache.resolve_packet(&tcp(true));
        assert_eq!(syn.binary_name, "new-bin");
        assert_eq!(syn.app_id, "new-bin");
        assert_ne!(syn.binary_name, "old-bin");
        assert_eq!(rig.calls.load(Ordering::Relaxed), 2);
        rig.offset_ms.store(
            u64::try_from(FLOW_GRACE.as_millis()).unwrap_or(0) + 1_000,
            Ordering::Relaxed,
        );
        let gone = rig.cache.resolve_packet(&tcp(false));
        assert_eq!(gone.attribution_kind, kind(AttributionKind::Unidentified));
        assert_eq!(gone.binary_name, "");
        assert_ne!(gone.app_id, "unknown");
    }

    #[test]
    fn secrets_never_reach_the_runtime_label() {
        let secret = "supersecretvalue";
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N"; // gitleaks:allow
        let hex = "0123456789abcdef0123456789abcdef";
        let blob = "not-a-script-supersecretvalue";
        let cmdline = vec![
            "node".to_owned(),
            "--require".to_owned(),
            format!("/tmp/{secret}/preload.js"),
            format!("API_KEY={secret}"),
            format!("https://user:{secret}@example.com/hook"),
            jwt.to_owned(),
            hex.to_owned(),
            blob.to_owned(),
            "/tmp/lockin-ws2-missing/vite.js".to_owned(),
        ];
        let mut rig = harness(
            vec![SocketHit::Found { uid: 7, inode: 1 }],
            proc_one(1, 50, info("node", "0::/user.slice/session.scope"), cmdline),
        );
        let owner = rig.cache.resolve_packet(&tcp(true));
        assert_eq!(owner.attribution_kind, kind(AttributionKind::Runtime));
        assert_eq!(owner.binary_name, "node");
        assert_eq!(owner.app_id, "node");
        assert_eq!(owner.safe_target, "vite");
        assert_eq!(owner.display_name, "node (vite)");
        assert_eq!(owner.icon_key, "");
        let rendered = format!("{owner:?}");
        for leaked in [
            secret,
            jwt,
            hex,
            blob,
            "API_KEY",
            "/tmp",
            "example.com",
            "alice",
        ] {
            assert!(!owner.safe_target.contains(leaked), "{leaked}");
            assert!(!owner.display_name.contains(leaked), "{leaked}");
            assert!(!rendered.contains(leaked), "{leaked}");
        }
        assert_eq!(
            sanitize_basename("/home/alice/projects/vite.js").as_deref(),
            Some("vite")
        );
    }

    #[test]
    fn node_inline_is_not_the_eval_source() {
        let cmdline = vec![
            "node".to_owned(),
            "-e".to_owned(),
            "console.log(process.env.SUPERSECRETVALUE)".to_owned(),
        ];
        let mut rig = harness(
            vec![SocketHit::Found { uid: 7, inode: 1 }],
            proc_one(1, 51, info("node", ""), cmdline),
        );
        let owner = rig.cache.resolve_packet(&tcp(false));
        assert_eq!(owner.safe_target, "inline");
        assert_eq!(owner.display_name, "node (inline)");
        assert!(!owner.display_name.contains("SUPERSECRETVALUE"));
        assert!(!format!("{owner:?}").contains("SUPERSECRETVALUE"));
    }

    #[test]
    fn zen_bin_keeps_its_binary_and_gains_the_cgroup_desktop_id() {
        let cgroup = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-gnome-app.zen_browser.zen-4242.scope\n";
        let cmdline = vec!["zen-bin".to_owned(), "--secret=supersecretvalue".to_owned()];
        let mut rig = harness(
            vec![SocketHit::Found {
                uid: 1000,
                inode: 9,
            }],
            proc_one(9, 80, info("zen-bin", cgroup), cmdline),
        );
        let owner = rig.cache.resolve_packet(&tcp(true));
        assert_eq!(owner.binary_name, "zen-bin");
        assert_eq!(owner.app_id, "zen-bin");
        assert_eq!(owner.desktop_id, "app.zen_browser.zen");
        assert_ne!(owner.app_id, owner.desktop_id);
        assert_eq!(owner.attribution_kind, kind(AttributionKind::DesktopApp));
        assert_eq!(rig.cmdline_reads.load(Ordering::Relaxed), 0);
        assert!(!format!("{owner:?}").contains("supersecretvalue"));
    }

    #[test]
    fn uid_only_unidentified_and_non_socket_are_distinct() {
        let mut rig = harness(
            vec![SocketHit::Found { uid: 42, inode: 5 }, SocketHit::Absent],
            FakeProc {
                pids: HashMap::new(),
                infos: HashMap::new(),
                cmdlines: HashMap::new(),
                cmdline_reads: Arc::new(AtomicU32::new(0)),
            },
        );
        let uid_only = rig.cache.resolve_packet(&tcp(false));
        assert_eq!(uid_only.attribution_kind, kind(AttributionKind::UidOnly));
        assert_eq!(uid_only.app_id, "uid:42");
        assert_eq!(uid_only.uid, 42);
        assert_eq!(uid_only.binary_name, "");
        assert!(uid_only.pid.is_none());

        let missing = rig.cache.resolve_packet(&{
            let mut packet = tcp(true);
            packet[20..22].copy_from_slice(&1111_u16.to_be_bytes());
            packet
        });
        assert_eq!(
            missing.attribution_kind,
            kind(AttributionKind::Unidentified)
        );
        assert_eq!(missing.app_id, "");
        assert_eq!(missing.display_name, "Unidentified process");

        let mut icmp = vec![0_u8; 28];
        icmp[0] = 0x45;
        icmp[9] = 1;
        let calls_before = rig.calls.load(Ordering::Relaxed);
        let nonsock = rig.cache.resolve_packet(&icmp);
        assert_eq!(nonsock.attribution_kind, kind(AttributionKind::NonSocket));
        assert_eq!(nonsock.app_id, "");
        assert_eq!(rig.calls.load(Ordering::Relaxed), calls_before);

        let kinds = [
            uid_only.attribution_kind,
            missing.attribution_kind,
            nonsock.attribution_kind,
        ];
        assert_eq!(
            kinds.iter().collect::<std::collections::HashSet<_>>().len(),
            3
        );
        for owner in [&uid_only, &missing, &nonsock] {
            assert_ne!(owner.app_id, "unknown");
        }
    }

    #[test]
    fn adb_without_a_desktop_scope_is_a_cli_tool() {
        let mut rig = harness(
            vec![SocketHit::Found {
                uid: 1000,
                inode: 3,
            }],
            proc_one(
                3,
                9,
                info("adb", "0::/user.slice/session.scope"),
                vec!["adb".into(), "connect".into()],
            ),
        );
        let owner = rig.cache.resolve_packet(&tcp(true));
        assert_eq!(owner.attribution_kind, kind(AttributionKind::CliTool));
        assert_eq!(owner.binary_name, "adb");
        assert_eq!(owner.app_id, "adb");
        assert_eq!(owner.display_name, "adb");
        assert_eq!(owner.desktop_id, "");
        assert_eq!(owner.icon_key, "");
        assert_eq!(owner.safe_target, "");
        assert_eq!(rig.cmdline_reads.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn cgroup_scopes_yield_desktop_ids() {
        assert_eq!(
            desktop_id_from_cgroup(
                "0::/user.slice/app.slice/app-gnome-app.zen_browser.zen-4242.scope"
            )
            .as_deref(),
            Some("app.zen_browser.zen")
        );
        assert_eq!(
            desktop_id_from_cgroup("0::/app-flatpak-com.msob7y.namida-77.scope").as_deref(),
            Some("com.msob7y.namida")
        );
        assert_eq!(
            desktop_id_from_cgroup("0::/app-com.msob7y.namida.service").as_deref(),
            Some("com.msob7y.namida")
        );
        assert_eq!(
            desktop_id_from_cgroup("0::/app-org.gnome.Nautilus@123.service").as_deref(),
            Some("org.gnome.Nautilus")
        );
        assert!(desktop_id_from_cgroup("0::/user.slice/session.scope").is_none());
    }

    #[test]
    fn python_module_and_package_name_stay_sanitized() {
        assert_eq!(
            safe_runtime_target(
                "python3",
                &[
                    "python3".into(),
                    "-m".into(),
                    "http.server".into(),
                    "API_KEY=supersecretvalue".into(),
                ]
            ),
            "http.server"
        );
        assert_eq!(
            safe_runtime_target(
                "python3",
                &["python3".into(), "-c".into(), "print(1)".into()]
            ),
            "inline"
        );
        let dir = std::env::temp_dir().join(format!("lockin-ws2-pkg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("node_modules/vite/bin")).expect("dir");
        fs::write(
            dir.join("package.json"),
            r#"{"name":"@scope/vite-app","private":true}"#,
        )
        .expect("package");
        let script = dir.join("node_modules/vite/bin/vite.js");
        fs::write(&script, b"").expect("script");
        let target = safe_runtime_target(
            "node",
            &["node".into(), script.to_string_lossy().into_owned()],
        );
        assert_eq!(target, "vite-app");
        assert!(!target.contains("scope"));
        assert!(!target.contains('/'));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_ipv4_udp_and_ipv6_tcp_ports() {
        let mut udp = vec![0_u8; 28];
        udp[0] = 0x45;
        udp[9] = 17;
        udp[20] = 0xD4;
        udp[21] = 0x31;
        udp[22] = 0x00;
        udp[23] = 0x35;
        let parsed = parse_packet(&udp).expect("udp");
        assert_eq!(parsed.flow.proto, 17);
        assert_eq!(parsed.flow.src_port, 54321);
        assert!(!parsed.tcp_syn);

        let mut tcp6 = vec![0_u8; 60];
        tcp6[0] = 0x60;
        tcp6[6] = 6;
        tcp6[40] = 0x1F;
        tcp6[41] = 0x90;
        tcp6[53] = TCP_SYN;
        let parsed = parse_packet(&tcp6).expect("tcp6");
        assert_eq!(parsed.flow.src_port, 8080);
        assert!(parsed.tcp_syn);
        assert!(parse_packet(&[0x45, 1]).is_none());
    }
}
