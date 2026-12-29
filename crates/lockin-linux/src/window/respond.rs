//! What a focused-window verdict should do on the desktop.
//!
//! The policy decision is shared with the phone. This module only names the desktop
//! effect: cover, close, suspend, launch, alarm, notify. It does not touch processes.

use lockin_policy::{write_pause, write_reflect};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    AlarmAction, BlockAction, Decision, EvalContext, Event, HitSource, Lockout, RedirectAction,
    SelectorHit, Verdict, event, response_step,
};
use lockin_proto::sync::v1::RuntimeState;
use lockin_runtime::services::ServiceCatalog;
use prost::Message;

use crate::browser::unmanaged::{
    MANAGED_LINUX_BROWSERS, UNMANAGED_LINUX_BROWSERS, ZERO_GRACE_BROWSERS,
};

const ALARM_DEFAULT_INTERVAL_MS: i64 = 5 * 60 * 1000;
const COUNTDOWN_CAP_MS: i64 = 3_600_000;

/// One desktop action for the focused window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowEffect {
    Allow,
    Cover {
        countdown_seconds: i32,
    },
    Close,
    Suspend,
    Launch {
        desktop_id: String,
    },
    OpenUrl {
        url: String,
    },
    Alarm {
        sound_id: String,
        interval_ms: i64,
        title: String,
        body: String,
    },
    Notify {
        title: String,
        body: String,
    },
    /// The redirect target is not on this computer. Notify, then close.
    Unavailable,
}

/// The effect plus a media pause that can ride along with a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowResponse {
    pub effect: WindowEffect,
    pub stop_media: bool,
    pub abandon_audio_focus: bool,
}

impl WindowResponse {
    fn allow() -> Self {
        Self {
            effect: WindowEffect::Allow,
            stop_media: false,
            abandon_audio_focus: false,
        }
    }

    fn close() -> Self {
        Self {
            effect: WindowEffect::Close,
            ..Self::allow()
        }
    }

    fn notify(verdict: &Verdict) -> Self {
        let (title, body) = cover_copy(verdict);
        Self {
            effect: WindowEffect::Notify { title, body },
            ..Self::allow()
        }
    }
}

/// App selectors for one focused desktop window.
///
/// The window's own id is included. Catalog aliases (`discord` → `com.discord`) are
/// added beside it. Alias expansion alone drops the id the rule was saved with when
/// that id is already the window class, which is how Namida (`com.msob7y.namida`)
/// missed Evening Prayers.
#[must_use]
pub fn foreground_app_selectors(app_id: &str) -> Vec<SelectorRef> {
    let mut selectors = Vec::new();
    if app_id.is_empty() {
        return selectors;
    }
    selectors.push(SelectorRef {
        extension_id: "lockin.builtin.apps".to_owned(),
        kind: "app".to_owned(),
        key: app_id.to_owned(),
        ..SelectorRef::default()
    });
    for extra in ServiceCatalog::global().app_alias_selectors(app_id) {
        let already = selectors.iter().any(|have| {
            have.extension_id == extra.extension_id
                && have.kind == extra.kind
                && have.key.eq_ignore_ascii_case(&extra.key)
        });
        if !already {
            selectors.push(extra);
        }
    }
    selectors
}

