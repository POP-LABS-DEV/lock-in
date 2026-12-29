//! Host screen-detection cases. `just harness check` feeds a settled frame. No device.
//!
//! Each case runs the on-phone cascade and asserts the `evaluate` verdict. There is no model
//! and no phone.

use lockin_policy::{
    CompiledBundle, FrameFate, FrameVerdict, FrameWatch, PictureScore, ScreenCategory,
    SettledFrame, TextRecognizer, TextScore, cascade, category_bundle,
};
use lockin_proto::policy::v1::{Decision, EvalContext};

use crate::model::Vector;

const NAME: &str = "gambling";
const MARGIN: f32 = 0.05;
const HASH_LINE: f32 = 0.98;
const EXAMPLE: u64 = 0;
const APP: &str = "dev.someone.canvas";

const HOST_IDS: &[&str] = &[
    "category-selector",
    "perceptual-hash",
    "ocr-threshold",
    "frame-to-verdict",
];

struct Line {
    id: &'static str,
    ok: bool,
    detail: String,
}

struct Counting {
    calls: u32,
    text: Vec<TextScore>,
}

impl TextRecognizer for Counting {
    fn recognize(&mut self) -> Vec<TextScore> {
        self.calls += 1;
        self.text.clone()
    }
}

struct Outcome {
    verdict: FrameVerdict,
    calls: u32,
}

struct Shot<'a> {
    cutoff: f32,
    examples: &'a [u64],
    hash_cutoff: f32,
    score: f32,
    phash: u64,
    previous: Option<u64>,
    captured: i64,
    finished: i64,
    text: Option<f32>,
}

fn shot(cutoff: f32, score: f32) -> Shot<'static> {
    Shot {
        cutoff,
        examples: &[],
        hash_cutoff: 1.0,
        score,
        phash: 0,
        previous: None,
        captured: 0,
        finished: 10,
        text: None,
    }
}

