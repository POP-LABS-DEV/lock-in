//! On-device browser installs, and a user tightening or loosening an install flow.
//!
//! An app the catalog does not know is gated when the on-device traits call it
//! browser-like: blocked on the missing extension until `BrowserWelcome`, then
//! allowed. A tighter install flow applies with no grant. A looser one is refused
//! while `user_label_needs_buddy` is set, unless a live `FlowGrant` names that flow.

use lockin_policy::CompiledBundle;
use lockin_proto::commitment::v1::{FlowGrant, Grant, GrantScope, grant_scope};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{Decision, Flow, ResponseStep, response_step};
use lockin_proto::sync::v1::PolicyBundle;

use super::cases::FIREFOX;
use super::{Catalog, Expect, InstallLine, InstalledApp, Probe, expect, line, open_probe, shown};

const STEALTH: &str = "com.example.stealth";
const WEBAPK: &str = "org.chromium.webapk.a";
const AT: i64 = 1_700_000_000_000;
const APPS: &str = "lockin.builtin.apps";
const WEB: &str = "lockin.builtin.web";
const MISSING_GRANT: &str = "MISSING_GRANT";
const FIREFOX_FLOW: &str = "firefox-app";
const NOTREDDIT_FLOW: &str = "install-notreddit";

pub(super) fn install_on_device(catalog: &Catalog) -> InstallLine {
    let id = "install-on-device";
    let mut probe = open_probe(catalog);
    let mut misses = Vec::new();
    let first = probe.on_install(&browser(STEALTH, AT));
    let missing = selectors(STEALTH, "", true);
    let first_tamper = tamper_id(STEALTH, AT);
    misses.extend(expect(
        first.as_ref(),
        "stealth install",
        &Expect {
            decision: Decision::Block,
            flow: "browser-extension",
            selectors: &missing,
            tamper_id: &first_tamper,
            status: "BROWSER_STATUS_UNREGISTERED",
            log_seq: 1,
        },
    ));
    let second = probe.on_install(&browser(STEALTH, AT + 100));
    let second_tamper = tamper_id(STEALTH, AT + 100);
    misses.extend(expect(
        second.as_ref(),
        "stealth install again",
        &Expect {
            decision: Decision::Block,
            flow: "browser-extension",
            selectors: &missing,
            tamper_id: &second_tamper,
            status: "BROWSER_STATUS_UNREGISTERED",
            log_seq: 2,
        },
    ));
    let welcomed = probe.on_hello(STEALTH, "1", AT + 200);
    let app_only = selectors(STEALTH, "", false);
    misses.extend(expect(
        welcomed.as_ref(),
        "stealth welcome",
        &Expect {
            decision: Decision::Allow,
            flow: "",
            selectors: &app_only,
            tamper_id: "",
            status: "BROWSER_STATUS_CONNECTED",
            log_seq: 0,
        },
    ));
    let after = probe.on_install(&browser(STEALTH, AT + 300));
    misses.extend(expect(
        after.as_ref(),
        "stealth install after welcome",
        &Expect {
            decision: Decision::Allow,
            flow: "",
            selectors: &app_only,
            tamper_id: "",
            status: "BROWSER_STATUS_CONNECTED",
            log_seq: 0,
        },
    ));
    line(id, &misses)
}

pub(super) fn install_user_tighten(catalog: &Catalog) -> InstallLine {
    let id = "install-user-tighten";
    let mut probe = open_probe(catalog);
    let mut misses = Vec::new();
    let before = probe.on_install(&site(WEBAPK, AT));
    let host_selectors = selectors(WEBAPK, "notreddit.com", false);
    misses.extend(expect(
        before.as_ref(),
        "site before tighten",
        &Expect {
            decision: Decision::Allow,
            flow: "",
            selectors: &host_selectors,
            tamper_id: "",
            status: "",
            log_seq: 0,
        },
    ));
    let tightened = probe.apply_install_rule(
        NOTREDDIT_FLOW,
        Some(block_app(NOTREDDIT_FLOW, WEBAPK)),
        None,
        AT,
    );
    want_rule(&mut misses, "tighten", &tightened, true, "");
    let after = probe.on_install(&site(WEBAPK, AT + 50));
    misses.extend(expect(
        after.as_ref(),
        "site after tighten",
        &Expect {
            decision: Decision::Block,
            flow: NOTREDDIT_FLOW,
            selectors: &host_selectors,
            tamper_id: "",
            status: "",
            log_seq: 0,
        },
    ));
    line(id, &misses)
}

