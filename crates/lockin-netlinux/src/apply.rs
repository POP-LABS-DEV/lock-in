//! Runs a [`SetupPlan`](crate::netlink::SetupPlan).
//!
//! [`CarrierNet::apply`] does nothing when the carrier flag is off.
//! [`HostCommands`] is the process runner. Tests pass their own [`CommandRun`]
//! and do not construct [`HostCommands`].

use std::io::{self, Write};
use std::process::{Command, Stdio};

use crate::daemon::NetCarrier;
use crate::netlink::{NetCmd, SetupPlan};

/// Something that can execute one planned command.
pub trait CommandRun {
    /// False when `resolvectl` is not on `PATH`. The apply path then skips DNS.
    fn resolvectl_available(&self) -> bool;

    /// # Errors
    ///
    /// The command could not be started or it exited non-zero.
    fn run(&mut self, cmd: &NetCmd) -> io::Result<()>;
}

/// Noted when DNS setup was skipped because systemd-resolved is absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ApplyNote {
    pub skipped_resolvectl: bool,
}

/// A command failed. Partial `ip` and `nft` steps are already undone.
#[derive(Debug)]
pub struct ApplyError {
    pub command: String,
    pub detail: String,
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.command, self.detail)
    }
}

impl std::error::Error for ApplyError {}

/// Holds the runner for one carrier lifetime.
#[derive(Debug)]
pub struct CarrierNet<R> {
    runner: R,
    note: ApplyNote,
}

impl<R: CommandRun> CarrierNet<R> {
    #[must_use]
    pub fn new(runner: R) -> Self {
        Self {
            runner,
            note: ApplyNote::default(),
        }
    }

    #[must_use]
    pub fn note(&self) -> ApplyNote {
        self.note
    }

    #[must_use]
    pub fn runner(&self) -> &R {
        &self.runner
    }

    /// Installs `plan` when `flag` is on.
    ///
    /// Returns `false` without calling the runner when the flag is off.
    /// A missing `resolvectl` is recorded on [`Self::note`] and is not a failure.
    ///
    /// # Errors
    ///
    /// An `ip` or `nft` command failed. Steps that did run are undone first.
    pub fn apply(&mut self, flag: NetCarrier, plan: &SetupPlan) -> Result<bool, ApplyError> {
        if !flag.enabled {
            return Ok(false);
        }
        self.note = install(&mut self.runner, plan)?;
        Ok(true)
    }

    /// Removes the table, the policy rule, and the DNS override.
    ///
    /// Keeps going after one step fails so a missing rule does not leave the
    /// table behind. `resolvectl` errors are ignored when the binary is absent.
    ///
    /// # Errors
    ///
    /// The first `ip` or `nft` step that failed, after the rest were attempted.
    pub fn teardown(&mut self, plan: &SetupPlan) -> Result<(), ApplyError> {
        remove(&mut self.runner, plan)
    }
}

fn install<R: CommandRun>(runner: &mut R, plan: &SetupPlan) -> Result<ApplyNote, ApplyError> {
    let mut note = ApplyNote::default();
    let resolved = runner.resolvectl_available();
    let mut applied = Vec::new();
    for cmd in &plan.apply {
        if cmd.is_resolvectl() && !resolved {
            note.skipped_resolvectl = true;
            continue;
        }
        match runner.run(cmd) {
            Ok(()) => applied.push(cmd.clone()),
            Err(_) if cmd.is_resolvectl() => note.skipped_resolvectl = true,
            Err(err) => {
                let undo: Vec<NetCmd> = applied.iter().rev().map(NetCmd::inverse).collect();
                for back in &undo {
                    if back.is_resolvectl() && !resolved {
                        continue;
                    }
                    let _ = runner.run(back);
                }
                return Err(ApplyError {
                    command: cmd.line(),
                    detail: err.to_string(),
                });
            }
        }
    }
    Ok(note)
}

