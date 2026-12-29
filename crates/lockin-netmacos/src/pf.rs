//! `pf` text for the Lock-In utun. Nothing here flushes the host ruleset.
//!
//! Rules live in nested anchor [`PF_ANCHOR`] (`com.apple/lockin`). Default
//! `/etc/pf.conf` evaluates `anchor "com.apple/*"`, so this nested name is
//! reached without rewriting the main ruleset. Teardown clears that anchor only.
//! `pfctl -F all` is never emitted.

use std::fmt::Write as _;
use std::net::ToSocketAddrs;
use std::process::Command;

/// Nested pf anchor under the default `com.apple/*` evaluation.
pub const PF_ANCHOR: &str = "com.apple/lockin";

/// Known public DoH IPv4 resolvers, matching the Linux carrier list.
pub const KNOWN_DOH_V4: &[&str] = &[
    "1.1.1.1",
    "1.0.0.1",
    "8.8.8.8",
    "8.8.4.4",
    "9.9.9.9",
    "149.112.112.112",
];

/// Known public DoH IPv6 resolvers.
pub const KNOWN_DOH_V6: &[&str] = &[
    "2606:4700:4700::1111",
    "2606:4700:4700::1001",
    "2001:4860:4860::8888",
    "2001:4860:4860::8844",
    "2620:fe::fe",
    "2620:fe::9",
];

/// What the generated rules are allowed to touch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PfSpec {
    pub tun_name: String,
    pub require_vpn: bool,
    pub block_doh_dot: bool,
    pub tunnel_endpoint: String,
}

impl Default for PfSpec {
    fn default() -> Self {
        Self {
            tun_name: "utun7".to_owned(),
            require_vpn: true,
            block_doh_dot: true,
            tunnel_endpoint: String::new(),
        }
    }
}

