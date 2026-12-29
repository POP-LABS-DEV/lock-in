//! Linux daemon entry. The TUN stays closed unless `--net-carrier` is present.
//!
//! With the flag, this loads the state directory, opens `/dev/net/tun`, and
//! installs the planned address, policy route, nftables table, and per-link
//! DNS. SIGINT, SIGTERM, and a carrier error tear those down. Outbound
//! carrier sockets use [`lockin_netlinux::set_fwmark`] (`SO_MARK` 0x4c49).
//! Without the flag this process does not open the device and does not run
//! `nft`, `ip`, or `resolvectl`.

use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use lockin_netlinux::{
    CarrierConfig, CarrierExit, CarrierNet, HostCommands, SetupPlan, Tun, boot, run_carrier,
};

static STOP: AtomicBool = AtomicBool::new(false);

#[allow(unsafe_code)]
unsafe extern "C" fn on_stop(_signum: i32) {
    STOP.store(true, Ordering::SeqCst);
}

#[allow(unsafe_code)]
unsafe extern "C" {
    fn signal(signum: i32, handler: usize) -> usize;
    fn siginterrupt(signum: i32, flag: i32) -> i32;
}

const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;
const SIG_ERR: usize = usize::MAX;

#[allow(unsafe_code)]
fn arm_stop() -> bool {
    let handler = on_stop as *const () as usize;
    unsafe {
        if signal(SIGINT, handler) == SIG_ERR || signal(SIGTERM, handler) == SIG_ERR {
            return false;
        }
        // Clear SA_RESTART so a blocked tun.read() wakes with EINTR and runs StopNet::drop.
        siginterrupt(SIGINT, 1) == 0 && siginterrupt(SIGTERM, 1) == 0
    }
}

fn now_ms() -> i64 {
    let Ok(since) = SystemTime::now().duration_since(UNIX_EPOCH) else {
        return 0;
    };
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

/// Tears the table, rule, and DNS override down if `lockind` leaves early.
struct StopNet<'a> {
    net: &'a mut CarrierNet<HostCommands>,
    plan: &'a SetupPlan,
    armed: bool,
}

impl Drop for StopNet<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Err(err) = self.net.teardown(self.plan) {
            eprintln!("lockind: teardown {err}");
        }
    }
}

fn main() -> ExitCode {
    let config = CarrierConfig::from_args(std::env::args().skip(1));
    if !config.carrier.enabled {
        return ExitCode::SUCCESS;
    }
    if !arm_stop() {
        eprintln!("lockind: could not arm SIGINT and SIGTERM");
        return ExitCode::FAILURE;
    }
    let booted = match boot(true, config.state_dir.as_deref(), now_ms()) {
        Ok(Some(booted)) => booted,
        Ok(None) => return ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("lockind: {err}");
            return ExitCode::FAILURE;
        }
    };
    let tun = match Tun::open(&booted.plan.tun_name) {
        Ok(tun) => tun,
        Err(err) => {
            eprintln!("lockind: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut net = CarrierNet::new(HostCommands);
    match net.apply(config.carrier, &booted.plan) {
        Ok(true) => {}
        Ok(false) => return ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("lockind: {err}");
            return ExitCode::FAILURE;
        }
    }
    if net.note().skipped_resolvectl {
        eprintln!("lockind: systemd-resolved is absent, skipped resolvectl");
    }
    let mut session = booted.session;
    let mut guard = StopNet {
        net: &mut net,
        plan: &booted.plan,
        armed: true,
    };
    let result = run_carrier(
        config.carrier,
        tun,
        &mut session,
        0,
        "lockind",
        || STOP.load(Ordering::SeqCst),
        now_ms,
    );
    guard.armed = false;
    let tore_down = guard.net.teardown(guard.plan);
    if let Err(err) = &tore_down {
        eprintln!("lockind: teardown {err}");
    }
    match result {
        Ok(CarrierExit::Off | CarrierExit::Shutdown { .. }) if tore_down.is_ok() => {
            ExitCode::SUCCESS
        }
        Ok(CarrierExit::Off | CarrierExit::Shutdown { .. }) => ExitCode::FAILURE,
        Err(err) => {
            eprintln!("lockind: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use lockin_netlinux::NetCarrier;

    #[test]
    fn lockind_leaves_the_carrier_off_without_the_flag() {
        let args = ["lockind", "--something-else"];
        assert!(!NetCarrier::from_args(args.into_iter().skip(1)).enabled);
        assert!(NetCarrier::from_args(["lockind", "--net-carrier"].into_iter().skip(1)).enabled);
    }
}
