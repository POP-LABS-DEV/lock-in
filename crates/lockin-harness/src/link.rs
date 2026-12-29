//! Host case for `link-trampoline`. No device.
//!
//! `just harness check` prints this once [`link_failed`] is called from `cmd_check`.
//! The module is not wired in. Registration is `mod link;` in `lib.rs`.

use lockin_policy::{LinkAction, LinkHandoff, handoff};
use lockin_proto::builtin::v1::{LinkBrowserChoice, LinkOpen, LinkPrivateChoice, WebConfig};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{Flow, SelectMode};
use lockin_proto::sync::v1::PolicyBundle;

const URL: &str = "https://example.com/a";
const FIREFOX: &str = "org.mozilla.firefox";
const CHROME: &str = "com.android.chrome";
const APPS: &str = "lockin.builtin.apps";

const HOST_ID: &str = "link-trampoline";

struct Row {
    ok: bool,
    detail: String,
}

/// True when `id` is the link host case. It does not need a device scenario.
///
/// `lint.rs` is the caller. This file does not edit it.
#[allow(dead_code, reason = "lint.rs checks this once mod link is registered")]
#[must_use]
pub(crate) fn is_host_id(id: &str) -> bool {
    id == HOST_ID
}

/// Prints the link host case. True when a handoff is wrong.
///
/// `cmd_check` is the caller. This file does not edit it.
#[allow(dead_code, reason = "cmd_check calls this once mod link is registered")]
#[must_use]
pub(crate) fn link_failed() -> bool {
    let row = run();
    println!("link");
    let state = if row.ok { "ok" } else { "mismatch" };
    println!("  {HOST_ID:<16} {state}");
    if !row.ok {
        for line in row.detail.lines() {
            println!("    {line}");
        }
    }
    !row.ok
}

fn run() -> Row {
    let mut misses = Vec::new();
    let flows = bundle(vec![allow_flow(&[FIREFOX])]);
    let both = bundle(vec![allow_flow(&[FIREFOX, CHROME])]);
    expect(
        &mut misses,
        "fixed",
        &handoff(&flows, Some(&web(LinkBrowserChoice::Fixed, FIREFOX)), URL),
        &LinkHandoff {
            action: LinkAction::Open {
                url: URL.into(),
                browser_app_id: FIREFOX.into(),
            },
            private_browsing: LinkPrivateChoice::Unspecified,
        },
    );
    expect(
        &mut misses,
        "missing config",
        &handoff(&flows, None, URL),
        &pass(),
    );
    expect(
        &mut misses,
        "fixed",
        &handoff(&both, Some(&web(LinkBrowserChoice::Fixed, FIREFOX)), URL),
        &LinkHandoff {
            action: LinkAction::Open {
                url: URL.into(),
                browser_app_id: FIREFOX.into(),
            },
            private_browsing: LinkPrivateChoice::Unspecified,
        },
    );
    expect(
        &mut misses,
        "ask",
        &handoff(&flows, Some(&web(LinkBrowserChoice::Ask, "")), URL),
        &LinkHandoff {
            action: LinkAction::Picker {
                url: URL.into(),
                allowed: vec![FIREFOX.into()],
            },
            private_browsing: LinkPrivateChoice::Unspecified,
        },
    );
    let denied = handoff(&flows, Some(&web(LinkBrowserChoice::Fixed, CHROME)), URL);
    expect(
        &mut misses,
        "denied",
        &denied,
        &LinkHandoff {
            action: LinkAction::Picker {
                url: URL.into(),
                allowed: vec![FIREFOX.into()],
            },
            private_browsing: LinkPrivateChoice::Unspecified,
        },
    );
    if denied.action
        == (LinkAction::Open {
            url: URL.into(),
            browser_app_id: CHROME.into(),
        })
    {
        misses.push("denied: chose chrome".to_owned());
    }
    Row {
        ok: misses.is_empty(),
        detail: misses.join("\n"),
    }
}

fn expect(misses: &mut Vec<String>, label: &str, got: &LinkHandoff, want: &LinkHandoff) {
    if got == want {
        return;
    }
    misses.push(format!("{label}: {got:?}, expected {want:?}"));
}

fn pass() -> LinkHandoff {
    LinkHandoff {
        action: LinkAction::Pass,
        private_browsing: LinkPrivateChoice::Unspecified,
    }
}

fn web(choice: LinkBrowserChoice, app_id: &str) -> WebConfig {
    WebConfig {
        link_open: Some(LinkOpen {
            browser: i32::from(choice),
            browser_app_id: app_id.to_owned(),
            ..LinkOpen::default()
        }),
        ..WebConfig::default()
    }
}

fn allow_flow(ids: &[&str]) -> Flow {
    Flow {
        id: "browsers".into(),
        enabled: true,
        select_mode: i32::from(SelectMode::AllExceptListed),
        selects: ids
            .iter()
            .map(|id| SelectorRef {
                extension_id: APPS.into(),
                kind: "app".into(),
                key: (*id).into(),
                ..SelectorRef::default()
            })
            .collect(),
        ..Flow::default()
    }
}

fn bundle(flows: Vec<Flow>) -> PolicyBundle {
    PolicyBundle {
        flows,
        ..PolicyBundle::default()
    }
}