/// Maps one verdict to a desktop effect.
///
/// A delay or reflect is a cover with a countdown, never a close. A block closes
/// only when it says dismiss. Suspend is its own effect. A browser page redirect
/// is left to the extension. A stop-media step is a full-screen block on the phone
/// (`BlockCopy` still returns a block). The desktop shows that same cover.
#[must_use]
pub fn response_for(verdict: &Verdict, app_id: &str, now_unix_ms: i64) -> WindowResponse {
    let decision = verdict.decision();
    if matches!(decision, Decision::Allow | Decision::Unspecified) {
        return WindowResponse::allow();
    }
    let Some(step) = verdict.step.as_ref() else {
        return if decision == Decision::Block {
            WindowResponse::close()
        } else if decision == Decision::Warn {
            WindowResponse::notify(verdict)
        } else {
            WindowResponse::allow()
        };
    };
    match step.action.as_ref() {
        Some(response_step::Action::Delay(_) | response_step::Action::Reflect(_)) => {
            WindowResponse {
                effect: WindowEffect::Cover {
                    countdown_seconds: countdown_seconds(verdict, now_unix_ms),
                },
                ..WindowResponse::allow()
            }
        }
        Some(response_step::Action::Warn(_)) => WindowResponse::notify(verdict),
        Some(response_step::Action::Block(block)) => block_response(block),
        Some(response_step::Action::Redirect(redirect)) => redirect_response(redirect, app_id),
        Some(response_step::Action::HideSurface(_)) => {
            if is_linux_browser(app_id) {
                WindowResponse::allow()
            } else {
                WindowResponse::close()
            }
        }
        Some(response_step::Action::StopMedia(media)) => WindowResponse {
            effect: if legacy_close_detail(verdict) {
                WindowEffect::Close
            } else {
                WindowEffect::Cover {
                    countdown_seconds: 0,
                }
            },
            stop_media: true,
            abandon_audio_focus: media.abandon_focus,
        },
        Some(response_step::Action::Alarm(alarm)) => alarm_response(alarm, verdict),
        Some(
            response_step::Action::DisplayFilter(_)
            | response_step::Action::Ping(_)
            | response_step::Action::WhyPrompt(_),
        )
        | None => WindowResponse::allow(),
    }
}

/// Headline and detail for a cover or a notification.
#[must_use]
pub fn cover_copy(verdict: &Verdict) -> (String, String) {
    let explanation = verdict.explanation.as_ref();
    let headline = explanation
        .map(|text| text.headline.trim())
        .filter(|text| !text.is_empty())
        .unwrap_or("This window is blocked")
        .to_owned();
    let mut lines = Vec::new();
    if let Some(text) = explanation {
        push_line(&mut lines, &text.detail);
        push_line(&mut lines, &text.next);
    }
    if let Some(intention) = verdict.intention.as_ref() {
        push_line(&mut lines, &intention.instead);
    }
    (headline, lines.join("\n"))
}

/// Repeating alarm gap. Zero uses the policy default of five minutes.
#[must_use]
pub fn alarm_interval_ms(raw: i64) -> i64 {
    if raw > 0 {
        raw
    } else {
        ALARM_DEFAULT_INTERVAL_MS
    }
}

/// True when `app_id` is a desktop browser the extension can act inside.
#[must_use]
pub fn is_linux_browser(app_id: &str) -> bool {
    let norm = app_id.trim().to_ascii_lowercase();
    let norm = norm.as_str();
    MANAGED_LINUX_BROWSERS.contains(&norm)
        || UNMANAGED_LINUX_BROWSERS.contains(&norm)
        || ZERO_GRACE_BROWSERS.contains(&norm)
}

/// Stores the pause, the reflect countdown, and a stay-blocked lockout.
///
/// Leaving the focused app drops both countdowns, so the next open waits again.
/// A lockout deadline only moves later, and an expired one is dropped.
#[must_use]
pub fn next_holds(
    prior: &RuntimeState,
    verdict: &Verdict,
    event: &Event,
    now_unix_ms: i64,
    previous_app: Option<&str>,
) -> RuntimeState {
    let mut ctx = EvalContext {
        now_unix_ms,
        pauses: prior.pauses.clone(),
        reflects: prior.reflects.clone(),
        lockouts: prior.lockouts.clone(),
        ..EvalContext::default()
    };
    let target = foreground_app(event);
    if previous_app.is_some_and(|previous| !previous.is_empty() && previous != target) {
        ctx.reflects.clear();
    }
    write_pause(&mut ctx, verdict, event);
    write_reflect(&mut ctx, verdict);
    let mut runtime = prior.clone();
    runtime.pauses = ctx.pauses;
    runtime.reflects = ctx.reflects;
    if verdict.lockout_until_unix_ms > now_unix_ms && !verdict.flow_id.is_empty() {
        upsert_lockout(
            &mut runtime,
            &verdict.flow_id,
            verdict.lockout_until_unix_ms,
        );
    }
    runtime
        .lockouts
        .retain(|row| row.until_unix_ms > now_unix_ms);
    runtime
}

/// True when pauses, reflects, or lockouts changed.
#[must_use]
pub fn holds_differ(prior: &RuntimeState, next: &RuntimeState) -> bool {
    prior.pauses != next.pauses
        || prior.reflects != next.reflects
        || prior.lockouts != next.lockouts
}

