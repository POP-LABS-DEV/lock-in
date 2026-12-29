//! Address, route, and policy-rule commands for the carrier TUN.
//!
//! The commands are data. [`crate::apply::CarrierNet`] is what runs them,
//! and only when `--net-carrier` is on.

use crate::nft;
use crate::rules::{
    DNS_ADDR, FWMARK, NFT_TABLE, NameError, NetSpec, ROUTE_TABLE, TUN_ADDR, valid_ifname,
};

/// TUN MTU. Matches the text [`crate::rules::host_setup`] prints.
pub const TUN_MTU: u32 = 1280;

/// `ip rule` priority for the unmarked lookup.
pub const RULE_PRIORITY: u32 = 100;

/// One argv the apply path would execute. `stdin` is the nft document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Argv {
    pub program: &'static str,
    pub args: Vec<String>,
    pub stdin: Option<String>,
}

impl Argv {
    #[must_use]
    pub fn line(&self) -> String {
        let mut line = self.program.to_owned();
        for arg in &self.args {
            line.push(' ');
            line.push_str(arg);
        }
        line
    }
}

/// One setup or teardown step. [`Self::inverse`] undoes an apply step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetCmd {
    IpLinkUp {
        dev: String,
        mtu: u32,
    },
    IpLinkDown {
        dev: String,
    },
    IpAddrReplace {
        dev: String,
        addr: String,
    },
    IpAddrDel {
        dev: String,
        addr: String,
    },
    IpRouteReplace {
        dev: String,
        table: u32,
    },
    IpRouteFlush {
        table: u32,
    },
    IpRuleAdd {
        mark: u32,
        table: u32,
        priority: u32,
    },
    IpRuleDel {
        mark: u32,
        table: u32,
        priority: u32,
    },
    NftInstall {
        document: String,
    },
    NftDelete {
        family: String,
        table: String,
    },
    ResolvectlDns {
        dev: String,
        addr: String,
    },
    ResolvectlDomain {
        dev: String,
        domain: String,
    },
    ResolvectlRevert {
        dev: String,
    },
}

impl NetCmd {
    /// The step that removes what this step installed.
    #[must_use]
    pub fn inverse(&self) -> Self {
        match self {
            Self::IpLinkUp { dev, .. } => Self::IpLinkDown { dev: dev.clone() },
            Self::IpLinkDown { dev } => Self::IpLinkUp {
                dev: dev.clone(),
                mtu: TUN_MTU,
            },
            Self::IpAddrReplace { dev, addr } => Self::IpAddrDel {
                dev: dev.clone(),
                addr: addr.clone(),
            },
            Self::IpAddrDel { dev, addr } => Self::IpAddrReplace {
                dev: dev.clone(),
                addr: addr.clone(),
            },
            Self::IpRouteReplace { table, .. } => Self::IpRouteFlush { table: *table },
            Self::IpRouteFlush { table } => Self::IpRouteReplace {
                dev: String::new(),
                table: *table,
            },
            Self::IpRuleAdd {
                mark,
                table,
                priority,
            } => Self::IpRuleDel {
                mark: *mark,
                table: *table,
                priority: *priority,
            },
            Self::IpRuleDel {
                mark,
                table,
                priority,
            } => Self::IpRuleAdd {
                mark: *mark,
                table: *table,
                priority: *priority,
            },
            Self::NftInstall { .. } => Self::NftDelete {
                family: "inet".to_owned(),
                table: NFT_TABLE.to_owned(),
            },
            Self::NftDelete { .. } => Self::NftInstall {
                document: String::new(),
            },
            Self::ResolvectlDns { dev, .. }
            | Self::ResolvectlDomain { dev, .. }
            | Self::ResolvectlRevert { dev } => Self::ResolvectlRevert { dev: dev.clone() },
        }
    }

    #[must_use]
    pub fn is_resolvectl(&self) -> bool {
        matches!(
            self,
            Self::ResolvectlDns { .. }
                | Self::ResolvectlDomain { .. }
                | Self::ResolvectlRevert { .. }
        )
    }

    #[must_use]
    pub fn is_nft(&self) -> bool {
        matches!(self, Self::NftInstall { .. } | Self::NftDelete { .. })
    }

