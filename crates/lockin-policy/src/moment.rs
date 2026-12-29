//! Choices on a block screen.
//!
//! The cover still comes up only for a block. Continue is listed once a friction
//! hold has ended, and the phone refuses to dismiss a block with that button.
//! Asking for a pass is a choice on the moment. This does not spend one.

use lockin_proto::moment::v1::{BlockMoment, MomentChoice};
use lockin_proto::policy::v1::{Decision, Verdict};
use lockin_proto::sync::v1::PolicyBundle;

/// Builds the screen for `verdict` at `now_unix_ms`.
///
/// `verdict` and `bundle` are not changed. `future_you` is empty when psychology
/// is empty. `buddy_visible` is `notify_buddy` and nothing else is sent.
#[must_use]
pub fn block_moment(
    bundle: &PolicyBundle,
    verdict: &Verdict,
    now_unix_ms: i64,
    app_id: &str,
) -> BlockMoment {
    BlockMoment {
        verdict: Some(verdict.clone()),
        app_id: app_id.to_owned(),
        future_you: future_you(bundle),
        buddy_visible: verdict.notify_buddy,
        countdown_ends_unix_ms: verdict.ends_at_unix_ms,
        choices: choices(verdict, now_unix_ms),
        ..BlockMoment::default()
    }
}

fn future_you(bundle: &PolicyBundle) -> String {
    bundle
        .settings
        .as_ref()
        .and_then(|settings| settings.psychology.as_ref())
        .map_or_default(|psychology| psychology.future_you.clone())
}

fn choices(verdict: &Verdict, now_unix_ms: i64) -> Vec<i32> {
    let mut listed = Vec::new();
    if verdict.decision() == Decision::Block {
        listed.push(MomentChoice::GoBack.into());
    }
    if launch_app(verdict) {
        listed.push(MomentChoice::LaunchIntention.into());
    }
    if continue_ready(verdict, now_unix_ms) {
        listed.push(MomentChoice::Continue.into());
    }
    if verdict.decision() == Decision::Block {
        listed.push(MomentChoice::AskForGrant.into());
    }
    listed
}

fn launch_app(verdict: &Verdict) -> bool {
    verdict
        .intention
        .as_ref()
        .and_then(|intention| intention.launch.as_ref())
        .is_some_and(|launch| launch.kind == "app" && !launch.key.is_empty())
}

fn continue_ready(verdict: &Verdict, now_unix_ms: i64) -> bool {
    verdict.decision() == Decision::Friction
        && verdict.ends_at_unix_ms > 0
        && now_unix_ms >= verdict.ends_at_unix_ms
}

#[cfg(test)]
mod tests {
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{Explanation, Intention};
    use lockin_proto::settings::v1::{LockinSettings, PsychologySettings};

    use super::*;

    fn launch(kind: &str, key: &str) -> Intention {
        Intention {
            instead: "Read the book".into(),
            launch: Some(SelectorRef {
                kind: kind.into(),
                key: key.into(),
                ..SelectorRef::default()
            }),
        }
    }

    fn verdict(decision: Decision, intention: Option<Intention>, ends_at: i64) -> Verdict {
        Verdict {
            decision: decision.into(),
            flow_id: "night".into(),
            ends_at_unix_ms: ends_at,
            intention,
            explanation: Some(Explanation {
                headline: "Instagram is blocked.".into(),
                detail: "Until 7:00 am.".into(),
                ..Explanation::default()
            }),
            ..Verdict::default()
        }
    }

    fn moment_for(verdict: &Verdict, now: i64) -> BlockMoment {
        block_moment(
            &PolicyBundle::default(),
            verdict,
            now,
            "com.instagram.android",
        )
    }

    fn listed(moment: &BlockMoment) -> Vec<i32> {
        moment.choices.clone()
    }

    #[test]
    fn a_block_offers_go_back_ask_and_an_app_launch() {
        let verdict = verdict(Decision::Block, Some(launch("app", "com.example.books")), 0);
        let moment = moment_for(&verdict, 1_000);
        assert_eq!(
            listed(&moment),
            vec![
                MomentChoice::GoBack.into(),
                MomentChoice::LaunchIntention.into(),
                MomentChoice::AskForGrant.into(),
            ]
        );
        assert!(!listed(&moment).contains(&MomentChoice::Continue.into()));
        assert_eq!(moment.app_id, "com.instagram.android");
        assert_eq!(moment.countdown_ends_unix_ms, 0);
    }

