use lockin_proto::policy::v1::{Decision, EvalContext};

use super::{
    CompiledBundle, FrameFate, FrameVerdict, FrameWatch, PictureScore, ScreenCategory,
    SettledFrame, TextRecognizer, TextScore, cascade, category_bundle,
};

const NAME: &str = "gambling";
const MARGIN: f32 = 0.05;
const HASH_LINE: f32 = 0.98;
const EXAMPLE: u64 = 0;
const APP: &str = "dev.someone.canvas";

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
    skip: u32,
    ran_model: bool,
    model_budget: i64,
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
        skip: 0,
        ran_model: false,
        model_budget: 0,
    }
}

fn feed(shot: &Shot<'_>) -> (FrameVerdict, u32) {
    let categories = [ScreenCategory {
        name: NAME,
        examples: shot.examples,
        cutoff: shot.cutoff,
    }];
    let watch = FrameWatch {
        categories: &categories,
        ocr_margin: MARGIN,
        skip_hash_distance: shot.skip,
        hash_cutoff: shot.hash_cutoff,
        model_frame_budget_ms: shot.model_budget,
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
        ran_model: shot.ran_model,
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
    (verdict, recognizer.calls)
}

#[test]
fn category_cutoff_blocks_from_both_sides() {
    let at = feed(&shot(0.8, 0.8));
    assert_eq!(at.0.fate, FrameFate::Decided);
    assert_eq!(at.0.decision, Decision::Block);
    assert_eq!(at.0.flow_id, NAME);
    assert_eq!(at.1, 0);

    let over = feed(&shot(0.8, 0.91));
    assert_eq!(over.0.decision, Decision::Block);
    assert_eq!(over.1, 0);

    let under = feed(&shot(0.8, 0.2));
    assert_eq!(under.0.fate, FrameFate::Decided);
    assert_eq!(under.0.decision, Decision::Allow);
    assert_eq!(under.0.flow_id, "");
    assert_eq!(under.1, 0);
}

#[test]
fn unchanged_hash_is_dropped_and_hash_cutoff_is_its_own_line() {
    let mut same = shot(0.8, 1.0);
    same.examples = &[EXAMPLE];
    same.hash_cutoff = HASH_LINE;
    same.phash = EXAMPLE;
    same.previous = Some(EXAMPLE);
    let dropped = feed(&same);
    assert_eq!(dropped.0.fate, FrameFate::Dropped);
    assert_ne!(dropped.0.decision, Decision::Block);
    assert_ne!(dropped.0.decision, Decision::Allow);
    assert_eq!(dropped.1, 0);

    let mut one_bit = shot(0.99, 0.1);
    one_bit.examples = &[EXAMPLE];
    one_bit.hash_cutoff = HASH_LINE;
    one_bit.phash = 1;
    one_bit.previous = Some(u64::MAX);
    let hit = feed(&one_bit);
    assert_eq!(hit.0.fate, FrameFate::Decided);
    assert_eq!(hit.0.decision, Decision::Block);
    assert_eq!(hit.0.flow_id, NAME);
    assert_eq!(hit.1, 0);

    let mut two_bits = shot(0.8, 0.1);
    two_bits.examples = &[EXAMPLE];
    two_bits.hash_cutoff = HASH_LINE;
    two_bits.phash = 3;
    two_bits.previous = Some(u64::MAX);
    let miss = feed(&two_bits);
    assert_eq!(miss.0.decision, Decision::Allow);
    assert_eq!(miss.1, 0);
}

#[test]
fn near_hash_within_skip_distance_is_dropped() {
    let mut near = shot(0.8, 1.0);
    near.examples = &[EXAMPLE];
    near.hash_cutoff = HASH_LINE;
    near.phash = 1;
    near.previous = Some(EXAMPLE);
    near.skip = 1;
    let verdict = feed(&near);
    assert_eq!(verdict.0.fate, FrameFate::Dropped);
    assert_eq!(verdict.1, 0);
}

#[test]
fn ocr_runs_only_near_the_line_and_text_uses_the_cutoff() {
    let mut far = shot(0.8, 0.2);
    far.text = Some(1.0);
    let far = feed(&far);
    assert_eq!(far.1, 0);
    assert_eq!(far.0.decision, Decision::Allow);

    let mut over = shot(0.8, 0.76);
    over.text = Some(0.81);
    let over = feed(&over);
    assert_eq!(over.1, 1);
    assert_eq!(over.0.decision, Decision::Block);
    assert_eq!(over.0.flow_id, NAME);

    let mut under = shot(0.8, 0.76);
    under.text = Some(0.79);
    let under = feed(&under);
    assert_eq!(under.1, 1);
    assert_eq!(under.0.decision, Decision::Allow);

    let mut exact = shot(0.8, 0.76);
    exact.text = Some(0.8);
    let exact = feed(&exact);
    assert_eq!(exact.1, 1);
    assert_eq!(exact.0.decision, Decision::Block);
}

#[test]
fn a_slow_frame_is_judged_on_its_scores() {
    let mut inside = shot(0.8, 0.2);
    inside.captured = 1_000;
    inside.finished = 1_149;
    inside.text = Some(1.0);
    let inside = feed(&inside);
    assert_eq!(inside.0.fate, FrameFate::Decided);
    assert_eq!(inside.0.decision, Decision::Allow);
    assert_eq!(inside.0.elapsed_ms, 149);
    assert_eq!(inside.1, 0);

    let mut still_blocks = shot(0.8, 1.0);
    still_blocks.captured = 1_000;
    still_blocks.finished = 1_149;
    let still_blocks = feed(&still_blocks);
    assert_eq!(still_blocks.0.fate, FrameFate::Decided);
    assert_eq!(still_blocks.0.decision, Decision::Block);
    assert_eq!(still_blocks.0.flow_id, NAME);

    let mut on_the_old_line = shot(0.8, 0.76);
    on_the_old_line.captured = 1_000;
    on_the_old_line.finished = 1_150;
    on_the_old_line.text = Some(1.0);
    let on_the_old_line = feed(&on_the_old_line);
    assert_eq!(on_the_old_line.0.fate, FrameFate::Decided);
    assert_eq!(on_the_old_line.0.decision, Decision::Block);
    assert_eq!(on_the_old_line.0.flow_id, NAME);
    assert_eq!(on_the_old_line.0.elapsed_ms, 150);
    assert_eq!(on_the_old_line.1, 1);

    let mut over = shot(0.8, 1.0);
    over.captured = 1_000;
    over.finished = 1_200;
    let over = feed(&over);
    assert_eq!(over.0.fate, FrameFate::Decided);
    assert_eq!(over.0.decision, Decision::Block);
    assert_eq!(over.0.flow_id, NAME);
    assert_eq!(over.0.elapsed_ms, 200);

    let mut backwards = shot(0.8, 0.2);
    backwards.captured = 50;
    backwards.finished = 10;
    let backwards = feed(&backwards);
    assert_eq!(backwards.0.fate, FrameFate::Decided);
    assert_eq!(backwards.0.decision, Decision::Allow);
    assert_eq!(backwards.0.elapsed_ms, 0);
}

#[test]
fn model_frame_budget_does_not_change_the_verdict() {
    let mut no_model = shot(0.8, 0.2);
    no_model.captured = 1_000;
    no_model.finished = 1_150;
    no_model.model_budget = 200;
    let no_model = feed(&no_model);
    assert_eq!(no_model.0.fate, FrameFate::Decided);
    assert_eq!(no_model.0.decision, Decision::Allow);
    assert_eq!(no_model.0.elapsed_ms, 150);

    let mut inside = shot(0.8, 0.2);
    inside.captured = 1_000;
    inside.finished = 1_149;
    inside.ran_model = true;
    let inside = feed(&inside);
    assert_eq!(inside.0.fate, FrameFate::Decided);
    assert_eq!(inside.0.decision, Decision::Allow);
    assert_eq!(inside.0.elapsed_ms, 149);

    let mut on_default = shot(0.8, 0.2);
    on_default.captured = 1_000;
    on_default.finished = 1_150;
    on_default.ran_model = true;
    let on_default = feed(&on_default);
    assert_eq!(on_default.0.fate, FrameFate::Decided);
    assert_eq!(on_default.0.decision, Decision::Allow);
    assert_eq!(on_default.0.elapsed_ms, 150);

    let mut wider = shot(0.8, 0.2);
    wider.captured = 1_000;
    wider.finished = 1_150;
    wider.ran_model = true;
    wider.model_budget = 200;
    let wider = feed(&wider);
    assert_eq!(wider.0.fate, FrameFate::Decided);
    assert_eq!(wider.0.decision, Decision::Allow);
    assert_eq!(wider.0.elapsed_ms, 150);

    let mut over_model = shot(0.8, 1.0);
    over_model.captured = 1_000;
    over_model.finished = 1_200;
    over_model.ran_model = true;
    over_model.model_budget = 200;
    let over_model = feed(&over_model);
    assert_eq!(over_model.0.fate, FrameFate::Decided);
    assert_eq!(over_model.0.decision, Decision::Block);
    assert_eq!(over_model.0.flow_id, NAME);
    assert_eq!(over_model.0.elapsed_ms, 200);
}

#[test]
fn a_slow_score_is_still_a_score() {
    let mut slow_hit = shot(0.8, 1.0);
    slow_hit.captured = 1_000;
    slow_hit.finished = 1_000 + 4_000;
    slow_hit.ran_model = true;
    let slow_hit = feed(&slow_hit);
    assert_eq!(slow_hit.0.fate, FrameFate::Decided);
    assert_eq!(slow_hit.0.decision, Decision::Block);
    assert_eq!(slow_hit.0.flow_id, NAME);
    assert_eq!(slow_hit.0.elapsed_ms, 4_000);

    let mut slow_miss = shot(0.8, 0.2);
    slow_miss.captured = 1_000;
    slow_miss.finished = 1_000 + 4_000;
    slow_miss.ran_model = true;
    let slow_miss = feed(&slow_miss);
    assert_eq!(slow_miss.0.fate, FrameFate::Decided);
    assert_eq!(slow_miss.0.decision, Decision::Allow);
    assert_eq!(slow_miss.0.flow_id, "");
    assert_eq!(slow_miss.0.elapsed_ms, 4_000);

    let mut no_model = shot(0.8, 1.0);
    no_model.captured = 1_000;
    no_model.finished = 1_000 + 4_000;
    let no_model = feed(&no_model);
    assert_eq!(no_model.0.fate, FrameFate::Decided);
    assert_eq!(no_model.0.decision, Decision::Block);
    assert_eq!(no_model.0.flow_id, NAME);
    assert_eq!(no_model.0.elapsed_ms, 4_000);
}

#[test]
fn cascade_ignores_non_screen_watch_app_rules_on_clean_frames() {
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{
        BlockAction, Flow, ResponseLadder, ResponseStep, response_step,
    };

    let categories = [ScreenCategory {
        name: NAME,
        examples: &[],
        cutoff: 0.75,
    }];
    let mut bundle = category_bundle(&categories);
    bundle.flows.push(Flow {
        id: "browser-app-rule".into(),
        enabled: true,
        screen_watch: false,
        selects: vec![SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app_list".into(),
            key: "browsers".into(),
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
    let compiled = CompiledBundle::compile(bundle);
    let watch = FrameWatch {
        categories: &categories,
        ocr_margin: 0.05,
        skip_hash_distance: 2,
        hash_cutoff: 0.95,
        model_frame_budget_ms: 0,
    };
    let clean_pictures = [PictureScore {
        category_id: NAME,
        score: 0.02,
    }];
    let frame = SettledFrame {
        app_id: "zen",
        phash: 0x1234,
        previous_phash: None,
        pictures: &clean_pictures,
        captured_unix_ms: 1_000,
        finished_unix_ms: 1_050,
        ran_model: true,
    };
    let mut text = crate::NoText;
    let verdict = cascade(
        &compiled,
        &EvalContext::default(),
        &watch,
        &frame,
        &mut text,
    );
    assert_eq!(verdict.fate, FrameFate::Decided);
    assert_eq!(verdict.decision, Decision::Allow);
    assert_eq!(verdict.flow_id, "");
}