    #[must_use]
    pub fn argv(&self) -> Argv {
        match self {
            Self::IpLinkUp { dev, mtu } => ip(vec![
                "link".to_owned(),
                "set".to_owned(),
                "dev".to_owned(),
                dev.clone(),
                "mtu".to_owned(),
                mtu.to_string(),
                "up".to_owned(),
            ]),
            Self::IpLinkDown { dev } => ip(vec![
                "link".to_owned(),
                "set".to_owned(),
                "dev".to_owned(),
                dev.clone(),
                "down".to_owned(),
            ]),
            Self::IpAddrReplace { dev, addr } => ip(vec![
                "addr".to_owned(),
                "replace".to_owned(),
                addr.clone(),
                "dev".to_owned(),
                dev.clone(),
            ]),
            Self::IpAddrDel { dev, addr } => ip(vec![
                "addr".to_owned(),
                "del".to_owned(),
                addr.clone(),
                "dev".to_owned(),
                dev.clone(),
            ]),
            Self::IpRouteReplace { dev, table } => ip(vec![
                "route".to_owned(),
                "replace".to_owned(),
                "default".to_owned(),
                "dev".to_owned(),
                dev.clone(),
                "table".to_owned(),
                table.to_string(),
            ]),
            Self::IpRouteFlush { table } => ip(vec![
                "route".to_owned(),
                "flush".to_owned(),
                "table".to_owned(),
                table.to_string(),
            ]),
            Self::IpRuleAdd {
                mark,
                table,
                priority,
            } => ip(vec![
                "rule".to_owned(),
                "add".to_owned(),
                "not".to_owned(),
                "fwmark".to_owned(),
                format!("{mark:#x}"),
                "lookup".to_owned(),
                table.to_string(),
                "priority".to_owned(),
                priority.to_string(),
            ]),
            Self::IpRuleDel {
                mark,
                table,
                priority,
            } => ip(vec![
                "rule".to_owned(),
                "del".to_owned(),
                "not".to_owned(),
                "fwmark".to_owned(),
                format!("{mark:#x}"),
                "lookup".to_owned(),
                table.to_string(),
                "priority".to_owned(),
                priority.to_string(),
            ]),
            Self::NftInstall { document } => Argv {
                program: "nft",
                args: vec!["-f".to_owned(), "-".to_owned()],
                stdin: Some(document.clone()),
            },
            Self::NftDelete { family, table } => Argv {
                program: "nft",
                args: vec![
                    "delete".to_owned(),
                    "table".to_owned(),
                    family.clone(),
                    table.clone(),
                ],
                stdin: None,
            },
            Self::ResolvectlDns { dev, addr } => {
                resolvectl(vec!["dns".to_owned(), dev.clone(), addr.clone()])
            }
            Self::ResolvectlDomain { dev, domain } => {
                resolvectl(vec!["domain".to_owned(), dev.clone(), domain.clone()])
            }
            Self::ResolvectlRevert { dev } => resolvectl(vec!["revert".to_owned(), dev.clone()]),
        }
    }

    #[must_use]
    pub fn line(&self) -> String {
        self.argv().line()
    }
}

fn ip(args: Vec<String>) -> Argv {
    Argv {
        program: "ip",
        args,
        stdin: None,
    }
}

fn resolvectl(args: Vec<String>) -> Argv {
    Argv {
        program: "resolvectl",
        args,
        stdin: None,
    }
}

/// What `--net-carrier` would install. `apply` is empty of the policy route
/// when `install_policy_route` is false. `rule` and `default_route` are still
/// filled in so the shape is visible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupPlan {
    pub tun_name: String,
    pub tun_addr: String,
    pub tun_mtu: u32,
    pub dns_addr: String,
    pub fwmark: u32,
    pub route_table: u32,
    /// `not fwmark 0x4c49 lookup 51820`.
    pub rule: String,
    /// `default dev <tun> table 51820`.
    pub default_route: String,
    pub install_policy_route: bool,
    pub nft_document: String,
    pub apply: Vec<NetCmd>,
    pub teardown: Vec<NetCmd>,
}

/// Builds the TUN, rule, route, nft, and DNS steps for `spec`.
///
/// # Errors
///
/// [`NameError`] when `spec.tun_name` is not a safe interface name.
#[must_use = "the plan is the only list the apply path may run"]
pub fn setup_plan(spec: &NetSpec) -> Result<SetupPlan, NameError> {
    if !valid_ifname(&spec.tun_name) {
        return Err(NameError);
    }
    let nft_document = nft::document(spec)?;
    let dev = spec.tun_name.clone();
    let rule = format!("not fwmark {FWMARK:#x} lookup {ROUTE_TABLE}");
    let default_route = format!("default dev {dev} table {ROUTE_TABLE}");
    let mut apply = vec![
        NetCmd::IpLinkUp {
            dev: dev.clone(),
            mtu: TUN_MTU,
        },
        NetCmd::IpAddrReplace {
            dev: dev.clone(),
            addr: TUN_ADDR.to_owned(),
        },
    ];
    if spec.require_vpn {
        apply.push(NetCmd::IpRouteReplace {
            dev: dev.clone(),
            table: ROUTE_TABLE,
        });
        apply.push(NetCmd::IpRuleAdd {
            mark: FWMARK,
            table: ROUTE_TABLE,
            priority: RULE_PRIORITY,
        });
    }
    apply.push(NetCmd::NftInstall {
        document: nft_document.clone(),
    });
    apply.push(NetCmd::ResolvectlDns {
        dev: dev.clone(),
        addr: DNS_ADDR.to_owned(),
    });
    apply.push(NetCmd::ResolvectlDomain {
        dev,
        domain: "~.".to_owned(),
    });
    let teardown = apply.iter().rev().map(NetCmd::inverse).collect();
    Ok(SetupPlan {
        tun_name: spec.tun_name.clone(),
        tun_addr: TUN_ADDR.to_owned(),
        tun_mtu: TUN_MTU,
        dns_addr: DNS_ADDR.to_owned(),
        fwmark: FWMARK,
        route_table: ROUTE_TABLE,
        rule,
        default_route,
        install_policy_route: spec.require_vpn,
        nft_document,
        apply,
        teardown,
    })
}