    #[test]
    fn a_block_with_only_an_instead_has_no_launch() {
        let verdict = verdict(
            Decision::Block,
            Some(Intention {
                instead: "Read the book".into(),
                ..Intention::default()
            }),
            0,
        );
        let moment = moment_for(&verdict, 1_000);
        assert_eq!(
            listed(&moment),
            vec![
                MomentChoice::GoBack.into(),
                MomentChoice::AskForGrant.into()
            ]
        );
    }

    #[test]
    fn a_web_or_host_launch_is_not_a_button() {
        for kind in ["web", "host"] {
            let verdict = verdict(Decision::Block, Some(launch(kind, "example.com")), 0);
            let moment = moment_for(&verdict, 1_000);
            assert!(
                !listed(&moment).contains(&MomentChoice::LaunchIntention.into()),
                "{kind}"
            );
        }
        let empty_key = verdict(Decision::Block, Some(launch("app", "")), 0);
        assert!(
            !listed(&moment_for(&empty_key, 1_000)).contains(&MomentChoice::LaunchIntention.into())
        );
    }

    #[test]
    fn a_block_has_no_continue() {
        let verdict = verdict(Decision::Block, None, 5_000);
        let moment = moment_for(&verdict, 9_000);
        assert!(!listed(&moment).contains(&MomentChoice::Continue.into()));
        assert!(listed(&moment).contains(&MomentChoice::AskForGrant.into()));
    }

    #[test]
    fn friction_before_the_end_has_no_continue() {
        let verdict = verdict(Decision::Friction, None, 5_000);
        let moment = moment_for(&verdict, 4_999);
        assert_eq!(listed(&moment), [] as [i32; 0]);
    }

    #[test]
    fn friction_after_the_end_has_continue_and_no_ask() {
        let verdict = verdict(Decision::Friction, None, 5_000);
        let moment = moment_for(&verdict, 5_000);
        assert_eq!(listed(&moment), vec![MomentChoice::Continue.into()]);
        assert!(!listed(&moment).contains(&MomentChoice::AskForGrant.into()));
        assert!(!listed(&moment).contains(&MomentChoice::GoBack.into()));
    }

    #[test]
    fn the_verdict_is_left_unchanged() {
        let verdict = verdict(Decision::Block, Some(launch("app", "com.example.books")), 0);
        let before = verdict.clone();
        let bundle = PolicyBundle::default();
        let before_bundle = bundle.clone();
        let _moment = block_moment(&bundle, &verdict, 1, "com.instagram.android");
        assert_eq!(verdict, before);
        assert_eq!(bundle, before_bundle);
    }

    #[test]
    fn empty_psychology_leaves_future_you_empty() {
        let verdict = verdict(Decision::Block, None, 0);
        let missing = block_moment(&PolicyBundle::default(), &verdict, 1, "com.x");
        assert_eq!(missing.future_you, "");

        let settings_only = PolicyBundle {
            settings: Some(LockinSettings::default()),
            ..PolicyBundle::default()
        };
        let blank = block_moment(&settings_only, &verdict, 1, "com.x");
        assert_eq!(blank.future_you, "");

        let named = PolicyBundle {
            settings: Some(LockinSettings {
                psychology: Some(PsychologySettings {
                    future_you: "Read the book".into(),
                    ..PsychologySettings::default()
                }),
                ..LockinSettings::default()
            }),
            ..PolicyBundle::default()
        };
        let moment = block_moment(&named, &verdict, 1, "com.x");
        assert_eq!(moment.future_you, "Read the book");
    }

    #[test]
    fn notify_buddy_is_copied_onto_the_moment() {
        let mut verdict = verdict(Decision::Block, None, 0);
        verdict.notify_buddy = true;
        let moment = moment_for(&verdict, 1);
        assert!(moment.buddy_visible);
        assert_eq!(moment.target_label, "");
        assert_eq!(moment.attempt, 0);
        verdict.notify_buddy = false;
        assert!(!moment_for(&verdict, 1).buddy_visible);
    }
}
