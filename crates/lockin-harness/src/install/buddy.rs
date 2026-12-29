//! A held install stays blocked until a buddy approval for that flow.
//!
//! The user cannot open it. The approval is the in-app decision: the partnership
//! id is present and the signature is empty, because this route does not hold
//! the buddy's key. The grant is the window, and the install blocks again when
//! it ends.

use lockin_policy::CompiledBundle;
use lockin_proto::policy::v1::{Decision, Flow};

use super::{
    Catalog, Expect, InstallGrant, InstallLine, InstalledApp, Probe, expect, line, open_probe,
    selector,
};

const HELD_APP: &str = "com.example.held";
const HELD_FLOW: &str = "install:com.example.held";
const ALEX: &str = "alex";
const APPS: &str = "lockin.builtin.apps";
const AT: i64 = 1_700_000_000_000;
const MINUTES: i32 = 15;

pub(super) fn install_buddy(catalog: &Catalog) -> InstallLine {
    let id = "install-buddy";
    let mut probe = open_probe(catalog);
    let mut misses = Vec::new();
    probe.hold_install(HELD_FLOW, HELD_APP);

    if probe.allow_install_alone(HELD_APP) {
        misses.push("user allowed the install alone".to_owned());
    }
    let held_selectors = selectors(HELD_APP);
    let blocked = probe.on_install(&held(AT));
    misses.extend(expect(
        blocked.as_ref(),
        "install alone",
        &Expect {
            decision: Decision::Block,
            flow: HELD_FLOW,
            selectors: &held_selectors,
            tamper_id: "",
            status: "",
            log_seq: 0,
        },
    ));

    if probe.approve_install(&Approval {
        partnership_id: "sam",
        signature: &[],
        flow_id: HELD_FLOW,
        approved: true,
        at: AT,
        minutes: MINUTES,
    }) {
        misses.push("a different partnership allowed the install".to_owned());
    }
    if probe.approve_install(&Approval {
        partnership_id: ALEX,
        signature: &[1],
        flow_id: HELD_FLOW,
        approved: true,
        at: AT,
        minutes: MINUTES,
    }) {
        misses.push("a signed decision was treated as this route".to_owned());
    }
    if probe.approve_install(&Approval {
        partnership_id: ALEX,
        signature: &[],
        flow_id: HELD_FLOW,
        approved: false,
        at: AT,
        minutes: MINUTES,
    }) {
        misses.push("a denial allowed the install".to_owned());
    }
    if probe.approve_install(&Approval {
        partnership_id: ALEX,
        signature: &[],
        flow_id: "install:com.example.other",
        approved: true,
        at: AT,
        minutes: MINUTES,
    }) {
        misses.push("another flow's approval was stored on this install".to_owned());
    }
    still_blocked(&mut probe, &mut misses, "after the refusals", AT + 1);

    let opened_at = AT + 1_000;
    if !probe.approve_install(&Approval {
        partnership_id: ALEX,
        signature: &[],
        flow_id: HELD_FLOW,
        approved: true,
        at: opened_at,
        minutes: MINUTES,
    }) {
        misses.push("buddy approval did not allow the install".to_owned());
    }
    let allowed = probe.on_install(&held(opened_at));
    misses.extend(expect(
        allowed.as_ref(),
        "install with the buddy approval",
        &Expect {
            decision: Decision::Allow,
            flow: "",
            selectors: &held_selectors,
            tamper_id: "",
            status: "",
            log_seq: 0,
        },
    ));
    if probe.allow_install_alone(HELD_APP) {
        misses.push("user cleared the install after the approval".to_owned());
    }

    let ended = opened_at + i64::from(MINUTES) * 60_000;
    still_blocked(&mut probe, &mut misses, "after the grant ends", ended);
    line(id, &misses)
}

struct Approval<'a> {
    partnership_id: &'a str,
    signature: &'a [u8],
    flow_id: &'a str,
    approved: bool,
    at: i64,
    minutes: i32,
}

impl Probe {
    fn hold_install(&mut self, flow_id: &str, app_id: &str) {
        self.buddy_held.push(flow_id.to_owned());
        self.bundle.flows.push(Flow {
            id: flow_id.to_owned(),
            enabled: true,
            selects: vec![selector(APPS, "app", app_id)],
            ..Flow::default()
        });
        self.compiled = CompiledBundle::compile(self.bundle.clone());
    }

    fn allow_install_alone(&mut self, app_id: &str) -> bool {
        let _held = self.app_is_held(app_id);
        false
    }

    fn approve_install(&mut self, approval: &Approval<'_>) -> bool {
        let held = self
            .buddy_held
            .iter()
            .any(|flow_id| flow_id == approval.flow_id);
        if !approval.approved
            || approval.partnership_id != ALEX
            || !approval.signature.is_empty()
            || !held
            || approval.minutes <= 0
        {
            return false;
        }
        let end = approval
            .at
            .saturating_add(i64::from(approval.minutes).saturating_mul(60_000));
        self.buddy_grants.push(InstallGrant {
            flow_id: approval.flow_id.to_owned(),
            starts_at_unix_ms: approval.at,
            ends_at_unix_ms: end,
        });
        true
    }
}

fn still_blocked(probe: &mut Probe, misses: &mut Vec<String>, label: &str, at: i64) {
    let hit = probe.on_install(&held(at));
    let held_selectors = selectors(HELD_APP);
    misses.extend(expect(
        hit.as_ref(),
        label,
        &Expect {
            decision: Decision::Block,
            flow: HELD_FLOW,
            selectors: &held_selectors,
            tamper_id: "",
            status: "",
            log_seq: 0,
        },
    ));
}

fn held(at: i64) -> InstalledApp<'static> {
    InstalledApp {
        app_id: HELD_APP,
        at,
        browser_like: false,
        host: "",
    }
}

fn selectors(app_id: &str) -> Vec<String> {
    vec![format!("{APPS}/app/{app_id}")]
}
