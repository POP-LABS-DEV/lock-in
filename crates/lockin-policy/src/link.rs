//! Where an opened link goes when Lock-In is the default browser.
//!
//! Links are always intercepted and checked against flows. A fixed [`LinkOpen`]
//! opens that browser when a flow allows it, unless private browsing is Ask.
//! Ask shows the link screen, and so does any other browser choice.
//! The link string is carried through and not parsed.
//!
//! [`private_tab_choice`] is the private-tab input. This module does not build an extra.

use std::collections::BTreeSet;

use lockin_proto::builtin::v1::{LinkBrowserChoice, LinkOpen, LinkPrivateChoice, WebConfig};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{Flow, SelectMode};
use lockin_proto::sync::v1::PolicyBundle;

const APPS: &str = "lockin.builtin.apps";
const APP: &str = "app";

/// What the enforcer does with one opened link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkAction {
    /// Trampoline is off. The link is not intercepted.
    Pass,
    /// Open this browser. The flow allows it.
    Open { url: String, browser_app_id: String },
    /// Show the link screen.
    ///
    /// `allowed` is the app ids an allowlist flow named, minus apps a flow blocks.
    /// Empty means no flow named a set. The screen still shows.
    Picker { url: String, allowed: Vec<String> },
}

/// Handoff for one link, plus the private-tab choice stored for another agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkHandoff {
    pub action: LinkAction,
    /// `LinkOpen.private_browsing`. [`private_tab_choice`] returns this.
    pub private_browsing: LinkPrivateChoice,
}

struct Allow {
    named: Option<BTreeSet<String>>,
    blocked: BTreeSet<String>,
}

/// Decides the handoff from the bundle's flows and the web config.
///
/// `web` is the decoded `lockin.builtin.web` config. The bytes stay on the
/// extension, so the caller decodes them. `None` means no web config (pass through).
#[must_use]
pub fn handoff(bundle: &PolicyBundle, web: Option<&WebConfig>, url: &str) -> LinkHandoff {
    let private_browsing = stored_private(web);
    let Some(config) = web else {
        return pass(private_browsing);
    };
    let allow = allow_from(&bundle.flows);
    if let Some(row) = config.link_open.as_ref()
        && row.browser() == LinkBrowserChoice::Fixed
        && permits(&allow, row.browser_app_id.as_str())
        && row.private_browsing() != LinkPrivateChoice::Ask
    {
        return LinkHandoff {
            action: LinkAction::Open {
                url: url.to_owned(),
                browser_app_id: row.browser_app_id.clone(),
            },
            private_browsing,
        };
    }
    LinkHandoff {
        action: LinkAction::Picker {
            url: url.to_owned(),
            allowed: allowed_ids(&allow),
        },
        private_browsing,
    }
}

/// `LinkOpen.private_browsing` for this handoff.
///
/// `private_tab` in `private_tab.rs` takes `asked_for_private`. `On` is true.
/// `Off` and `Unspecified` are false. `Ask` is the link screen's switch, not
/// this function. This does not call `private_tab` and does not build an extra.
#[must_use]
pub const fn private_tab_choice(handoff: &LinkHandoff) -> LinkPrivateChoice {
    handoff.private_browsing
}

fn pass(private_browsing: LinkPrivateChoice) -> LinkHandoff {
    LinkHandoff {
        action: LinkAction::Pass,
        private_browsing,
    }
}

fn stored_private(web: Option<&WebConfig>) -> LinkPrivateChoice {
    web.and_then(|config| config.link_open.as_ref())
        .map_or(LinkPrivateChoice::Unspecified, LinkOpen::private_browsing)
}

fn allow_from(flows: &[Flow]) -> Allow {
    let mut named: Option<BTreeSet<String>> = None;
    let mut blocked = BTreeSet::new();
    for flow in flows.iter().filter(|flow| flow.enabled) {
        let selected = app_keys(&flow.selects);
        let excepted = app_keys(&flow.exceptions);
        match flow.select_mode() {
            SelectMode::AllExceptListed => {
                // A host allowlist has no app keys. It does not name a browser.
                if selected.is_empty() && excepted.is_empty() {
                    continue;
                }
                let mut keys = selected;
                keys.extend(excepted);
                named = Some(merge_named(named.take(), keys));
            }
            SelectMode::Listed | SelectMode::Unspecified => {
                for key in selected {
                    if !excepted.contains(&key) {
                        blocked.insert(key);
                    }
                }
            }
        }
    }
    if let Some(keys) = named.as_mut() {
        keys.retain(|key| !blocked.contains(key));
    }
    Allow { named, blocked }
}

fn merge_named(existing: Option<BTreeSet<String>>, keys: BTreeSet<String>) -> BTreeSet<String> {
    match existing {
        Some(current) => current.union(&keys).cloned().collect(),
        None => keys,
    }
}

