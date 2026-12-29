//! Copy the block screen draws.
//!
//! `BlockMoment` is the screen. The string is the verdict explanation (headline,
//! detail, then next) and the intention the user wrote for the flow. A blank
//! line is left out. There is no fallback sentence. A verdict that is not a
//! block has no overlay copy, which does not decide whether a block is showing.

use lockin_proto::moment::v1::BlockMoment;
use lockin_proto::policy::v1::Decision;

/// Overlay text for one block moment.
///
/// Empty when the moment has no verdict, or the verdict is not a block.
#[must_use]
pub fn overlay_text(moment: &BlockMoment) -> String {
    let Some(verdict) = moment.verdict.as_ref() else {
        return String::new();
    };
    if verdict.decision() != Decision::Block {
        return String::new();
    }
    let mut lines = Vec::new();
    if let Some(explanation) = verdict.explanation.as_ref() {
        push(&mut lines, &explanation.headline);
        push(&mut lines, &explanation.detail);
        push(&mut lines, &explanation.next);
    }
    if let Some(intention) = verdict.intention.as_ref() {
        push(&mut lines, &intention.instead);
    }
    lines.join("\n")
}

fn push(lines: &mut Vec<String>, line: &str) {
    if !line.trim().is_empty() {
        lines.push(line.to_owned());
    }
}
