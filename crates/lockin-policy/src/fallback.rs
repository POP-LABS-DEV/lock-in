//! Extra full-VPN requirement for a browser that cannot load the extension.
//!
//! Screen watch already blocks that browser when the sensor is down. This applies
//! only when the active level sets `fallback_requires_full_vpn`. Left unset, a
//! dns-only or otherwise degraded network still leaves the browser open.

use lockin_proto::network::v1::{NetworkMode, NetworkPolicy};
use lockin_proto::policy::v1::{
    BlockAction, Decision, Event, Explanation, ResponseStep, Verdict, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

pub(crate) fn apply(bundle: &PolicyBundle, event: &Event, verdict: Verdict) -> Verdict {
    if verdict.decision() == Decision::Block || !requires_full_vpn(bundle) {
        return verdict;
    }
    if network_mode(bundle) == NetworkMode::FullVpn {
        return verdict;
    }
    let Some(hit) = super::foreground(event) else {
        return verdict;
    };
    if super::sensors::essential(bundle, hit) {
        return verdict;
    }
    let app = super::sensors::app_id(hit);
    if !super::sensor_targets::fallback_browser(bundle, app) {
        return verdict;
    }
    vpn_block()
}

fn requires_full_vpn(bundle: &PolicyBundle) -> bool {
    let Some(commitment) = bundle.commitment.as_ref() else {
        return false;
    };
    commitment
        .levels
        .iter()
        .find(|level| level.id == commitment.active_level_id)
        .and_then(|level| level.protections.as_ref())
        .and_then(|protections| protections.network.as_ref())
        .is_some_and(|network| network.fallback_requires_full_vpn)
}

fn network_mode(bundle: &PolicyBundle) -> NetworkMode {
    bundle
        .network
        .as_ref()
        .map_or(NetworkMode::Unspecified, NetworkPolicy::mode)
}

fn vpn_block() -> Verdict {
    let explanation = Explanation {
        headline: "Full VPN is off".to_owned(),
        detail: "This browser stays blocked until Lock-In is the full VPN.".to_owned(),
        ..Explanation::default()
    };
    Verdict {
        decision: Decision::Block.into(),
        explanation: Some(explanation.clone()),
        step: Some(ResponseStep {
            from_attempt: 1,
            action: Some(response_step::Action::Block(BlockAction::default())),
            explanation: Some(explanation),
            ..ResponseStep::default()
        }),
        ..Verdict::default()
    }
}

#[cfg(test)]
mod tests {
    use lockin_proto::browser::v1::{BrowserCatalog, BrowserEntry, ExtensionSupport};
    use lockin_proto::builtin::v1::AppsConfig;
    use lockin_proto::commitment::v1::{
        Commitment, CommitmentLevel, NetworkProtections, Protections, Sensor, SensorOutage,
    };
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::network::v1::{NetworkMode, NetworkPolicy};
    use lockin_proto::policy::v1::{
        BlockAction, Decision, EvalContext, Event, Flow, ResponseLadder, ResponseStep, SelectorHit,
        event, response_step,
    };
    use lockin_proto::sync::v1::PolicyBundle;

    use crate::evaluate;

    const CHROME: &str = "com.android.chrome";
    const EDGE: &str = "com.microsoft.emmx";
    const NOTES: &str = "com.notes";
    const DIALER: &str = "com.android.dialer";
    const NOW: i64 = 1_704_067_200_000;

    fn entry(app_id: &str, support: ExtensionSupport) -> BrowserEntry {
        BrowserEntry {
            app_ids: vec![app_id.into()],
            support: support.into(),
            ..BrowserEntry::default()
        }
    }

    fn bundle(require_full_vpn: bool, mode: NetworkMode) -> PolicyBundle {
        PolicyBundle {
            flows: vec![Flow {
                id: "browser-extension".into(),
                enabled: true,
                selects: vec![SelectorRef {
                    extension_id: "lockin.builtin.apps".into(),
                    kind: "browser_extension".into(),
                    key: "missing".into(),
                    ..SelectorRef::default()
                }],
                respond: Some(ResponseLadder {
                    steps: vec![ResponseStep {
                        from_attempt: 1,
                        action: Some(response_step::Action::Block(BlockAction::default())),
                        ..ResponseStep::default()
                    }],
                    ..ResponseLadder::default()
                }),
                ..Flow::default()
            }],
            apps: Some(AppsConfig {
                essential_app_ids: vec![DIALER.into()],
                ..AppsConfig::default()
            }),
            browsers: Some(BrowserCatalog {
                entries: vec![
                    entry(CHROME, ExtensionSupport::None),
                    entry(EDGE, ExtensionSupport::Full),
                    entry(DIALER, ExtensionSupport::None),
                ],
                ..BrowserCatalog::default()
            }),
            network: Some(NetworkPolicy {
                mode: i32::from(mode),
                ..NetworkPolicy::default()
            }),
            commitment: Some(Commitment {
                active_level_id: "day".into(),
                levels: vec![CommitmentLevel {
                    id: "day".into(),
                    protections: Some(Protections {
                        network: Some(NetworkProtections {
                            fallback_requires_full_vpn: require_full_vpn,
                            ..NetworkProtections::default()
                        }),
                        ..Protections::default()
                    }),
                    ..CommitmentLevel::default()
                }],
                ..Commitment::default()
            }),
            ..PolicyBundle::default()
        }
    }

    fn open(key: &str, missing: bool) -> Event {
        let mut selectors = vec![SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: key.into(),
            ..SelectorRef::default()
        }];
        if missing {
            selectors.push(SelectorRef {
                extension_id: "lockin.builtin.apps".into(),
                kind: "browser_extension".into(),
                key: "missing".into(),
                ..SelectorRef::default()
            });
        }
        Event {
            at_unix_ms: NOW,
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors,
                app_id: key.into(),
                ..SelectorHit::default()
            })),
            ..Event::default()
        }
    }

    fn down() -> EvalContext {
        EvalContext {
            now_unix_ms: NOW,
            sensor_outages: vec![SensorOutage {
                sensor: Sensor::ScreenWatch.into(),
                ..SensorOutage::default()
            }],
            ..EvalContext::default()
        }
    }

    fn up() -> EvalContext {
        EvalContext {
            now_unix_ms: NOW,
            ..EvalContext::default()
        }
    }

    fn headline(bundle: &PolicyBundle, ctx: &EvalContext, event: &Event) -> String {
        evaluate(bundle, ctx, event)
            .explanation
            .map_or(String::new(), |explanation| explanation.headline)
    }

    #[test]
    fn screen_watch_off_blocks_a_fallback_browser_with_the_setting_off() {
        let rules = bundle(false, NetworkMode::DnsOnly);
        let verdict = evaluate(&rules, &down(), &open(CHROME, false));

        assert_eq!(verdict.decision(), Decision::Block);
        assert_eq!(verdict.flow_id, "");
        assert_eq!(
            headline(&rules, &down(), &open(CHROME, false)),
            "Screen watch is off"
        );
        assert_eq!(
            evaluate(&rules, &down(), &open(NOTES, false)).decision(),
            Decision::Allow
        );
    }

    #[test]
    fn the_setting_off_allows_a_fallback_browser_when_screen_watch_is_on() {
        let rules = bundle(false, NetworkMode::DnsOnly);
        let verdict = evaluate(&rules, &up(), &open(CHROME, false));

        assert_eq!(verdict.decision(), Decision::Allow);
        assert_eq!(verdict.flow_id, "");
    }

    #[test]
    fn the_setting_on_blocks_a_fallback_browser_outside_full_vpn() {
        let rules = bundle(true, NetworkMode::DnsOnly);
        let verdict = evaluate(&rules, &up(), &open(CHROME, false));

        assert_eq!(verdict.decision(), Decision::Block);
        assert_eq!(verdict.flow_id, "");
        assert_eq!(
            headline(&rules, &up(), &open(CHROME, false)),
            "Full VPN is off"
        );
        assert_eq!(
            evaluate(&rules, &up(), &open(NOTES, false)).decision(),
            Decision::Allow
        );
    }

    #[test]
    fn the_setting_on_allows_a_fallback_browser_on_full_vpn_with_screen_watch() {
        let rules = bundle(true, NetworkMode::FullVpn);
        let verdict = evaluate(&rules, &up(), &open(CHROME, false));

        assert_eq!(verdict.decision(), Decision::Allow);
    }

    #[test]
    fn the_setting_on_still_blocks_when_screen_watch_is_off() {
        let rules = bundle(true, NetworkMode::FullVpn);
        let verdict = evaluate(&rules, &down(), &open(CHROME, false));

        assert_eq!(verdict.decision(), Decision::Block);
        assert_eq!(
            headline(&rules, &down(), &open(CHROME, false)),
            "Screen watch is off"
        );
    }

    #[test]
    fn an_extension_browser_without_one_stays_blocked_either_way() {
        for require in [false, true] {
            let rules = bundle(require, NetworkMode::DnsOnly);
            let verdict = evaluate(&rules, &up(), &open(EDGE, true));
            assert_eq!(verdict.decision(), Decision::Block, "require {require}");
            assert_eq!(verdict.flow_id, "browser-extension");
        }
    }

    #[test]
    fn an_essential_fallback_app_stays_open() {
        let strict = bundle(true, NetworkMode::Off);
        assert_eq!(
            evaluate(&strict, &down(), &open(DIALER, false)).decision(),
            Decision::Allow
        );
        assert_eq!(
            evaluate(&strict, &up(), &open(DIALER, false)).decision(),
            Decision::Allow
        );
    }
}