fn app_keys(selectors: &[SelectorRef]) -> BTreeSet<String> {
    selectors
        .iter()
        .filter(|selector| {
            selector.extension_id == APPS && selector.kind == APP && !selector.key.is_empty()
        })
        .map(|selector| selector.key.clone())
        .collect()
}

fn permits(allow: &Allow, app_id: &str) -> bool {
    if app_id.is_empty() || allow.blocked.contains(app_id) {
        return false;
    }
    allow
        .named
        .as_ref()
        .is_none_or(|keys| keys.contains(app_id))
}

fn allowed_ids(allow: &Allow) -> Vec<String> {
    let Some(keys) = allow.named.as_ref() else {
        return Vec::new();
    };
    keys.iter().cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::{APP, APPS, LinkAction, LinkHandoff, handoff, private_tab_choice};

    use lockin_proto::builtin::v1::{LinkBrowserChoice, LinkOpen, LinkPrivateChoice, WebConfig};
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{Flow, SelectMode};
    use lockin_proto::sync::v1::PolicyBundle;

    const URL: &str = "https://example.com/a";
    const FIREFOX: &str = "org.mozilla.firefox";
    const CHROME: &str = "com.android.chrome";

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
                    kind: APP.into(),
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

    fn pass() -> LinkHandoff {
        LinkHandoff {
            action: LinkAction::Pass,
            private_browsing: LinkPrivateChoice::Unspecified,
        }
    }

    #[test]
    fn missing_config_passes_through() {
        let flows = bundle(vec![allow_flow(&[FIREFOX])]);
        assert_eq!(handoff(&flows, None, URL), pass());
    }

    #[test]
    fn fixed_allowed_browser_is_named() {
        let flows = bundle(vec![allow_flow(&[FIREFOX, CHROME])]);
        let fixed = web(LinkBrowserChoice::Fixed, FIREFOX);
        assert_eq!(
            handoff(&flows, Some(&fixed), URL),
            LinkHandoff {
                action: LinkAction::Open {
                    url: URL.into(),
                    browser_app_id: FIREFOX.into(),
                },
                private_browsing: LinkPrivateChoice::Unspecified,
            }
        );
    }

    #[test]
    fn ask_names_the_picker() {
        let flows = bundle(vec![allow_flow(&[FIREFOX])]);
        let ask = web(LinkBrowserChoice::Ask, "");
        assert_eq!(
            handoff(&flows, Some(&ask), URL),
            LinkHandoff {
                action: LinkAction::Picker {
                    url: URL.into(),
                    allowed: vec![FIREFOX.into()],
                },
                private_browsing: LinkPrivateChoice::Unspecified,
            }
        );
    }

    #[test]
    fn browser_the_flow_does_not_allow_is_not_chosen() {
        let flows = bundle(vec![allow_flow(&[FIREFOX])]);
        let fixed = web(LinkBrowserChoice::Fixed, CHROME);
        let decision = handoff(&flows, Some(&fixed), URL);
        assert_eq!(
            decision,
            LinkHandoff {
                action: LinkAction::Picker {
                    url: URL.into(),
                    allowed: vec![FIREFOX.into()],
                },
                private_browsing: LinkPrivateChoice::Unspecified,
            }
        );
        assert_ne!(
            decision.action,
            LinkAction::Open {
                url: URL.into(),
                browser_app_id: CHROME.into(),
            }
        );
    }

    #[test]
    fn private_choice_is_stored_and_not_applied() {
        let mut config = web(LinkBrowserChoice::Fixed, FIREFOX);
        let open = config.link_open.as_mut().expect("link open");
        open.private_browsing = i32::from(LinkPrivateChoice::On);
        let decision = handoff(&bundle(vec![allow_flow(&[FIREFOX])]), Some(&config), URL);
        assert_eq!(private_tab_choice(&decision), LinkPrivateChoice::On);
        assert_eq!(
            decision.action,
            LinkAction::Open {
                url: URL.into(),
                browser_app_id: FIREFOX.into(),
            }
        );
    }

    #[test]
    fn ask_private_on_a_fixed_browser_shows_the_picker() {
        let mut config = web(LinkBrowserChoice::Fixed, FIREFOX);
        let open = config.link_open.as_mut().expect("link open");
        open.private_browsing = i32::from(LinkPrivateChoice::Ask);
        assert_eq!(
            handoff(&bundle(vec![allow_flow(&[FIREFOX])]), Some(&config), URL),
            LinkHandoff {
                action: LinkAction::Picker {
                    url: URL.into(),
                    allowed: vec![FIREFOX.into()],
                },
                private_browsing: LinkPrivateChoice::Ask,
            }
        );
    }
}
