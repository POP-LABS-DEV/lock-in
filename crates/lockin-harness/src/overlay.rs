//! Host case for overlay copy. `just harness check` runs it. No device.
//!
//! `overlay-copy` evaluates blocks and reads [`overlay_text`]. The overlay
//! string is that verdict's explanation. A second explanation is a different
//! string. A block with no explanation does not get one fixed sentence. The
//! intention on the block moment is shown with the explanation.

use lockin_policy::{evaluate, overlay_text};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::moment::v1::BlockMoment;
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Explanation, Flow, Intention, ResponseLadder,
    ResponseStep, SelectorHit, Verdict, event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::model::Vector;

const HOST_IDS: &[&str] = &["overlay-copy"];

const FIXED: &str = "Instagram is blocked.";
const APP: &str = "com.example.reading";
const APPS: &str = "lockin.builtin.apps";

struct Line {
    id: &'static str,
    ok: bool,
    detail: String,
}

struct Shown {
    verdict: Verdict,
    text: String,
}

/// Runs the host overlay case and prints one line.
///
/// A mismatch fails the check.
#[must_use]
pub(crate) fn overlay_failed() -> bool {
    let ran = rows();
    println!("overlay");
    let drifted =
        ran.len() != HOST_IDS.len() || ran.iter().zip(HOST_IDS).any(|(row, id)| row.id != *id);
    if drifted {
        println!("  case ids do not match the host id list");
    }
    let mut failed = drifted;
    for row in &ran {
        let mark = if row.ok { "ok" } else { "mismatch" };
        if !row.ok {
            failed = true;
        }
        println!("  {:<20} {mark}", row.id);
        if !row.ok {
            for detail in row.detail.lines() {
                println!("    {detail}");
            }
        }
    }
    failed
}

#[must_use]
pub(crate) fn is_host_id(id: &str) -> bool {
    HOST_IDS.contains(&id)
}

/// Covered vector for the host case. A device scenario is not required.
#[must_use]
pub(crate) fn registry_problems(vectors: &[Vector]) -> Vec<String> {
    HOST_IDS
        .iter()
        .filter_map(|id| vector_problem(vectors, id))
        .collect()
}

fn vector_problem(vectors: &[Vector], id: &str) -> Option<String> {
    let Some(vector) = vectors.iter().find(|vector| vector.id == id) else {
        return Some(format!("overlay host case {id} has no vector"));
    };
    let listed = vector.scenarios.iter().any(|scenario| scenario == id);
    if vector.status == "covered" && listed {
        None
    } else {
        Some(format!(
            "vector {id} is not a covered host overlay scenario"
        ))
    }
}

fn rows() -> Vec<Line> {
    vec![overlay_copy()]
}

fn overlay_copy() -> Line {
    let mut misses = Vec::new();
    let chapter = shown(
        Some(explanation(
            "Read a chapter.",
            "The book is on the desk.",
            "Opens again at 7:00 am.",
        )),
        None,
    );
    let walk = shown(Some(explanation("Walk the dog.", "", "")), None);
    let intention = shown(
        Some(explanation("Read a chapter.", "", "")),
        Some("Open the notebook."),
    );
    let bare = shown(None, None);

    expect_block(&mut misses, "chapter", &chapter.verdict);
    expect_block(&mut misses, "walk", &walk.verdict);
    expect_block(&mut misses, "intention", &intention.verdict);
    expect_block(&mut misses, "bare", &bare.verdict);
    expect_text(
        &mut misses,
        "chapter",
        &chapter,
        "Read a chapter.\nThe book is on the desk.\nOpens again at 7:00 am.",
    );
    expect_text(&mut misses, "walk", &walk, "Walk the dog.");
    expect_text(
        &mut misses,
        "intention",
        &intention,
        "Read a chapter.\nOpen the notebook.",
    );
    expect_text(&mut misses, "bare", &bare, "");
    if chapter.text == walk.text {
        misses.push("one sentence for every block".to_owned());
    }
    if chapter.text == FIXED || walk.text == FIXED || bare.text == FIXED {
        misses.push(format!("fixed sentence {FIXED:?}"));
    }
    line("overlay-copy", &misses)
}

fn expect_block(misses: &mut Vec<String>, label: &str, verdict: &Verdict) {
    if verdict.decision() == Decision::Block {
        return;
    }
    misses.push(format!(
        "{label}: decision {}",
        decision_name(verdict.decision())
    ));
}

fn expect_text(misses: &mut Vec<String>, label: &str, shown: &Shown, want: &str) {
    let headline = shown
        .verdict
        .explanation
        .as_ref()
        .map_or("", |item| item.headline.as_str());
    if shown.text == want {
        return;
    }
    misses.push(format!(
        "{label}: overlay {:?} verdict headline {headline:?}, expected {want:?}",
        shown.text
    ));
}

fn shown(step: Option<Explanation>, instead: Option<&str>) -> Shown {
    let verdict = evaluate(&bundle(step, instead), &context(), &hit());
    let text = overlay_text(&BlockMoment {
        verdict: Some(verdict.clone()),
        ..BlockMoment::default()
    });
    Shown { verdict, text }
}

fn bundle(step: Option<Explanation>, instead: Option<&str>) -> PolicyBundle {
    PolicyBundle {
        flows: vec![block_flow(step, instead)],
        ..PolicyBundle::default()
    }
}

fn block_flow(step: Option<Explanation>, instead: Option<&str>) -> Flow {
    let flow_explanation = step.as_ref().map(|_| Explanation {
        headline: FIXED.to_owned(),
        ..Explanation::default()
    });
    Flow {
        id: "block".to_owned(),
        enabled: true,
        selects: vec![selector()],
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(BlockAction::default())),
                explanation: step,
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        explanation: flow_explanation,
        intention: instead.map(|text| Intention {
            instead: text.to_owned(),
            ..Intention::default()
        }),
        ..Flow::default()
    }
}

fn explanation(headline: &str, detail: &str, next: &str) -> Explanation {
    Explanation {
        headline: headline.to_owned(),
        detail: detail.to_owned(),
        next: next.to_owned(),
    }
}

fn selector() -> SelectorRef {
    SelectorRef {
        extension_id: APPS.to_owned(),
        kind: "app".to_owned(),
        key: APP.to_owned(),
        ..SelectorRef::default()
    }
}

fn hit() -> Event {
    Event {
        at_unix_ms: 1,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: vec![selector()],
            app_id: APP.to_owned(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn context() -> EvalContext {
    EvalContext {
        now_unix_ms: 1,
        ..EvalContext::default()
    }
}

fn line(id: &'static str, misses: &[String]) -> Line {
    Line {
        id,
        ok: misses.is_empty(),
        detail: misses.join("\n"),
    }
}

const fn decision_name(decision: Decision) -> &'static str {
    match decision {
        Decision::Allow => "allow",
        Decision::Warn => "warn",
        Decision::Friction => "friction",
        Decision::Block => "block",
        Decision::Unspecified => "unspecified",
    }
}

#[cfg(test)]
mod tests {
    use super::{HOST_IDS, rows};

    #[test]
    fn host_overlay_case_matches() {
        let lines = rows();
        assert_eq!(
            lines
                .iter()
                .map(|line| line.id)
                .collect::<Vec<_>>()
                .as_slice(),
            HOST_IDS
        );
        let failed: Vec<_> = lines
            .iter()
            .filter(|line| !line.ok)
            .map(|line| format!("{}: {}", line.id, line.detail))
            .collect();
        assert!(failed.is_empty(), "{failed:?}");
    }
}