fn remove<R: CommandRun>(runner: &mut R, plan: &SetupPlan) -> Result<(), ApplyError> {
    let resolved = runner.resolvectl_available();
    let mut first = None;
    for cmd in &plan.teardown {
        if cmd.is_resolvectl() && !resolved {
            continue;
        }
        if let Err(err) = runner.run(cmd) {
            if cmd.is_resolvectl() {
                continue;
            }
            if first.is_none() {
                first = Some(ApplyError {
                    command: cmd.line(),
                    detail: err.to_string(),
                });
            }
        }
    }
    match first {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/// Runs `ip`, `nft`, and `resolvectl` in this process.
///
/// Construct this from `lockind` only. Unit tests use a recording runner.
#[derive(Debug, Default)]
pub struct HostCommands;

impl CommandRun for HostCommands {
    fn resolvectl_available(&self) -> bool {
        let Some(path) = std::env::var_os("PATH") else {
            return false;
        };
        std::env::split_paths(&path).any(|dir| dir.join("resolvectl").is_file())
    }

    fn run(&mut self, cmd: &NetCmd) -> io::Result<()> {
        let argv = cmd.argv();
        let mut command = Command::new(argv.program);
        command.args(&argv.args);
        if argv.stdin.is_some() {
            command.stdin(Stdio::piped());
        }
        let mut child = command.spawn()?;
        if let Some(text) = &argv.stdin {
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| io::Error::other("command stdin was not piped"))?;
            stdin.write_all(text.as_bytes())?;
        }
        let status = child.wait()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "{} exited {status}",
                argv.program
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::NetSpec;

    struct Rec {
        resolved: bool,
        log: Vec<String>,
    }

    impl CommandRun for Rec {
        fn resolvectl_available(&self) -> bool {
            self.resolved
        }

        fn run(&mut self, cmd: &NetCmd) -> io::Result<()> {
            self.log.push(cmd.line());
            Ok(())
        }
    }

    struct Boom;

    impl CommandRun for Boom {
        fn resolvectl_available(&self) -> bool {
            panic!("flag off asked about resolvectl");
        }

        fn run(&mut self, _cmd: &NetCmd) -> io::Result<()> {
            panic!("flag off ran a command");
        }
    }

    #[test]
    fn flag_off_does_not_call_the_runner() {
        let plan = crate::netlink::setup_plan(&NetSpec::default()).expect("plan");
        let mut net = CarrierNet::new(Boom);
        let installed = net.apply(NetCarrier::default(), &plan).expect("off");
        assert!(!installed);
        assert!(!net.note().skipped_resolvectl);
    }

    #[test]
    fn missing_resolvectl_is_recorded_and_the_rest_still_runs() {
        let plan = crate::netlink::setup_plan(&NetSpec::default()).expect("plan");
        let mut net = CarrierNet::new(Rec {
            resolved: false,
            log: Vec::new(),
        });
        assert!(net.apply(NetCarrier { enabled: true }, &plan).expect("on"));
        assert!(net.note().skipped_resolvectl);
        let log = &net.runner().log;
        assert!(log.iter().any(|line| line.starts_with("ip ")));
        assert!(log.iter().any(|line| line.starts_with("nft ")));
        assert!(log.iter().all(|line| !line.starts_with("resolvectl ")));
        net.teardown(&plan).expect("undo");
        assert!(
            net.runner()
                .log
                .iter()
                .any(|line| line.contains("delete table inet lockin_net"))
        );
        assert!(
            net.runner()
                .log
                .iter()
                .all(|line| !line.starts_with("resolvectl "))
        );
    }

    #[test]
    fn a_failed_nft_undoes_the_address_it_already_added() {
        struct FailNft {
            log: Vec<String>,
        }
        impl CommandRun for FailNft {
            fn resolvectl_available(&self) -> bool {
                false
            }
            fn run(&mut self, cmd: &NetCmd) -> io::Result<()> {
                self.log.push(cmd.line());
                if cmd.is_nft() && matches!(cmd, NetCmd::NftInstall { .. }) {
                    return Err(io::Error::other("nft refused"));
                }
                Ok(())
            }
        }
        let plan = crate::netlink::setup_plan(&NetSpec {
            tun_name: "lockin0".to_owned(),
            require_vpn: false,
        })
        .expect("plan");
        let mut net = CarrierNet::new(FailNft { log: Vec::new() });
        let err = net
            .apply(NetCarrier { enabled: true }, &plan)
            .expect_err("nft");
        assert!(err.command.starts_with("nft "));
        let log = &net.runner().log;
        assert!(log.iter().any(|line| line.contains("addr replace")));
        assert!(log.iter().any(|line| line.contains("addr del")));
    }
}