pub(super) fn install_user_loosen(catalog: &Catalog) -> InstallLine {
    let id = "install-user-loosen";
    let mut probe = open_probe(catalog);
    let mut misses = Vec::new();
    if connected_firefox(&mut probe, &mut misses, "held").is_none() {
        return line(id, &misses);
    }
    let bare = probe.apply_install_rule(FIREFOX_FLOW, None, None, AT + 200);
    want_rule(
        &mut misses,
        "loosen with no grant",
        &bare,
        false,
        MISSING_GRANT,
    );
    still_blocked(&mut probe, &mut misses, "after no grant", AT + 300);
    let other = flow_grant("browser-extension", AT + 300);
    let wrong = probe.apply_install_rule(FIREFOX_FLOW, None, Some(&other), AT + 300);
    want_rule(
        &mut misses,
        "loosen with another flow's grant",
        &wrong,
        false,
        MISSING_GRANT,
    );
    still_blocked(&mut probe, &mut misses, "after wrong grant", AT + 400);

    let mut open = open_probe(catalog);
    open.user_label_needs_buddy = false;
    if connected_firefox(&mut open, &mut misses, "flag off").is_none() {
        return line(id, &misses);
    }
    let removed = open.apply_install_rule(FIREFOX_FLOW, None, None, AT + 200);
    want_rule(&mut misses, "loosen with the flag off", &removed, true, "");
    expect_open(
        &mut open,
        &mut misses,
        "firefox after the flag-off loosen",
        AT + 500,
    );

    let mut granted = open_probe(catalog);
    if connected_firefox(&mut granted, &mut misses, "granted").is_none() {
        return line(id, &misses);
    }
    let live = flow_grant(FIREFOX_FLOW, AT + 200);
    let allowed = granted.apply_install_rule(FIREFOX_FLOW, None, Some(&live), AT + 200);
    want_rule(&mut misses, "loosen with a grant", &allowed, true, "");
    expect_open(
        &mut granted,
        &mut misses,
        "firefox after the grant",
        AT + 500,
    );
    line(id, &misses)
}

impl Probe {
    fn apply_install_rule(
        &mut self,
        id: &str,
        flow: Option<Flow>,
        grant: Option<&Grant>,
        at: i64,
    ) -> RuleApply {
        let before = rule_rank(&self.bundle, id);
        let mut next = self.bundle.clone();
        write_rule(&mut next, id, flow);
        let after = rule_rank(&next, id);
        if after < before && self.user_label_needs_buddy && !grant_covers(grant, id, at) {
            return RuleApply {
                applied: false,
                reason: MISSING_GRANT,
            };
        }
        self.bundle = next;
        self.compiled = CompiledBundle::compile(self.bundle.clone());
        RuleApply {
            applied: true,
            reason: "",
        }
    }
}

struct RuleApply {
    applied: bool,
    reason: &'static str,
}

fn connected_firefox(probe: &mut Probe, misses: &mut Vec<String>, label: &str) -> Option<()> {
    let _installed = probe.on_install(&firefox(AT));
    let welcomed = probe.on_hello(FIREFOX, "1.2.3", AT + 100);
    let app_only = selectors(FIREFOX, "", false);
    let gaps = expect(
        welcomed.as_ref(),
        &format!("{label} welcome"),
        &Expect {
            decision: Decision::Block,
            flow: FIREFOX_FLOW,
            selectors: &app_only,
            tamper_id: "",
            status: "BROWSER_STATUS_CONNECTED",
            log_seq: 0,
        },
    );
    let failed = !gaps.is_empty();
    misses.extend(gaps);
    (!failed).then_some(())
}

fn still_blocked(probe: &mut Probe, misses: &mut Vec<String>, label: &str, at: i64) {
    let hit = probe.on_install(&firefox(at));
    let app_only = selectors(FIREFOX, "", false);
    misses.extend(expect(
        hit.as_ref(),
        label,
        &Expect {
            decision: Decision::Block,
            flow: FIREFOX_FLOW,
            selectors: &app_only,
            tamper_id: "",
            status: "BROWSER_STATUS_CONNECTED",
            log_seq: 0,
        },
    ));
}

fn expect_open(probe: &mut Probe, misses: &mut Vec<String>, label: &str, at: i64) {
    let hit = probe.on_install(&firefox(at));
    let app_only = selectors(FIREFOX, "", false);
    misses.extend(expect(
        hit.as_ref(),
        label,
        &Expect {
            decision: Decision::Allow,
            flow: "",
            selectors: &app_only,
            tamper_id: "",
            status: "BROWSER_STATUS_CONNECTED",
            log_seq: 0,
        },
    ));
}

