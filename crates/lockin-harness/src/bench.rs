//! Host timings printed by every `check` and `run`. No device.
//!
//! The bundle is compiled once, outside the samples. The 1 ms budget is that per-event path.
//! A slow row is printed. It does not fail the lint.

use std::fmt::Write;

use lockin_policy::{
    CompiledBundle, FrameFate, FrameWatch, NoText, PictureScore, ScreenCategory, SettledFrame,
    cascade, category_bundle,
};
use lockin_proto::extension::v1::{
    ExtensionManifest, InstalledExtension, SelectorMatch, SelectorRef, SelectorSpec,
};
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Flow, ResponseLadder, ResponseStep, SelectorHit,
    event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::stats::percentile;

const APPS: &str = "lockin.builtin.apps";
const WEB: &str = "lockin.builtin.web";
const APP_FLOWS: usize = 50;
const DOMAIN_FLOWS: usize = 400;
pub(crate) const SAMPLES: usize = 100;
pub(crate) const WARMUP: usize = 5;

pub const EVALUATE_BUDGET_MS: f64 = 1.0;

#[derive(Debug, Clone, PartialEq)]
pub struct BenchLine {
    pub name: &'static str,
    pub p50_ms: Option<f64>,
    pub p99_ms: Option<f64>,
    pub budget: &'static str,
    pub state: &'static str,
}

#[must_use]
pub fn host_lines() -> Vec<BenchLine> {
    let compiled = CompiledBundle::compile(large_bundle());
    let ctx = EvalContext::default();
    let app = Event {
        at_unix_ms: 0,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: vec![selector(APPS, "app", "com.blocked.49")],
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    let domain = Event {
        at_unix_ms: 0,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: vec![selector(WEB, "host", "a.blocked399.example")],
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    vec![
        time_row("evaluate app", &compiled, &ctx, &app),
        time_row("evaluate domain", &compiled, &ctx, &domain),
        crate::netbench::dns_row(),
        frame_row(),
        crate::netbench::vpn_row(),
    ]
}

#[must_use]
pub fn render_host_bench(lines: &[BenchLine]) -> String {
    let mut out = String::from("bench\n");
    for line in lines {
        if line.budget.ends_with('%') {
            match line.p50_ms {
                Some(median) => {
                    let _ = writeln!(
                        out,
                        "  {:<20} median {:>5.1}%   budget {:<8} {}",
                        line.name,
                        median * 100.0,
                        line.budget,
                        line.state
                    );
                }
                None => {
                    let _ = writeln!(
                        out,
                        "  {:<20} median {:>5}    budget {:<8} {}",
                        line.name, "-", line.budget, line.state
                    );
                }
            }
            continue;
        }
        match (line.p50_ms, line.p99_ms) {
            (Some(p50), Some(p99)) => {
                let _ = writeln!(
                    out,
                    "  {:<20} p50 {p50:8.3} ms   p99 {p99:8.3} ms   budget {:<8} {}",
                    line.name, line.budget, line.state
                );
            }
            _ => {
                let _ = writeln!(
                    out,
                    "  {:<20} p50 {:>8}      p99 {:>8}      budget {:<8} {}",
                    line.name, "-", "-", line.budget, line.state
                );
            }
        }
    }
    out
}

fn time_row(
    name: &'static str,
    rules: &CompiledBundle,
    ctx: &EvalContext,
    event: &Event,
) -> BenchLine {
    for _ in 0..WARMUP {
        let verdict = rules.evaluate(ctx, event);
        if verdict.decision() != Decision::Block {
            return BenchLine {
                name,
                p50_ms: None,
                p99_ms: None,
                budget: "1 ms",
                state: "bench broken",
            };
        }
    }
    let mut samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let started = std::time::Instant::now();
        let verdict = rules.evaluate(ctx, event);
        let elapsed = started.elapsed().as_secs_f64() * 1_000.0;
        if verdict.decision() != Decision::Block {
            return BenchLine {
                name,
                p50_ms: None,
                p99_ms: None,
                budget: "1 ms",
                state: "bench broken",
            };
        }
        samples.push(elapsed);
    }
    let p99 = percentile(&samples, 99);
    let state = match p99 {
        Some(value) if value > EVALUATE_BUDGET_MS => "over",
        Some(_) => "ok",
        None => "bench broken",
    };
    BenchLine {
        name,
        p50_ms: percentile(&samples, 50),
        p99_ms: p99,
        budget: "1 ms",
        state,
    }
}

fn frame_row() -> BenchLine {
    let categories = [ScreenCategory {
        name: "gambling",
        examples: &[],
        cutoff: 0.8,
    }];
    let watch = FrameWatch {
        categories: &categories,
        ocr_margin: 0.05,
        skip_hash_distance: 0,
        hash_cutoff: 0.98,
        model_frame_budget_ms: 0,
    };
    let rules = CompiledBundle::compile(category_bundle(&categories));
    let ctx = EvalContext::default();
    let pictures = [PictureScore {
        category_id: "gambling",
        score: 1.0,
    }];
    let frame = SettledFrame {
        app_id: "dev.someone.canvas",
        phash: 1,
        previous_phash: None,
        pictures: &pictures,
        captured_unix_ms: 0,
        finished_unix_ms: 1,
        ran_model: false,
    };
    let mut text = NoText;
    for _ in 0..WARMUP {
        let verdict = cascade(&rules, &ctx, &watch, &frame, &mut text);
        if verdict.decision != Decision::Block || verdict.fate != FrameFate::Decided {
            return frame_broken();
        }
    }
    let mut samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let started = std::time::Instant::now();
        let verdict = cascade(&rules, &ctx, &watch, &frame, &mut text);
        let elapsed = started.elapsed().as_secs_f64() * 1_000.0;
        if verdict.decision != Decision::Block || verdict.fate != FrameFate::Decided {
            return frame_broken();
        }
        samples.push(elapsed);
    }
    let p99 = percentile(&samples, 99);
    let state = match p99 {
        Some(value) if value > 150.0 => "over",
        Some(_) => "ok",
        None => "bench broken",
    };
    BenchLine {
        name: "frame to verdict",
        p50_ms: percentile(&samples, 50),
        p99_ms: p99,
        budget: "150 ms",
        state,
    }
}

