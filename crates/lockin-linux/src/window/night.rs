//! Night's desktop browser boundary: a connected browser is a tab surface.

use lockin_proto::commitment::v1::{FlowGrant, Grant, GrantScope, grant_scope};
use lockin_proto::night::v1::NightTargetMode;
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, ResponseStep, Verdict, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::browser::unmanaged::{
    BrowserDisposition, evaluate_browser_window, is_browser_setup_title,
};

/// Returns a non-destructive fallback verdict if a strict Night cannot check tabs.
/// Otherwise let the browser extension handle sites, leaving other app rules in force.
pub fn adjust_browser(
    bundle: &PolicyBundle,
    ctx: &mut EvalContext,
    app_id: &str,
    title: &str,
    registrations: &[u8],
) -> Option<Verdict> {
    let browser = evaluate_browser_window(app_id, true, registrations);
    if browser == BrowserDisposition::NotABrowser {
        return None;
    }
    let held = bundle.night_plans.iter().find_map(|p| {
        let setup = p.device_setup.as_ref()?;
        if setup.device_id != ctx.device_id || setup.target_mode() != NightTargetMode::AllowSelected
        {
            return None;
        }
        let effective = lockin_policy::effective_night_plan(&bundle.night_plans, p)?;
        let o =
            lockin_policy::night_occurrence(&effective, ctx.now_unix_ms, ctx.utc_offset_minutes)?;
        let app_flow = format!("night:{}:ramp", p.id);
        let released = ctx.grants.iter().any(|g| {
            g.starts_at_unix_ms <= ctx.now_unix_ms
                && ctx.now_unix_ms < g.ends_at_unix_ms
                && match g.scope.as_ref().and_then(|s| s.kind.as_ref()) {
                    Some(grant_scope::Kind::Device(_)) => true,
                    Some(grant_scope::Kind::NightPass(pass)) => pass.night_plan_id == p.id,
                    Some(grant_scope::Kind::Flow(flow)) => flow.flow_id == app_flow,
                    Some(grant_scope::Kind::Profile(profile)) => {
                        !p.profile_id.is_empty() && profile.profile_id == p.profile_id
                    }
                    _ => false,
                }
        });
        (o.starts_at_unix_ms <= ctx.now_unix_ms && !released).then_some((o, app_flow))
    });
    let (occurrence, flow_id) = held?;
    if browser == BrowserDisposition::Allowed || is_browser_setup_title(title) {
        ctx.grants.push(Grant {
            starts_at_unix_ms: occurrence.starts_at_unix_ms,
            ends_at_unix_ms: occurrence.ends_at_unix_ms,
            scope: Some(GrantScope {
                kind: Some(grant_scope::Kind::Flow(FlowGrant { flow_id })),
            }),
            ..Grant::default()
        });
        return None;
    }
    Some(Verdict {
        decision: Decision::Block.into(),
        explanation: Some(lockin_proto::policy::v1::Explanation {
            detail: "Website filtering is unavailable in this browser.".to_owned(),
            ..Default::default()
        }),
        step: Some(ResponseStep {
            action: Some(response_step::Action::Block(BlockAction::default())),
            ..ResponseStep::default()
        }),
        flow_id,
        ..Verdict::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::browser::v1::{BrowserRegistration, BrowserRegistrations, BrowserStatus};
    use lockin_proto::night::v1::{NightDeviceSetup, NightPlan};
    use prost::Message as _;

    #[test]
    fn strict_night_switches_from_tab_filtering_to_cover_on_disconnect_and_releases_at_wake() {
        let bundle = PolicyBundle {
            night_plans: vec![
                NightPlan {
                    id: "night".into(),
                    schedule_only: true,
                    shared_enabled: true,
                    lights_out_minute: 22 * 60,
                    wake_minute: 7 * 60,
                    ..Default::default()
                },
                NightPlan {
                    id: "night@desktop".into(),
                    device_setup: Some(NightDeviceSetup {
                        device_id: "desktop".into(),
                        schedule_id: "night".into(),
                        target_mode: NightTargetMode::AllowSelected.into(),
                        enabled: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let bedtime = 22 * 60 * 60_000;
        let mut ctx = EvalContext {
            now_unix_ms: bedtime - 1,
            device_id: "desktop".into(),
            ..Default::default()
        };
        let regs = BrowserRegistrations {
            browsers: vec![BrowserRegistration {
                app_id: "firefox".into(),
                status: BrowserStatus::Connected.into(),
                ..Default::default()
            }],
        }
        .encode_to_vec();
        assert!(adjust_browser(&bundle, &mut ctx, "firefox", "Unfinished Draft", &[]).is_none());
        ctx.now_unix_ms = bedtime;
        assert!(adjust_browser(&bundle, &mut ctx, "firefox", "Unfinished Draft", &regs).is_none());
        assert_eq!(ctx.grants.len(), 1);
        ctx.grants.clear();
        let cover = adjust_browser(&bundle, &mut ctx, "firefox", "Unfinished Draft", &[]).unwrap();
        assert!(
            matches!(cover.step.unwrap().action, Some(response_step::Action::Block(action)) if !action.dismiss && !action.suspend_package)
        );
        assert!(adjust_browser(&bundle, &mut ctx, "firefox", "Add-ons Manager", &[]).is_none());
        ctx.grants.clear();
        ctx.now_unix_ms = (1440 + 7 * 60) * 60_000;
        assert!(adjust_browser(&bundle, &mut ctx, "firefox", "Unfinished Draft", &[]).is_none());
    }
}