/// Evaluates `app_id` with the same context the focused window just used.
///
/// Used to decide whether a frozen background app is still suspended. A decode
/// or evaluate failure returns `None`, and the caller keeps the freeze.
#[must_use]
pub fn verdict_for_app(
    bundle: &[u8],
    ctx: &EvalContext,
    app_id: &str,
    now_unix_ms: i64,
) -> Option<Verdict> {
    let event = Event {
        at_unix_ms: now_unix_ms,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: foreground_app_selectors(app_id),
            app_id: app_id.to_owned(),
            source: i32::from(HitSource::Foreground),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    let bytes =
        lockin_ffi::evaluate(bundle.to_vec(), ctx.encode_to_vec(), event.encode_to_vec()).ok()?;
    Verdict::decode(bytes.as_slice()).ok()
}

fn legacy_close_detail(verdict: &Verdict) -> bool {
    verdict
        .explanation
        .as_ref()
        .is_some_and(|text| text.detail.trim().eq_ignore_ascii_case("close"))
}

fn block_response(block: &BlockAction) -> WindowResponse {
    let effect = if block.suspend_package {
        WindowEffect::Suspend
    } else if block.dismiss {
        WindowEffect::Close
    } else {
        WindowEffect::Cover {
            countdown_seconds: 0,
        }
    };
    WindowResponse {
        effect,
        stop_media: block.stop_media || block.abandon_audio_focus,
        abandon_audio_focus: block.abandon_audio_focus,
    }
}

fn redirect_response(action: &RedirectAction, app_id: &str) -> WindowResponse {
    let Some(target) = action.target.as_ref() else {
        return WindowResponse {
            effect: WindowEffect::Unavailable,
            ..WindowResponse::allow()
        };
    };
    if is_page_target(target) {
        if is_linux_browser(app_id) {
            return WindowResponse::allow();
        }
        if let Some(url) = http_url(target) {
            return WindowResponse {
                effect: WindowEffect::OpenUrl { url },
                ..WindowResponse::allow()
            };
        }
        return WindowResponse {
            effect: WindowEffect::Unavailable,
            ..WindowResponse::allow()
        };
    }
    match linux_desktop_id(&target.key) {
        Some(desktop_id) => WindowResponse {
            effect: WindowEffect::Launch { desktop_id },
            ..WindowResponse::allow()
        },
        None => WindowResponse {
            effect: WindowEffect::Unavailable,
            ..WindowResponse::allow()
        },
    }
}

fn alarm_response(alarm: &AlarmAction, verdict: &Verdict) -> WindowResponse {
    let (fallback_title, fallback_body) = cover_copy(verdict);
    let title = if alarm.title.trim().is_empty() {
        fallback_title
    } else {
        alarm.title.clone()
    };
    let body = if alarm.body.trim().is_empty() {
        fallback_body
    } else {
        alarm.body.clone()
    };
    WindowResponse {
        effect: WindowEffect::Alarm {
            sound_id: alarm.sound_id.clone(),
            interval_ms: alarm_interval_ms(alarm.interval_ms),
            title,
            body,
        },
        ..WindowResponse::allow()
    }
}

fn countdown_seconds(verdict: &Verdict, now_unix_ms: i64) -> i32 {
    let left = verdict
        .ends_at_unix_ms
        .saturating_sub(now_unix_ms)
        .clamp(0, COUNTDOWN_CAP_MS);
    i32::try_from(left / 1000).unwrap_or(3_600)
}

fn is_page_target(target: &SelectorRef) -> bool {
    let kind = target.kind.to_ascii_lowercase();
    matches!(
        kind.as_str(),
        "host" | "url" | "origin" | "surface" | "path"
    ) || http_url(target).is_some()
}

fn http_url(target: &SelectorRef) -> Option<String> {
    let from_params = target.params.get("url").map(String::as_str);
    for candidate in [from_params, Some(target.key.as_str())]
        .into_iter()
        .flatten()
    {
        let url = candidate.trim();
        if (url.starts_with("https://") || url.starts_with("http://"))
            && !url.contains(['\n', '\r', ' '])
        {
            return Some(url.to_owned());
        }
    }
    None
}

fn linux_desktop_id(key: &str) -> Option<String> {
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    let catalog = ServiceCatalog::global();
    if let Some(entry) = catalog.find_by_app(key).or_else(|| catalog.find(key)) {
        return entry
            .linux_apps
            .first()
            .and_then(|id| safe_desktop_id(id))
            .map(str::to_owned);
    }
    safe_desktop_id(key).map(str::to_owned)
}

fn safe_desktop_id(id: &str) -> Option<&str> {
    let id = id.strip_suffix(".desktop").unwrap_or(id);
    if id.is_empty() || id.len() > 200 || id == "." || id == ".." || id.contains("..") {
        return None;
    }
    id.chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
        .then_some(id)
}

fn foreground_app(event: &Event) -> String {
    match event.kind.as_ref() {
        Some(event::Kind::Hit(hit)) => hit.app_id.clone(),
        _ => String::new(),
    }
}

fn upsert_lockout(runtime: &mut RuntimeState, flow_id: &str, until: i64) {
    if let Some(row) = runtime
        .lockouts
        .iter_mut()
        .find(|row| row.flow_id == flow_id)
    {
        if row.until_unix_ms < until {
            row.until_unix_ms = until;
        }
        return;
    }
    runtime.lockouts.push(Lockout {
        flow_id: flow_id.to_owned(),
        until_unix_ms: until,
        ..Lockout::default()
    });
}

fn push_line(lines: &mut Vec<String>, line: &str) {
    let trimmed = line.trim();
    if !trimmed.is_empty() {
        lines.push(trimmed.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use lockin_policy::evaluate;
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{
        AlarmAction, BlockAction, Decision, DelayAction, DelayPause, EvalContext, Event,
        Explanation, Flow, FlowAttempts, HideSurfaceAction, RedirectAction, ReflectHold,
        ResponseLadder, ResponseStep, SelectorHit, StopMediaAction, Verdict, WarnAction, event,
        response_step,
    };
    use lockin_proto::sync::v1::{PolicyBundle, RuntimeState};

    use super::{
        ALARM_DEFAULT_INTERVAL_MS, WindowEffect, foreground_app_selectors, holds_differ,
        next_holds, response_for,
    };

    fn app(key: &str) -> SelectorRef {
        SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: key.into(),
            ..SelectorRef::default()
        }
    }

    fn hit(app_id: &str) -> Event {
        Event {
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: vec![app(app_id)],
                app_id: app_id.into(),
                ..SelectorHit::default()
            })),
            ..Event::default()
        }
    }

    fn verdict(decision: Decision, action: response_step::Action) -> Verdict {
        Verdict {
            decision: decision.into(),
            flow_id: "editor".into(),
            step: Some(ResponseStep {
                action: Some(action),
                ..ResponseStep::default()
            }),
            ..Verdict::default()
        }
    }

    fn rules(steps: Vec<ResponseStep>) -> PolicyBundle {
        PolicyBundle {
            flows: vec![Flow {
                id: "editor".into(),
                enabled: true,
                selects: vec![app("zen")],
                respond: Some(ResponseLadder {
                    steps,
                    ..ResponseLadder::default()
                }),
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        }
    }

    fn with_attempt(now: i64) -> EvalContext {
        EvalContext {
            now_unix_ms: now,
            attempts: vec![FlowAttempts {
                flow_id: "editor".into(),
                count: 1,
                window_started_unix_ms: 0,
            }],
            ..EvalContext::default()
        }
    }

    #[test]
    fn a_desktop_window_keeps_its_own_app_id_and_the_phone_package() {
        let namida = foreground_app_selectors("com.msob7y.namida");
        assert!(
            namida
                .iter()
                .any(|selector| selector.kind == "app" && selector.key == "com.msob7y.namida")
        );
        assert!(namida.iter().any(|selector| selector.key == "namida"));

        let discord = foreground_app_selectors("discord");
        assert!(discord.iter().any(|selector| selector.key == "discord"));
        assert!(discord.iter().any(|selector| selector.key == "com.discord"));
    }

    #[test]
    fn scheduled_namida_rule_still_blocks_on_linux_when_lock_date_time_is_on() {
        use lockin_proto::commitment::v1::{
            Commitment, CommitmentLevel, LinuxProtections, Protections,
        };
        use lockin_proto::common::v1::{DayOfWeek, Platform, WeeklyWindow};
        use lockin_proto::policy::v1::{
            Explanation, Flow, Gate, ResponseLadder, ResponseStep, ScheduleGate, StopMediaAction,
            gate,
        };
        use lockin_proto::sync::v1::PolicyBundle;
        use prost::Message;

        use super::verdict_for_app;

        // 2026-12-09 01:11:00 EST (UTC-5) = 06:11:00 UTC.
        let now_unix_ms: i64 = 1_796_796_660_000;
        let bundle = PolicyBundle {
            commitment: Some(Commitment {
                active_level_id: "device-lock".to_owned(),
                levels: vec![CommitmentLevel {
                    id: "device-lock".to_owned(),
                    protections: Some(Protections {
                        linux: Some(LinuxProtections {
                            lock_date_time: true,
                            ..LinuxProtections::default()
                        }),
                        ..Protections::default()
                    }),
                    ..CommitmentLevel::default()
                }],
                ..Commitment::default()
            }),
            flows: vec![Flow {
                id: "evening-prayers".to_owned(),
                title: "Evening Prayers".to_owned(),
                enabled: true,
                selects: vec![app("com.msob7y.namida")],
                gate: Some(Gate {
                    kind: Some(gate::Kind::Schedule(ScheduleGate {
                        windows: vec![WeeklyWindow {
                            days: vec![
                                i32::from(DayOfWeek::Monday),
                                i32::from(DayOfWeek::Tuesday),
                                i32::from(DayOfWeek::Wednesday),
                                i32::from(DayOfWeek::Thursday),
                                i32::from(DayOfWeek::Friday),
                                i32::from(DayOfWeek::Saturday),
                                i32::from(DayOfWeek::Sunday),
                            ],
                            start_minute: 20 * 60,
                            end_minute: 6 * 60,
                            all_day: false,
                        }],
                    })),
                    ..Gate::default()
                }),
                respond: Some(ResponseLadder {
                    steps: vec![ResponseStep {
                        from_attempt: 1,
                        action: Some(response_step::Action::StopMedia(StopMediaAction::default())),
                        explanation: Some(Explanation {
                            headline: "Evening Prayers".to_owned(),
                            detail: "close".to_owned(),
                            ..Explanation::default()
                        }),
                        ..ResponseStep::default()
                    }],
                    ..ResponseLadder::default()
                }),
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        };
        let bundle_bytes = bundle.encode_to_vec();

        // Without trusted_unix_ms, policy_now collapses to HELD_NOW_MS and skips the schedule.
        let untrusted = EvalContext {
            now_unix_ms,
            utc_offset_minutes: -300,
            platform: i32::from(Platform::Linux),
            ..EvalContext::default()
        };
        let allowed =
            verdict_for_app(&bundle_bytes, &untrusted, "com.msob7y.namida", now_unix_ms).unwrap();
        assert_eq!(allowed.decision(), Decision::Allow);

        // With DaemonState::trusted_unix_ms_for populated, the schedule fires and closes Namida.
        let trusted = EvalContext {
            trusted_unix_ms: crate::ipc::DaemonState::trusted_unix_ms_for(
                "/nonexistent-lockin-clock-test",
                now_unix_ms,
            ),
            ..untrusted
        };
        let blocked =
            verdict_for_app(&bundle_bytes, &trusted, "com.msob7y.namida", now_unix_ms).unwrap();
        assert_eq!(blocked.decision(), Decision::Block);
        assert_eq!(blocked.flow_id, "evening-prayers");
        assert_eq!(
            response_for(&blocked, "com.msob7y.namida", now_unix_ms).effect,
            WindowEffect::Close
        );
    }

    #[test]
    fn each_step_maps_to_its_own_effect() {
        let close = verdict(
            Decision::Block,
            response_step::Action::Block(BlockAction {
                dismiss: true,
                stop_media: true,
                ..BlockAction::default()
            }),
        );
        let close_response = response_for(&close, "discord", 0);
        assert_eq!(close_response.effect, WindowEffect::Close);
        assert!(close_response.stop_media);

        let cover = verdict(
            Decision::Block,
            response_step::Action::Block(BlockAction::default()),
        );
        assert!(matches!(
            response_for(&cover, "discord", 0).effect,
            WindowEffect::Cover {
                countdown_seconds: 0
            }
        ));

        let suspend = verdict(
            Decision::Block,
            response_step::Action::Block(BlockAction {
                suspend_package: true,
                ..BlockAction::default()
            }),
        );
        assert_eq!(
            response_for(&suspend, "discord", 0).effect,
            WindowEffect::Suspend
        );

        let pause = verdict(
            Decision::Friction,
            response_step::Action::Delay(DelayAction {
                seconds: 15,
                ..DelayAction::default()
            }),
        );
        let mut pause = pause;
        pause.ends_at_unix_ms = 15_000;
        assert_eq!(
            response_for(&pause, "discord", 5_000).effect,
            WindowEffect::Cover {
                countdown_seconds: 10
            }
        );

        let media = verdict(
            Decision::Block,
            response_step::Action::StopMedia(StopMediaAction {
                abandon_focus: true,
            }),
        );
        let media_response = response_for(&media, "spotify", 0);
        assert_eq!(
            media_response.effect,
            WindowEffect::Cover {
                countdown_seconds: 0
            }
        );
        assert!(media_response.stop_media);
        assert!(media_response.abandon_audio_focus);

        let mut prayer_block = verdict(
            Decision::Block,
            response_step::Action::StopMedia(StopMediaAction::default()),
        );
        prayer_block.explanation = Some(Explanation {
            headline: "Discord and Namida are closed after 8:00 pm.".into(),
            detail: "close".into(),
            ..Explanation::default()
        });
        let prayer = response_for(&prayer_block, "discord", 0);
        assert_eq!(prayer.effect, WindowEffect::Close);
        assert!(prayer.stop_media);

        // Modern BlockAction(dismiss=false) ignores a leftover "close" explanation detail.
        let mut modern_block = verdict(
            Decision::Block,
            response_step::Action::Block(BlockAction {
                dismiss: false,
                stop_media: true,
                ..BlockAction::default()
            }),
        );
        modern_block.explanation = Some(Explanation {
            headline: "Discord is blocked.".into(),
            detail: "close".into(),
            ..Explanation::default()
        });
        let modern = response_for(&modern_block, "discord", 0);
        assert_eq!(
            modern.effect,
            WindowEffect::Cover {
                countdown_seconds: 0
            }
        );
        assert!(modern.stop_media);

        let alarm = verdict(
            Decision::Block,
            response_step::Action::Alarm(AlarmAction {
                sound_id: "bell".into(),
                interval_ms: 0,
                title: "Stand up".into(),
                ..AlarmAction::default()
            }),
        );
        assert_eq!(
            response_for(&alarm, "discord", 0).effect,
            WindowEffect::Alarm {
                sound_id: "bell".into(),
                interval_ms: ALARM_DEFAULT_INTERVAL_MS,
                title: "Stand up".into(),
                body: String::new(),
            }
        );

        let warn = verdict(Decision::Warn, response_step::Action::Warn(WarnAction {}));
        assert!(matches!(
            response_for(&warn, "discord", 0).effect,
            WindowEffect::Notify { .. }
        ));
    }

    #[test]
    fn hide_and_redirect_follow_the_app() {
        let hide = verdict(
            Decision::Block,
            response_step::Action::HideSurface(HideSurfaceAction {}),
        );
        assert_eq!(response_for(&hide, "zen", 0).effect, WindowEffect::Allow);
        assert_eq!(
            response_for(&hide, "discord", 0).effect,
            WindowEffect::Close
        );

        let page = verdict(
            Decision::Block,
            response_step::Action::Redirect(RedirectAction {
                target: Some(SelectorRef {
                    extension_id: "lockin.builtin.web".into(),
                    kind: "host".into(),
                    key: "https://example.com/blocked".into(),
                    ..SelectorRef::default()
                }),
            }),
        );
        assert_eq!(response_for(&page, "zen", 0).effect, WindowEffect::Allow);
        assert_eq!(
            response_for(&page, "discord", 0).effect,
            WindowEffect::OpenUrl {
                url: "https://example.com/blocked".into()
            }
        );

        let spotify = verdict(
            Decision::Block,
            response_step::Action::Redirect(RedirectAction {
                target: Some(app("com.spotify.music")),
            }),
        );
        assert_eq!(
            response_for(&spotify, "discord", 0).effect,
            WindowEffect::Launch {
                desktop_id: "spotify".into()
            }
        );

        let instagram = verdict(
            Decision::Block,
            response_step::Action::Redirect(RedirectAction {
                target: Some(app("com.instagram.android")),
            }),
        );
        assert_eq!(
            response_for(&instagram, "discord", 0).effect,
            WindowEffect::Unavailable
        );
    }

    #[test]
    fn a_pause_in_front_of_close_waits_for_the_stored_deadline() {
        let rules = rules(vec![
            ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Delay(DelayAction {
                    seconds: 15,
                    ..DelayAction::default()
                })),
                ..ResponseStep::default()
            },
            ResponseStep {
                from_attempt: 2,
                action: Some(response_step::Action::Block(BlockAction {
                    dismiss: true,
                    ..BlockAction::default()
                })),
                ..ResponseStep::default()
            },
        ]);
        let mut ctx = with_attempt(0);
        let waiting = evaluate(&rules, &ctx, &hit("zen"));
        assert!(matches!(
            response_for(&waiting, "zen", 0).effect,
            WindowEffect::Cover { .. }
        ));

        let stored = next_holds(&RuntimeState::default(), &waiting, &hit("zen"), 0, None);
        assert_eq!(stored.pauses.len(), 1);
        ctx.pauses.clone_from(&stored.pauses);
        ctx.now_unix_ms = 14_999;
        let still = evaluate(&rules, &ctx, &hit("zen"));
        assert!(matches!(
            response_for(&still, "zen", ctx.now_unix_ms).effect,
            WindowEffect::Cover { .. }
        ));

        ctx.now_unix_ms = 15_000;
        let blocked = evaluate(&rules, &ctx, &hit("zen"));
        assert_eq!(
            response_for(&blocked, "zen", ctx.now_unix_ms).effect,
            WindowEffect::Close
        );
    }

    #[test]
    fn a_pause_without_a_stored_deadline_does_not_close() {
        let rules = rules(vec![
            ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Delay(DelayAction {
                    seconds: 15,
                    ..DelayAction::default()
                })),
                ..ResponseStep::default()
            },
            ResponseStep {
                from_attempt: 2,
                action: Some(response_step::Action::Block(BlockAction {
                    dismiss: true,
                    ..BlockAction::default()
                })),
                ..ResponseStep::default()
            },
        ]);
        let mut ctx = with_attempt(0);
        let _started = evaluate(&rules, &ctx, &hit("zen"));
        ctx.now_unix_ms = 20_000;
        let later = evaluate(&rules, &ctx, &hit("zen"));
        assert!(matches!(
            response_for(&later, "zen", 20_000).effect,
            WindowEffect::Cover { .. }
        ));
    }

    #[test]
    fn leaving_clears_the_pause_and_the_reflect() {
        let prior = RuntimeState {
            pauses: vec![DelayPause {
                flow_id: "editor".into(),
                ready_at_unix_ms: 15_000,
                target_key: "zen".into(),
            }],
            reflects: vec![ReflectHold {
                flow_id: "editor".into(),
                ready_at_unix_ms: 15_000,
            }],
            ..RuntimeState::default()
        };
        let next = next_holds(
            &prior,
            &Verdict::default(),
            &hit("spotify"),
            1_000,
            Some("zen"),
        );
        assert_eq!(next.pauses, Vec::new());
        assert_eq!(next.reflects, Vec::new());
        let stayed = next_holds(&prior, &Verdict::default(), &hit("zen"), 1_000, Some("zen"));
        assert_eq!(stayed.reflects.len(), 1);
    }

    #[test]
    fn a_lockout_moves_later_and_drops_when_it_expires() {
        let verdict = Verdict {
            decision: Decision::Block.into(),
            flow_id: "editor".into(),
            lockout_until_unix_ms: 60_000,
            ..Verdict::default()
        };
        let stored = next_holds(&RuntimeState::default(), &verdict, &hit("zen"), 1_000, None);
        assert_eq!(stored.lockouts[0].until_unix_ms, 60_000);
        let mut shorter = verdict.clone();
        shorter.lockout_until_unix_ms = 10_000;
        let kept = next_holds(&stored, &shorter, &hit("zen"), 2_000, Some("zen"));
        assert_eq!(kept.lockouts[0].until_unix_ms, 60_000);
        let expired = next_holds(&kept, &Verdict::default(), &hit("zen"), 60_000, Some("zen"));
        assert_eq!(expired.lockouts, Vec::new());
        assert!(holds_differ(&kept, &expired));
    }
}
