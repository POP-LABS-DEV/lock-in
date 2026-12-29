//! nftables and iproute2 text for `lockind`. Nothing here is applied.
//! [`crate::nft`] and [`crate::netlink`] own the text. [`crate::apply`] runs it.

/// Packet mark on carrier sockets. `ip rule` skips this mark.
pub const FWMARK: u32 = 0x4c49;

/// Policy routing table for unmarked traffic while the tunnel is up.
pub const ROUTE_TABLE: u32 = 51820;

/// nftables table. Teardown deletes this table and nothing else.
pub const NFT_TABLE: &str = "lockin_net";

/// Local TUN address. DNS answers are served at [`DNS_ADDR`].
pub const TUN_ADDR: &str = "10.7.0.2/24";

/// Resolver address inside the TUN.
pub const DNS_ADDR: &str = "10.7.0.1";

/// What the generated rules are allowed to touch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetSpec {
    pub tun_name: String,
    /// Extra DNS/DoT drops and the policy route. Off leaves the main table alone.
    pub require_vpn: bool,
}

impl Default for NetSpec {
    fn default() -> Self {
        Self {
            tun_name: "lockin0".to_owned(),
            require_vpn: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameError;

impl std::fmt::Display for NameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("interface name must be 1-15 letters, digits, '.' '_' or '-'")
    }
}

impl std::error::Error for NameError {}

/// Interface names that can be dropped into a command without a shell escape.
#[must_use]
pub fn valid_ifname(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if name.len() > 15 || !first.is_ascii_alphabetic() {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// Filter table. Chain policy stays `accept`. Drops are unmarked DNS and `DoT` only.
///
/// # Errors
///
/// [`NameError`] when `spec.tun_name` is not a safe interface name.
pub fn nftables(spec: &NetSpec) -> Result<String, NameError> {
    crate::nft::document(spec)
}

/// Commands a later daemon would run. This crate does not run them.
///
/// # Errors
///
/// [`NameError`] when `spec.tun_name` is not a safe interface name.
pub fn host_setup(spec: &NetSpec) -> Result<String, NameError> {
    let plan = crate::netlink::setup_plan(spec)?;
    let cmds: Vec<_> = plan.apply.into_iter().filter(|cmd| !cmd.is_nft()).collect();
    Ok(crate::netlink::script(&cmds))
}

/// Undo [`host_setup`] and delete only `inet lockin_net`.
///
/// # Errors
///
/// [`NameError`] when `spec.tun_name` is not a safe interface name.
pub fn host_teardown(spec: &NetSpec) -> Result<String, NameError> {
    let plan = crate::netlink::setup_plan(spec)?;
    Ok(crate::netlink::script(&plan.teardown))
}

/// True when the text keeps loopback, Tailscale, and the mark, and does not
/// name package managers or service managers.
#[must_use]
pub fn rules_stay_scoped(text: &str) -> bool {
    let has_allow = text.contains("oifname \"lo\"")
        && text.contains("tailscale0")
        && text.contains("100.64.0.0/10")
        && text.contains("0x4c49")
        && text.contains("policy accept");
    has_allow && !mentions_unrelated_admin(text)
}

/// `ip` / `nft` lines must not grow a kill switch for the rest of the machine.
#[must_use]
pub fn commands_stay_scoped(text: &str) -> bool {
    !mentions_unrelated_admin(text)
        && !text.contains("flush ruleset")
        && !text.contains("policy drop")
}

fn mentions_unrelated_admin(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["pacman", "stash", "systemctl", "pkexec", "sudo"]
        .iter()
        .any(|word| lower.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_vpn_allows_loopback_tailscale_and_mark() {
        let spec = NetSpec::default();
        let nft = nftables(&spec).expect("name");
        let setup = host_setup(&spec).expect("name");
        let tear = host_teardown(&spec).expect("name");
        assert!(rules_stay_scoped(&nft), "{nft}");
        assert!(commands_stay_scoped(&setup), "{setup}");
        assert!(commands_stay_scoped(&tear), "{tear}");
        assert!(nft.contains("::1"));
        assert!(nft.contains("127.0.0.0/8"));
        assert!(nft.contains("udp dport 53 drop"));
        assert!(nft.contains("tcp dport 853 drop"));
        assert!(setup.contains("not fwmark 0x4c49 lookup 51820"));
        assert!(setup.contains("10.7.0.2/24"));
        assert!(tear.contains("nft delete table inet lockin_net"));
        assert!(!nft.contains("policy drop"));
    }

    #[test]
    fn without_require_vpn_there_is_no_killswitch() {
        let spec = NetSpec {
            tun_name: "lockin0".to_owned(),
            require_vpn: false,
        };
        let nft = nftables(&spec).expect("name");
        let setup = host_setup(&spec).expect("name");
        assert!(rules_stay_scoped(&nft));
        assert!(!nft.contains("dport 53"));
        assert!(!nft.contains("dport 853"));
        assert!(!setup.contains("lookup 51820"));
        assert!(commands_stay_scoped(&setup));
    }

    #[test]
    fn rejects_names_that_could_escape_a_command() {
        for bad in [
            "",
            "lock in",
            "lockin0;reboot",
            "1tun",
            "../tun",
            "lockin0\n",
        ] {
            let spec = NetSpec {
                tun_name: bad.to_owned(),
                require_vpn: true,
            };
            assert!(nftables(&spec).is_err(), "{bad}");
            assert!(host_setup(&spec).is_err(), "{bad}");
        }
    }

    #[test]
    fn hardened_nft_blocks_doh_ipv6_leak_and_unmanaged_browsers_while_staying_scoped() {
        let spec = crate::nft::HardenedNetSpec {
            base: NetSpec::default(),
            block_doh_dot: true,
            block_ipv6_leak: true,
            dns_sink_port: Some(48753),
            unmanaged_browser_cgroups: vec!["user.slice/user-1000.slice/app-tor.scope".to_owned()],
            ..Default::default()
        };
        let doc = crate::nft::hardened_document(&spec).expect("hardened");
        assert!(rules_stay_scoped(&doc), "{doc}");
        assert!(commands_stay_scoped(&doc), "{doc}");
        assert!(doc.contains("set doh4"));
        assert!(doc.contains("set doh6"));
        assert!(doc.contains("udp dport 853 drop"));
        assert!(doc.contains("meta nfproto ipv6 drop"));
        assert!(doc.contains("redirect to :48753"));
        assert!(doc.contains("table inet lockin_browsers"));
        assert!(doc.contains("app-tor.scope"));
    }
}