fn want_rule(misses: &mut Vec<String>, label: &str, got: &RuleApply, applied: bool, reason: &str) {
    if got.applied == applied && got.reason == reason {
        return;
    }
    misses.push(format!(
        "{label}: applied {applied_now} reason {reason_now}, expected {applied} {wanted}",
        applied_now = got.applied,
        reason_now = shown(got.reason),
        wanted = shown(reason),
    ));
}

fn write_rule(bundle: &mut PolicyBundle, id: &str, incoming: Option<Flow>) {
    match (bundle.flows.iter().position(|flow| flow.id == id), incoming) {
        (Some(index), None) => {
            bundle.flows.remove(index);
        }
        (Some(index), Some(mut flow)) => {
            id.clone_into(&mut flow.id);
            bundle.flows[index] = flow;
        }
        (None, Some(mut flow)) => {
            id.clone_into(&mut flow.id);
            bundle.flows.push(flow);
        }
        (None, None) => {}
    }
}

fn rule_rank(bundle: &PolicyBundle, id: &str) -> u8 {
    let Some(flow) = bundle.flows.iter().find(|flow| flow.id == id) else {
        return 0;
    };
    if !flow.enabled {
        return 0;
    }
    let steps: &[ResponseStep] = flow
        .respond
        .as_ref()
        .map_or(&[], |ladder| ladder.steps.as_slice());
    if steps.is_empty() {
        return 3;
    }
    let Some(step) = steps
        .iter()
        .rev()
        .find(|step| step.from_attempt <= 1)
        .or_else(|| steps.first())
    else {
        return 3;
    };
    step_rank(step)
}

fn step_rank(step: &ResponseStep) -> u8 {
    use response_step::Action;
    match step.action.as_ref() {
        None => 0,
        Some(Action::Warn(_)) => 1,
        Some(
            Action::Reflect(_)
            | Action::WhyPrompt(_)
            | Action::Delay(_)
            | Action::DisplayFilter(_)
            | Action::Ping(_),
        ) => 2,
        Some(
            Action::Redirect(_)
            | Action::HideSurface(_)
            | Action::Block(_)
            | Action::StopMedia(_)
            | Action::Alarm(_),
        ) => 3,
    }
}

fn grant_covers(grant: Option<&Grant>, flow_id: &str, at: i64) -> bool {
    let Some(grant) = grant else {
        return false;
    };
    if at < grant.starts_at_unix_ms || at >= grant.ends_at_unix_ms {
        return false;
    }
    match grant.scope.as_ref().and_then(|scope| scope.kind.as_ref()) {
        Some(grant_scope::Kind::Flow(flow)) => flow.flow_id == flow_id,
        _ => false,
    }
}

fn flow_grant(flow_id: &str, at: i64) -> Grant {
    Grant {
        starts_at_unix_ms: at,
        ends_at_unix_ms: at.saturating_add(60_000),
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::Flow(FlowGrant {
                flow_id: flow_id.to_owned(),
            })),
        }),
        ..Grant::default()
    }
}

fn block_app(id: &str, app_id: &str) -> Flow {
    Flow {
        id: id.to_owned(),
        enabled: true,
        selects: vec![SelectorRef {
            extension_id: APPS.to_owned(),
            kind: "app".to_owned(),
            key: app_id.to_owned(),
            ..SelectorRef::default()
        }],
        ..Flow::default()
    }
}

fn browser(app_id: &'static str, at: i64) -> InstalledApp<'static> {
    InstalledApp {
        app_id,
        at,
        browser_like: true,
        host: "",
    }
}

fn site(app_id: &'static str, at: i64) -> InstalledApp<'static> {
    InstalledApp {
        app_id,
        at,
        browser_like: false,
        host: "https://notreddit.com/r/pics",
    }
}

fn firefox(at: i64) -> InstalledApp<'static> {
    InstalledApp {
        app_id: FIREFOX,
        at,
        browser_like: false,
        host: "",
    }
}

fn selectors(app_id: &str, host: &str, missing: bool) -> Vec<String> {
    let mut keys = vec![format!("{APPS}/app/{app_id}")];
    if !host.is_empty() {
        keys.push(format!("{WEB}/host/{host}"));
    }
    if missing {
        keys.push(format!("{APPS}/browser_extension/missing"));
    }
    keys
}

fn tamper_id(app_id: &str, at: i64) -> String {
    format!("browser-extension-missing:{app_id}:{at}")
}