/// Runs the host detection cases and prints one line each.
///
/// A mismatch fails the check.
#[must_use]
pub(crate) fn detect_failed() -> bool {
    let ran = rows();
    println!("detect");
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

/// Covered vectors for the host cases. Device scenarios are not required.
#[must_use]
pub(crate) fn registry_problems(vectors: &[Vector]) -> Vec<String> {
    HOST_IDS
        .iter()
        .filter_map(|id| vector_problem(vectors, id))
        .collect()
}

fn vector_problem(vectors: &[Vector], id: &str) -> Option<String> {
    let Some(vector) = vectors.iter().find(|vector| vector.id == id) else {
        return Some(format!("detect host case {id} has no vector"));
    };
    let listed = vector.scenarios.iter().any(|scenario| scenario == id);
    if vector.status == "covered" && listed {
        None
    } else {
        Some(format!("vector {id} is not a covered host detect scenario"))
    }
}

fn rows() -> Vec<Line> {
    vec![
        category_selector(),
        perceptual_hash(),
        ocr_threshold(),
        frame_to_verdict(),
    ]
}

fn category_selector() -> Line {
    let mut misses = Vec::new();
    let at = feed(&shot(0.8, 0.8));
    expect_block(&mut misses, "at cutoff", &at);
    expect_idle(&mut misses, "at cutoff", &at);
    let over = feed(&shot(0.8, 0.91));
    expect_block(&mut misses, "over cutoff", &over);
    expect_idle(&mut misses, "over cutoff", &over);
    let under = feed(&shot(0.8, 0.2));
    expect_allow(&mut misses, "under cutoff", &under);
    expect_idle(&mut misses, "under cutoff", &under);
    line("category-selector", &misses)
}

fn perceptual_hash() -> Line {
    let mut misses = Vec::new();
    let mut same = shot(0.8, 1.0);
    same.examples = &[EXAMPLE];
    same.hash_cutoff = HASH_LINE;
    same.phash = EXAMPLE;
    same.previous = Some(EXAMPLE);
    let dropped = feed(&same);
    if dropped.verdict.fate != FrameFate::Dropped {
        misses.push(format!(
            "unchanged fate {}",
            fate_name(dropped.verdict.fate)
        ));
    }
    if dropped.verdict.decision == Decision::Block || dropped.verdict.decision == Decision::Allow {
        misses.push(format!(
            "unchanged decision {}",
            decision_name(dropped.verdict.decision)
        ));
    }
    expect_idle(&mut misses, "unchanged", &dropped);

    let mut one_bit = shot(0.99, 0.1);
    one_bit.examples = &[EXAMPLE];
    one_bit.hash_cutoff = HASH_LINE;
    one_bit.phash = 1;
    one_bit.previous = Some(u64::MAX);
    let hit = feed(&one_bit);
    expect_block(&mut misses, "hash over cutoff", &hit);
    expect_idle(&mut misses, "hash over cutoff", &hit);

    let mut two_bits = shot(0.8, 0.1);
    two_bits.examples = &[EXAMPLE];
    two_bits.hash_cutoff = HASH_LINE;
    two_bits.phash = 3;
    two_bits.previous = Some(u64::MAX);
    let miss = feed(&two_bits);
    expect_allow(&mut misses, "hash miss", &miss);
    expect_idle(&mut misses, "hash miss", &miss);
    line("perceptual-hash", &misses)
}

fn ocr_threshold() -> Line {
    let mut misses = Vec::new();
    let mut far = shot(0.8, 0.2);
    far.text = Some(1.0);
    let far = feed(&far);
    expect_allow(&mut misses, "far picture", &far);
    expect_idle(&mut misses, "far picture", &far);

    let mut over = shot(0.8, 0.76);
    over.text = Some(0.81);
    let over = feed(&over);
    expect_block(&mut misses, "text just over", &over);
    expect_ocr(&mut misses, "text just over", &over);

    let mut under = shot(0.8, 0.76);
    under.text = Some(0.79);
    let under = feed(&under);
    expect_allow(&mut misses, "text just under", &under);
    expect_ocr(&mut misses, "text just under", &under);
    line("ocr-threshold", &misses)
}

fn frame_to_verdict() -> Line {
    let mut misses = Vec::new();
    let mut inside = shot(0.8, 0.2);
    inside.captured = 1_000;
    inside.finished = 1_149;
    inside.text = Some(1.0);
    let inside = feed(&inside);
    expect_allow(&mut misses, "149 ms", &inside);
    if inside.verdict.elapsed_ms != 149 {
        misses.push(format!("149 ms recorded {}", inside.verdict.elapsed_ms));
    }
    expect_idle(&mut misses, "149 ms", &inside);

    let mut quick_block = shot(0.8, 1.0);
    quick_block.captured = 1_000;
    quick_block.finished = 1_149;
    expect_block(&mut misses, "149 ms hit", &feed(&quick_block));

    let mut on_the_old_line = shot(0.8, 0.76);
    on_the_old_line.captured = 1_000;
    on_the_old_line.finished = 1_150;
    on_the_old_line.text = Some(1.0);
    let on_the_old_line = feed(&on_the_old_line);
    expect_block(&mut misses, "150 ms", &on_the_old_line);
    expect_ocr(&mut misses, "150 ms", &on_the_old_line);
    if on_the_old_line.verdict.elapsed_ms != 150 {
        misses.push(format!(
            "150 ms recorded {}",
            on_the_old_line.verdict.elapsed_ms
        ));
    }

    let mut over = shot(0.8, 1.0);
    over.captured = 1_000;
    over.finished = 1_200;
    let over = feed(&over);
    expect_block(&mut misses, "200 ms", &over);
    if over.verdict.elapsed_ms != 200 {
        misses.push(format!("200 ms recorded {}", over.verdict.elapsed_ms));
    }
    line("frame-to-verdict", &misses)
}

fn feed(shot: &Shot<'_>) -> Outcome {
    let categories = [ScreenCategory {
        name: NAME,
        examples: shot.examples,
        cutoff: shot.cutoff,
    }];
    let watch = FrameWatch {
        categories: &categories,
        ocr_margin: MARGIN,
        skip_hash_distance: 0,
        hash_cutoff: shot.hash_cutoff,
        model_frame_budget_ms: 0,
    };
    let rules = CompiledBundle::compile(category_bundle(&categories));
    let pictures = [PictureScore {
        category_id: NAME,
        score: shot.score,
    }];
    let frame = SettledFrame {
        app_id: APP,
        phash: shot.phash,
        previous_phash: shot.previous,
        pictures: &pictures,
        captured_unix_ms: shot.captured,
        finished_unix_ms: shot.finished,
        ran_model: false,
    };
    let text = shot.text.map(|score| TextScore {
        category_id: NAME.to_owned(),
        score,
    });
    let mut recognizer = Counting {
        calls: 0,
        text: text.into_iter().collect(),
    };
    let verdict = cascade(
        &rules,
        &EvalContext::default(),
        &watch,
        &frame,
        &mut recognizer,
    );
    Outcome {
        verdict,
        calls: recognizer.calls,
    }
}

fn expect_block(misses: &mut Vec<String>, label: &str, outcome: &Outcome) {
    if outcome.verdict.fate == FrameFate::Decided
        && outcome.verdict.decision == Decision::Block
        && outcome.verdict.flow_id == NAME
    {
        return;
    }
    misses.push(format!(
        "{label}: {} {} flow {}, expected block flow {NAME}",
        fate_name(outcome.verdict.fate),
        decision_name(outcome.verdict.decision),
        shown(&outcome.verdict.flow_id),
    ));
}

fn expect_allow(misses: &mut Vec<String>, label: &str, outcome: &Outcome) {
    if outcome.verdict.fate == FrameFate::Decided
        && outcome.verdict.decision == Decision::Allow
        && outcome.verdict.flow_id.is_empty()
    {
        return;
    }
    misses.push(format!(
        "{label}: {} {} flow {}, expected allow",
        fate_name(outcome.verdict.fate),
        decision_name(outcome.verdict.decision),
        shown(&outcome.verdict.flow_id),
    ));
}

fn expect_idle(misses: &mut Vec<String>, label: &str, outcome: &Outcome) {
    if outcome.calls == 0 && !outcome.verdict.ocr_ran {
        return;
    }
    misses.push(format!(
        "{label}: ocr calls {} ran {}",
        outcome.calls, outcome.verdict.ocr_ran
    ));
}

fn expect_ocr(misses: &mut Vec<String>, label: &str, outcome: &Outcome) {
    if outcome.calls == 1 && outcome.verdict.ocr_ran {
        return;
    }
    misses.push(format!(
        "{label}: ocr calls {} ran {}",
        outcome.calls, outcome.verdict.ocr_ran
    ));
}

fn line(id: &'static str, misses: &[String]) -> Line {
    Line {
        id,
        ok: misses.is_empty(),
        detail: misses.join("\n"),
    }
}

fn decision_name(decision: Decision) -> &'static str {
    match decision {
        Decision::Allow => "allow",
        Decision::Warn => "warn",
        Decision::Friction => "friction",
        Decision::Block => "block",
        Decision::Unspecified => "unspecified",
    }
}

fn fate_name(fate: FrameFate) -> &'static str {
    match fate {
        FrameFate::Dropped => "dropped",
        FrameFate::Late => "late",
        FrameFate::Decided => "decided",
    }
}

fn shown(flow: &str) -> &str {
    if flow.is_empty() { "-" } else { flow }
}

#[cfg(test)]
mod tests {
    use super::{HOST_IDS, rows};

    #[test]
    fn host_detect_cases_match() {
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
