use std::fs;
use std::path::Path;

use lockin_phone_ui::{pack_selectors, resolve_surface_action};
use lockin_policy::evaluate;
use lockin_proto::extension::v1::{InstalledExtension, SelectorRef};
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Flow, HideSurfaceAction, RedirectAction,
    ResponseLadder, ResponseStep, SelectorHit, event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;
use serde::Deserialize;

use crate::error::HarnessError;

use super::{ParsedWindow, ReplayCase, load_social_app_extension, parse_window, recorded};

#[derive(Debug, Deserialize)]
struct SocialAppExpect {
    extension_id: String,
    package: String,
    decision: String,
    #[serde(default)]
    surface: String,
    #[serde(default)]
    expected_matches: Vec<String>,
    #[serde(default)]
    forbidden_matches: Vec<String>,
    #[serde(default)]
    expected_hide_surface: String,
    #[serde(default)]
    expected_redirect_target: String,
}

pub(crate) fn is_social_app_case(text: &str) -> bool {
    toml::from_str::<toml::Value>(text)
        .ok()
        .and_then(|value| {
            value
                .get("kind")
                .and_then(toml::Value::as_str)
                .map(|kind| kind == "social_app")
        })
        .unwrap_or(false)
}

pub(crate) fn social_app_replay(
    root: &Path,
    dir: &Path,
    id: &str,
    expect_text: &str,
) -> Result<ReplayCase, HarnessError> {
    let expect: SocialAppExpect = toml::from_str(expect_text)
        .map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    let xml = fs::read_to_string(dir.join("window.xml"))
        .map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    let window =
        parse_window(&xml).map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    let installed = load_social_app_extension(root, &expect.extension_id)?;

    let bundle = social_block_bundle(&installed, &expect);

    let selectors = pack_selectors(
        &bundle,
        &expect.package,
        &window.activity,
        &window.nodes,
        "",
        |_, _| false,
        &[],
    );
    let matched_keys: Vec<String> = selectors.iter().map(|sel| sel.key.clone()).collect();

    let missing_expected: Vec<&str> = expect
        .expected_matches
        .iter()
        .filter(|key| !matched_keys.contains(*key))
        .map(String::as_str)
        .collect();
    let hit_forbidden: Vec<&str> = expect
        .forbidden_matches
        .iter()
        .filter(|key| matched_keys.contains(*key))
        .map(String::as_str)
        .collect();

    let event = Event {
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors,
            app_id: expect.package.clone(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    let verdict = evaluate(&bundle, &EvalContext::default(), &event);
    let got_decision = if verdict.decision() == Decision::Block {
        "block".to_owned()
    } else {
        "allow".to_owned()
    };

    let mut checks_ok = missing_expected.is_empty() && hit_forbidden.is_empty();
    if !expect.expected_hide_surface.is_empty()
        && !verify_social_hide(&installed, &expect, &window, &event)
    {
        checks_ok = false;
    }
    if !expect.expected_redirect_target.is_empty()
        && !expect.surface.is_empty()
        && !verify_social_redirect(&installed, &expect, &window, &event)
    {
        checks_ok = false;
    }

    let got_surface = if checks_ok {
        if verdict.decision() == Decision::Block {
            expect.surface.clone()
        } else {
            String::new()
        }
    } else {
        format!("matched={matched_keys:?} missing={missing_expected:?} forbidden={hit_forbidden:?}")
    };
    let expected_flow = if expect.decision == "block" {
        expect.surface.clone()
    } else {
        String::new()
    };
    let expected_surface = if expect.decision == "block" {
        expect.surface
    } else {
        String::new()
    };
    Ok(recorded(
        id,
        expect.decision,
        expected_flow,
        expected_surface,
        (got_decision, verdict.flow_id, got_surface),
        checks_ok,
    ))
}

fn social_block_bundle(installed: &InstalledExtension, expect: &SocialAppExpect) -> PolicyBundle {
    let mut flows = Vec::new();
    if !expect.surface.is_empty() {
        flows.push(Flow {
            id: expect.surface.clone(),
            enabled: true,
            selects: vec![SelectorRef {
                extension_id: expect.extension_id.clone(),
                kind: "surface".to_owned(),
                key: expect.surface.clone(),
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
        });
    }
    PolicyBundle {
        extensions: vec![installed.clone()],
        flows,
        ..PolicyBundle::default()
    }
}

fn verify_social_hide(
    installed: &InstalledExtension,
    expect: &SocialAppExpect,
    window: &ParsedWindow,
    event: &Event,
) -> bool {
    let hide_bundle = PolicyBundle {
        extensions: vec![installed.clone()],
        flows: vec![Flow {
            id: "hide-check".to_owned(),
            enabled: true,
            selects: vec![SelectorRef {
                extension_id: expect.extension_id.clone(),
                kind: "surface".to_owned(),
                key: expect.expected_hide_surface.clone(),
                ..SelectorRef::default()
            }],
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::HideSurface(
                        HideSurfaceAction::default(),
                    )),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    };
    let hide_verdict = evaluate(&hide_bundle, &EvalContext::default(), event);
    let plan = resolve_surface_action(
        &hide_bundle,
        &expect.package,
        &window.activity,
        &window.nodes,
        &hide_verdict,
    );
    !plan.hide_rects.is_empty()
}

fn verify_social_redirect(
    installed: &InstalledExtension,
    expect: &SocialAppExpect,
    window: &ParsedWindow,
    event: &Event,
) -> bool {
    let redir_bundle = PolicyBundle {
        extensions: vec![installed.clone()],
        flows: vec![Flow {
            id: "redirect-check".to_owned(),
            enabled: true,
            selects: vec![SelectorRef {
                extension_id: expect.extension_id.clone(),
                kind: "surface".to_owned(),
                key: expect.surface.clone(),
                ..SelectorRef::default()
            }],
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Redirect(RedirectAction {
                        target: Some(SelectorRef {
                            extension_id: expect.extension_id.clone(),
                            kind: "surface".to_owned(),
                            key: expect.expected_redirect_target.clone(),
                            ..SelectorRef::default()
                        }),
                    })),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    };
    let redir_verdict = evaluate(&redir_bundle, &EvalContext::default(), event);
    let plan = resolve_surface_action(
        &redir_bundle,
        &expect.package,
        &window.activity,
        &window.nodes,
        &redir_verdict,
    );
    !plan.redirect_view_ids.is_empty() || plan.redirect_back
}