/// Shell-shaped lines for the legacy string helpers. Each command is one line.
#[must_use]
pub fn script(cmds: &[NetCmd]) -> String {
    let mut out = String::new();
    for cmd in cmds {
        out.push_str(&cmd.line());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::commands_stay_scoped;

    fn lines(cmds: &[NetCmd]) -> String {
        script(cmds)
    }

    #[test]
    fn require_vpn_plan_allows_local_and_rejects_plain_dns() {
        let plan = setup_plan(&NetSpec::default()).expect("name");
        let nft = &plan.nft_document;
        assert!(nft.contains("oifname \"lo\""));
        assert!(nft.contains("tailscale0"));
        assert!(nft.contains("100.64.0.0/10"));
        assert!(nft.contains("127.0.0.0/8"));
        assert!(nft.contains("::1"));
        assert!(nft.contains("0x4c49"));
        assert!(nft.contains("tcp dport 8790"));
        assert!(nft.contains("tcp dport 8791"));
        assert!(nft.contains("udp dport 53 drop"));
        assert!(nft.contains("tcp dport 53 drop"));
        assert!(nft.contains("tcp dport 853 drop"));
        assert!(!nft.to_ascii_lowercase().contains("pacman"));
        assert!(!nft.contains("stash"));
        assert!(!nft.contains("pkexec"));
        assert_eq!(plan.fwmark, 0x4c49);
        assert_eq!(plan.tun_addr, "10.7.0.2/24");
        assert_eq!(plan.tun_mtu, 1280);
        assert_eq!(plan.rule, "not fwmark 0x4c49 lookup 51820");
        assert_eq!(plan.default_route, "default dev lockin0 table 51820");
        assert!(plan.install_policy_route);
        let applied = lines(&plan.apply);
        assert!(applied.contains("ip link set dev lockin0 mtu 1280 up"));
        assert!(applied.contains("ip addr replace 10.7.0.2/24 dev lockin0"));
        assert!(applied.contains("ip route replace default dev lockin0 table 51820"));
        assert!(applied.contains("ip rule add not fwmark 0x4c49 lookup 51820 priority 100"));
        assert!(applied.contains("nft -f -"));
        assert!(applied.contains("resolvectl dns lockin0 10.7.0.1"));
        assert!(applied.contains("resolvectl domain lockin0 ~."));
        assert!(commands_stay_scoped(&applied));
        assert!(commands_stay_scoped(&lines(&plan.teardown)));
    }

    #[test]
    fn without_require_vpn_the_plan_does_not_install_the_route_or_drop_dns() {
        let spec = NetSpec {
            tun_name: "lockin0".to_owned(),
            require_vpn: false,
        };
        let plan = setup_plan(&spec).expect("name");
        assert!(!plan.install_policy_route);
        assert_eq!(plan.rule, "not fwmark 0x4c49 lookup 51820");
        assert!(!lines(&plan.apply).contains("lookup 51820"));
        assert!(!plan.nft_document.contains("dport 53"));
        assert!(!plan.nft_document.contains("dport 853"));
        assert!(plan.nft_document.contains("oifname \"lo\""));
        assert!(plan.nft_document.contains("100.64.0.0/10"));
    }

    #[test]
    fn teardown_is_the_inverse_of_apply() {
        for require_vpn in [true, false] {
            let plan = setup_plan(&NetSpec {
                tun_name: "lockin0".to_owned(),
                require_vpn,
            })
            .expect("name");
            assert_eq!(plan.teardown.len(), plan.apply.len());
            for (up, down) in plan.apply.iter().zip(plan.teardown.iter().rev()) {
                assert_eq!(down, &up.inverse());
            }
        }
    }
}
