//! Policy bundle the enforcer reads while a guest file is on screen.
//! `FalconsAI` hides at 0.5. Five-class hides above 0.75. Clip prompts stay as they are.

use lockin_proto::detect::v1::{Category, CategorySet, ScreenWatchPolicy};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, Explanation, Flow, ResponseLadder, ResponseStep, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;
use lockin_vision::builtin_categories;
use prost::Message;

const DETECT: &str = "lockin.builtin.detect";
const EXEMPT: &str = "com.instagram.android";
const NSFW_LINE: f32 = 0.5;
const FIVE_LINE: f32 = 0.75;
const DEVICE_CLIP_LINE: f32 = 0.80;

pub(crate) fn adult_watch() -> Vec<u8> {
    let categories = vec![
        category("adult", NSFW_LINE, &[], &[]),
        // Cascade blocks at >= cutoff. v1's five-class test is strict >.
        category("five", f32::from_bits(FIVE_LINE.to_bits() + 1), &[], &[]),
        category("clip", DEVICE_CLIP_LINE, &[], &[]),
    ];
    encode(
        &categories,
        &[
            "Adult is blocked.",
            "Five-class is blocked.",
            "Clip is blocked.",
        ],
    )
}

pub(crate) fn clip_watch(clip_line: f32) -> Vec<u8> {
    let source = builtin_categories(NSFW_LINE, clip_line);
    let headlines: Vec<String> = source
        .iter()
        .map(|row| format!("{} is blocked.", row.id))
        .collect();
    let headline_refs: Vec<&str> = headlines.iter().map(String::as_str).collect();
    let categories = source
        .iter()
        .map(|row| category(&row.id, row.cutoff, &row.prompts, &row.negative_prompts))
        .collect::<Vec<_>>();
    encode(&categories, &headline_refs)
}

fn category(id: &str, threshold: f32, prompts: &[String], negatives: &[String]) -> Category {
    Category {
        id: id.to_owned(),
        display_name: id.to_owned(),
        prompts: prompts.to_vec(),
        negative_prompts: negatives.to_vec(),
        threshold,
        ..Category::default()
    }
}

fn encode(categories: &[Category], headlines: &[&str]) -> Vec<u8> {
    let flows = categories
        .iter()
        .zip(headlines)
        .map(|(row, headline)| flow(&row.id, headline))
        .collect();
    PolicyBundle {
        revision: 1,
        flows,
        categories: Some(CategorySet {
            categories: categories.to_vec(),
            revision: 1,
        }),
        screen_watch: Some(ScreenWatchPolicy {
            enabled: true,
            settle_ms: 200,
            scroll_sample_ms: 800,
            skip_hash_distance: 0,
            ocr_margin: 0.05,
            ..ScreenWatchPolicy::default()
        }),
        ..PolicyBundle::default()
    }
    .encode_to_vec()
}

fn flow(id: &str, headline: &str) -> Flow {
    let explanation = Explanation {
        headline: headline.to_owned(),
        detail: headline.to_owned(),
        ..Explanation::default()
    };
    Flow {
        id: id.to_owned(),
        title: id.to_owned(),
        summary: headline.to_owned(),
        enabled: true,
        selects: vec![SelectorRef {
            extension_id: DETECT.to_owned(),
            kind: "category".to_owned(),
            key: id.to_owned(),
            ..SelectorRef::default()
        }],
        exceptions: vec![SelectorRef {
            extension_id: "lockin.builtin.apps".to_owned(),
            kind: "app".to_owned(),
            key: EXEMPT.to_owned(),
            ..SelectorRef::default()
        }],
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(BlockAction::default())),
                explanation: Some(explanation.clone()),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        explanation: Some(explanation),
        ..Flow::default()
    }
}