/// Interface names that can be dropped into a pf rule without a shell escape.
#[must_use]
pub fn valid_ifname(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if name.len() > 15 || !first.is_ascii_alphabetic() {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Anchor body. Default policy stays pass. DNS is redirected into utun first;
/// leftover plaintext DNS on the physical path is dropped. Port 53 is never
/// blocked on the tunnel itself.
///
/// # Errors
/// Returns a message when `spec.tun_name` is not a safe interface name.
pub fn pf_anchor_rules(spec: &PfSpec) -> Result<String, String> {
    if !valid_ifname(&spec.tun_name) {
        return Err("interface name must be 1-15 letters, digits, '_' or '-'".to_owned());
    }
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Lock-In anchor {PF_ANCHOR}. Does not change other anchors."
    );
    // pf evaluates rules last-match-wins unless `quick` is set: emit default drops
    // first so the specific pass rules below take precedence.
    if spec.require_vpn {
        // Kill-switch: leftover internet traffic must not leave a physical iface.
        let _ = writeln!(
            out,
            "block drop out on ! {} inet from any to any",
            spec.tun_name
        );
        let _ = writeln!(
            out,
            "block drop out on ! {} inet6 from any to any",
            spec.tun_name
        );
        // Host DNS is pointed at 10.7.0.1, so queries enter utun. Drop leftover
        // plaintext DNS that still tries to leave a physical interface.
        let _ = writeln!(
            out,
            "block drop out on ! {} proto {{ tcp udp }} from any to any port 53",
            spec.tun_name
        );
        // Link-local, ULA, and multicast IPv6 stay reachable; internet v6 does not.
        let _ = writeln!(
            out,
            "pass out on ! {} inet6 from any to {{ fe80::/10, fc00::/7, ff02::/16 }}",
            spec.tun_name
        );
        let _ = writeln!(
            out,
            "pass out on ! {} proto udp from any to any port 67",
            spec.tun_name
        );
        let _ = writeln!(
            out,
            "pass out on ! {} proto udp from any to any port 68",
            spec.tun_name
        );
        for (host, port) in endpoint_targets(&spec.tunnel_endpoint) {
            let _ = writeln!(
                out,
                "pass out on ! {} proto {{ tcp udp }} from any to {host} port {port}",
                spec.tun_name
            );
        }
        if spec.tunnel_endpoint.is_empty() {
            // Direct / DNS-only mode: lockind (root) forwards allowed flows on the physical iface.
            let _ = writeln!(
                out,
                "pass out on ! {} inet from any to any user root",
                spec.tun_name
            );
        }
    }
    if spec.block_doh_dot {
        let _ = writeln!(
            out,
            "block drop out on ! {} proto {{ tcp udp }} from any to any port 853",
            spec.tun_name
        );
        for addr in KNOWN_DOH_V4.iter().chain(KNOWN_DOH_V6.iter()) {
            let _ = writeln!(
                out,
                "block drop out on ! {} proto {{ tcp udp }} from any to {addr} port 443",
                spec.tun_name
            );
        }
    }
    let _ = writeln!(out, "pass on lo0");
    let _ = writeln!(out, "pass on {}", spec.tun_name);
    if spec.require_vpn {
        let _ = writeln!(
            out,
            "pass out on {} proto {{ tcp udp }} from any to any port 53",
            spec.tun_name
        );
    }
    let _ = writeln!(out, "pass out proto tcp from any to 127.0.0.1 port 8790");
    let _ = writeln!(out, "pass out proto tcp from any to 127.0.0.1 port 8791");
    Ok(out)
}

fn endpoint_targets(endpoint: &str) -> Vec<(String, u16)> {
    if let Some(pair) = split_endpoint(endpoint) {
        return vec![pair];
    }
    let Some((host, port)) = split_host_port(endpoint) else {
        return Vec::new();
    };
    if !valid_hostname(&host) {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Ok(addrs) = (host.as_str(), port).to_socket_addrs() {
        for addr in addrs {
            let ip = addr.ip().to_string();
            if !out
                .iter()
                .any(|(seen, seen_port)| seen == &ip && *seen_port == port)
            {
                out.push((ip, port));
            }
        }
    }
    out
}

fn split_host_port(endpoint: &str) -> Option<(String, u16)> {
    let endpoint = endpoint.trim();
    if endpoint.is_empty() {
        return None;
    }
    if let Some(rest) = endpoint.strip_prefix('[') {
        let (host, port) = rest.split_once("]:")?;
        return Some((host.to_owned(), port.parse().ok()?));
    }
    let (host, port) = endpoint.rsplit_once(':')?;
    Some((host.to_owned(), port.parse().ok()?))
}

fn valid_hostname(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

fn split_endpoint(endpoint: &str) -> Option<(String, u16)> {
    let endpoint = endpoint.trim();
    if endpoint.is_empty() {
        return None;
    }
    if let Some(rest) = endpoint.strip_prefix('[') {
        let (host, port) = rest.split_once("]:")?;
        let port = port.parse().ok()?;
        if host.chars().all(|c| c.is_ascii_hexdigit() || c == ':') {
            return Some((host.to_owned(), port));
        }
        return None;
    }
    let (host, port) = endpoint.rsplit_once(':')?;
    let port = port.parse().ok()?;
    if host.parse::<std::net::IpAddr>().is_ok() {
        Some((host.to_owned(), port))
    } else {
        None
    }
}

/// True when the generated text never flushes pf or default-denies the machine.
#[must_use]
pub fn pf_rules_stay_scoped(rules: &str) -> bool {
    let lower = rules.to_ascii_lowercase();
    if lower.contains("pfctl -f all") || lower.contains("-f all") {
        return false;
    }
    if lower.contains("block drop all") || lower.contains("block all") {
        return false;
    }
    if lower.contains("set skip on") && !lower.contains("set skip on lo0") {
        return false;
    }
    if lower.contains("port 53") && !lower.contains("on !") && !lower.contains("pass out on") {
        return false;
    }
    true
}

/// True when this process can talk to pf (`pfctl` needs root).
#[must_use]
pub fn pf_available() -> bool {
    is_root()
}

fn is_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .is_some_and(|s| s.trim() == "0")
}

/// Enable pf and load [`PF_ANCHOR`]. Does not call `pfctl -F all`.
///
/// # Errors
/// Returns the `pfctl` failure text. Refuses to call `pfctl` without root.
pub fn apply_anchor(rules: &str) -> Result<(), String> {
    if !pf_rules_stay_scoped(rules) {
        return Err("refusing unscoped pf rules".to_owned());
    }
    if !is_root() {
        return Err("pfctl needs root; start the tunnel with sudo LOCKIN_MAC_NET=1".to_owned());
    }
    let enable = Command::new("pfctl")
        .args(["-E"])
        .output()
        .map_err(|e| e.to_string())?;
    if !enable.status.success() {
        let err = String::from_utf8_lossy(&enable.stderr);
        if !err.to_ascii_lowercase().contains("already enabled") {
            tracing::warn!(%err, "pfctl -E did not enable pf");
        }
    }
    let mut child = Command::new("pfctl")
        .args(["-a", PF_ANCHOR, "-f", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(stdin) = child.stdin.as_mut() {
        use std::io::Write;
        stdin
            .write_all(rules.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// Clears only [`PF_ANCHOR`]. Never `pfctl -F all`.
///
/// # Errors
/// Returns the `pfctl` failure text.
pub fn teardown_anchor() -> Result<(), String> {
    if !is_root() {
        return Err("pfctl needs root".to_owned());
    }
    let out = Command::new("pfctl")
        .args(["-a", PF_ANCHOR, "-F", "rules"])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pf_rules_are_scoped_to_the_lockin_tunnel() {
        let rules = pf_anchor_rules(&PfSpec::default()).expect("rules");
        assert!(pf_rules_stay_scoped(&rules));
        assert!(rules.contains("pass on utun7"));
        assert!(rules.contains("port 53"));
        assert!(rules.contains("on ! utun7"));
        assert!(rules.contains("port 853"));
        assert!(rules.contains("proto { tcp udp }"));
        assert!(rules.contains("inet6"));
        assert!(rules.contains("block drop out on ! utun7 inet from any to any"));
        assert!(rules.contains("2606:4700:4700::1111"));
        assert!(!rules.to_ascii_lowercase().contains("-f all"));
        assert!(!rules.contains("block drop all"));
        assert!(!rules.contains("block drop out proto { tcp udp } from any to any port 53"));
        assert!(valid_ifname("utun7"));
        assert!(!valid_ifname("utun7; pfctl -F all"));
        assert!(!valid_ifname(""));
        assert_eq!(PF_ANCHOR, "com.apple/lockin");
        if !pf_available() {
            let err = apply_anchor("pass on utun7\n").expect_err("non-root pf");
            assert!(err.contains("root"), "{err}");
        }
    }

    #[test]
    fn refuse_flush_all_and_default_deny() {
        assert!(!pf_rules_stay_scoped("pfctl -F all"));
        assert!(!pf_rules_stay_scoped("block drop all"));
        assert!(pf_rules_stay_scoped("pass on utun7\n"));
        assert!(!pf_rules_stay_scoped(
            "block drop out proto { tcp udp } from any to any port 53\n"
        ));
    }
}
