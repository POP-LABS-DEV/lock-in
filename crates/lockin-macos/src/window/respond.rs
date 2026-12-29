//! What a focused-window verdict should do on the Mac.
//!
//! Policy decides. This module names cover, close, hide, notify.

use lockin_proto::policy::v1::{Decision, Verdict, response_step};

/// One Mac action for the focused window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowEffect {
    Allow,
    Cover { countdown_seconds: i32 },
    Close,
    Hide,
    Notify { title: String, body: String },
}

/// The effect plus a media pause that can ride along with a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowResponse {
    pub effect: WindowEffect,
}

impl WindowResponse {
    fn allow() -> Self {
        Self {
            effect: WindowEffect::Allow,
        }
    }
}

/// Maps a verdict onto a Mac window effect. Does not always quit.
#[must_use]
pub fn response_for(verdict: &Verdict, _app_id: &str, now_unix_ms: i64) -> WindowResponse {
    let decision = verdict.decision();
    if matches!(decision, Decision::Allow | Decision::Unspecified) {
        return WindowResponse::allow();
    }
    let Some(step) = verdict.step.as_ref() else {
        return if decision == Decision::Block {
            WindowResponse {
                effect: WindowEffect::Cover {
                    countdown_seconds: 0,
                },
            }
        } else if decision == Decision::Warn {
            notify(verdict)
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
            }
        }
        Some(response_step::Action::Warn(_)) => notify(verdict),
        Some(response_step::Action::Block(block)) => WindowResponse {
            effect: if block.dismiss {
                WindowEffect::Close
            } else {
                WindowEffect::Cover {
                    countdown_seconds: 0,
                }
            },
        },
        Some(response_step::Action::HideSurface(_)) => WindowResponse {
            effect: WindowEffect::Hide,
        },
        Some(response_step::Action::StopMedia(_)) => WindowResponse {
            effect: WindowEffect::Cover {
                countdown_seconds: 0,
            },
        },
        Some(response_step::Action::Alarm(_)) => notify(verdict),
        _ => WindowResponse::allow(),
    }
}

fn notify(verdict: &Verdict) -> WindowResponse {
    let explanation = verdict.explanation.as_ref();
    WindowResponse {
        effect: WindowEffect::Notify {
            title: explanation
                .map(|e| e.headline.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Lock-In".to_owned()),
            body: explanation.map(|e| e.detail.clone()).unwrap_or_default(),
        },
    }
}

fn countdown_seconds(verdict: &Verdict, now_unix_ms: i64) -> i32 {
    if verdict.ends_at_unix_ms > now_unix_ms {
        i32::try_from((verdict.ends_at_unix_ms - now_unix_ms) / 1000).unwrap_or(0)
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::policy::v1::{BlockAction, ResponseStep};

    #[test]
    fn delay_covers_instead_of_quitting() {
        let verdict = Verdict {
            decision: i32::from(Decision::Friction),
            step: Some(ResponseStep {
                action: Some(response_step::Action::Delay(
                    lockin_proto::policy::v1::DelayAction {
                        seconds: 30,
                        ..Default::default()
                    },
                )),
                ..ResponseStep::default()
            }),
            ends_at_unix_ms: 40_000,
            ..Verdict::default()
        };
        match response_for(&verdict, "com.google.chrome", 10_000).effect {
            WindowEffect::Cover { countdown_seconds } => assert_eq!(countdown_seconds, 30),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn dismiss_block_closes() {
        let verdict = Verdict {
            decision: i32::from(Decision::Block),
            step: Some(ResponseStep {
                action: Some(response_step::Action::Block(BlockAction {
                    dismiss: true,
                    ..BlockAction::default()
                })),
                ..ResponseStep::default()
            }),
            ..Verdict::default()
        };
        assert_eq!(
            response_for(&verdict, "com.hnc.Discord", 1).effect,
            WindowEffect::Close
        );
    }
}