fn frame_broken() -> BenchLine {
    BenchLine {
        name: "frame to verdict",
        p50_ms: None,
        p99_ms: None,
        budget: "150 ms",
        state: "bench broken",
    }
}

fn large_bundle() -> PolicyBundle {
    let mut flows = Vec::with_capacity(APP_FLOWS + DOMAIN_FLOWS);
    for index in 0..APP_FLOWS {
        flows.push(block_flow(
            &format!("app-{index:03}"),
            selector(APPS, "app", &format!("com.blocked.{index}")),
        ));
    }
    for index in 0..DOMAIN_FLOWS {
        flows.push(block_flow(
            &format!("host-{index:03}"),
            selector(WEB, "host", &format!("blocked{index}.example")),
        ));
    }
    PolicyBundle {
        flows,
        extensions: vec![
            installed(APPS, "app", SelectorMatch::Exact),
            installed(WEB, "host", SelectorMatch::DomainSuffix),
        ],
        ..PolicyBundle::default()
    }
}

fn block_flow(id: &str, target: SelectorRef) -> Flow {
    Flow {
        id: id.to_owned(),
        enabled: true,
        selects: vec![target],
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(BlockAction::default())),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn installed(id: &str, kind: &str, style: SelectorMatch) -> InstalledExtension {
    InstalledExtension {
        enabled: true,
        manifest: Some(ExtensionManifest {
            id: id.to_owned(),
            selectors: vec![SelectorSpec {
                kind: kind.to_owned(),
                r#match: i32::from(style),
                ..SelectorSpec::default()
            }],
            ..ExtensionManifest::default()
        }),
        ..InstalledExtension::default()
    }
}

fn selector(extension_id: &str, kind: &str, key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: extension_id.to_owned(),
        kind: kind.to_owned(),
        key: key.to_owned(),
        ..SelectorRef::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_bench_times_a_block_and_marks_what_is_missing() {
        let lines = host_lines();
        let app = lines
            .iter()
            .find(|line| line.name == "evaluate app")
            .unwrap();
        let domain = lines
            .iter()
            .find(|line| line.name == "evaluate domain")
            .unwrap();
        assert!(app.p99_ms.is_some(), "{}", app.state);
        assert!(domain.p99_ms.is_some(), "{}", domain.state);
        let frame = lines
            .iter()
            .find(|line| line.name == "frame to verdict")
            .unwrap();
        assert!(frame.p99_ms.is_some(), "{}", frame.state);
        assert_ne!(frame.state, "not built");
        assert_ne!(frame.state, "bench broken");
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.state == "not built")
                .count(),
            0
        );
        let rendered = render_host_bench(&lines);
        assert!(rendered.contains("evaluate app"));
        assert!(rendered.contains("frame to verdict"));
        assert!(rendered.contains("150 ms"));
        assert!(rendered.contains("dns verdict"));
        assert!(rendered.contains("vpn throughput"));
    }
}
