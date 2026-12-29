use std::fmt::Write;
use std::fs;
use std::path::Path;

use crate::model::{MarkRollup, RunSummary, ScenarioRecord};

#[must_use]
pub fn render_junit(summary: &RunSummary) -> String {
    let mut failures = 0_u64;
    let mut errors = 0_u64;
    let mut skipped = 0_u64;
    for scenario in &summary.scenarios {
        match scenario.outcome.as_str() {
            "failed" => failures += 1,
            "error" => errors += 1,
            "pending" | "blocked" => skipped += 1,
            _ => {}
        }
    }
    let mut body = String::new();
    for scenario in &summary.scenarios {
        body.push_str(&testcase(scenario));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites>\n  <testsuite name=\"lockin-harness\" tests=\"{}\" failures=\"{failures}\" errors=\"{errors}\" skipped=\"{skipped}\" time=\"{}\">\n{body}  </testsuite>\n</testsuites>\n",
        summary.scenarios.len(),
        ms_as_secs(summary.serial_equivalent_ms),
    )
}

fn testcase(scenario: &crate::model::ScenarioRecord) -> String {
    let mut body = format!(
        "    <testcase name=\"{}\" classname=\"{}\" time=\"{}\">\n      <properties>\n        <property name=\"shard\" value=\"{}\"/>\n        <property name=\"attempt\" value=\"{}\"/>\n      </properties>\n",
        escape_text(&scenario.id),
        escape_text(&scenario.class),
        ms_as_secs(scenario.duration_ms),
        scenario.shard,
        scenario.attempt,
    );
    let message = escape_text(&scenario.reason);
    match scenario.outcome.as_str() {
        "pending" => {
            let _ = writeln!(body, "      <skipped message=\"pending: {message}\"/>");
        }
        "blocked" => {
            let _ = writeln!(body, "      <skipped message=\"blocked: {message}\"/>");
        }
        "failed" => {
            let _ = writeln!(
                body,
                "      <failure message=\"{message}\">{message}</failure>"
            );
        }
        "error" => {
            let _ = writeln!(body, "      <error message=\"{message}\">{message}</error>");
        }
        _ => {}
    }
    body.push_str("    </testcase>\n");
    body
}

#[must_use]
pub fn render_html(summary: &RunSummary) -> String {
    render_report(summary, None)
}

/// Same report, with a player for each `screenrecord-*.mp4` under the run directory.
#[must_use]
pub fn render_report(summary: &RunSummary, run_dir: Option<&Path>) -> String {
    let mut rows = String::new();
    for scenario in &summary.scenarios {
        let rollup = summary.marks.iter().find(|mark| mark.id == scenario.id);
        let clips = run_dir.map_or_else(Vec::new, |dir| scenario_clips(dir, &scenario.dir));
        rows.push_str(&html_row(scenario, rollup, &clips));
    }
    let mut shard_rows = String::new();
    for (shard, wall) in summary.shard_wall_time_ms.iter().enumerate() {
        let serial = summary.serials.get(shard).map_or("", String::as_str);
        let _ = writeln!(
            shard_rows,
            "<tr><td>{shard}</td><td>{}</td><td>{}</td></tr>",
            escape_text(serial),
            ms_as_secs(*wall)
        );
    }
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>Lock-In harness</title>\n<style>\nbody {{ font: 14px/1.45 ui-sans-serif, system-ui, sans-serif; margin: 24px; color: #1a1a1a; }}\ntable {{ border-collapse: collapse; width: 100%; margin: 12px 0 28px; }}\ntd, th {{ border: 1px solid #ccc; padding: 6px 8px; text-align: left; vertical-align: top; }}\nth {{ background: #f7f7f7; }}\n.passed {{ background: #e3f6e6; }}\n.failed {{ background: #fde2e2; }}\n.blocked {{ background: #fff1d6; }}\n.pending {{ background: #eeeeee; }}\n.error {{ background: #f6d4d4; }}\na {{ color: #0b3d91; }}\nvideo {{ display: block; width: 280px; margin: 6px 0; background: #111; }}\n</style></head><body>\n<h1>Lock-In harness</h1>\n<p>Started {started}. Finished {finished}. Shards {shards}. Repeat {repeat}.</p>\n<p>Wall {wall} s. Serial equivalent {serial} s.</p>\n<p>Each row plays that attempt. A scenario longer than about three minutes is several clips, in order.</p>\n<h2>Shards</h2>\n<table><thead><tr><th>shard</th><th>serial</th><th>wall s</th></tr></thead><tbody>\n{shard_rows}</tbody></table>\n<h2>Scenarios</h2>\n<table><thead><tr><th>id</th><th>shard</th><th>attempt</th><th>outcome</th><th>duration s</th><th>overlay p50/p99 ms</th><th>verdict p50/p99 ms</th><th>reason</th><th>review</th></tr></thead><tbody>\n{rows}</tbody></table>\n</body></html>\n",
        started = escape_text(&summary.started_at),
        finished = escape_text(&summary.finished_at),
        shards = summary.shards,
        repeat = summary.repeat,
        wall = ms_as_secs(summary.wall_time_ms),
        serial = ms_as_secs(summary.serial_equivalent_ms),
    )
}

fn html_row(scenario: &ScenarioRecord, rollup: Option<&MarkRollup>, clips: &[String]) -> String {
    let class = outcome_class(&scenario.outcome);
    format!(
        "<tr class=\"{class}\"><td>{}</td><td>{}</td><td>{}</td><td>{class}</td><td>{}</td><td>{} / {}</td><td>{} / {}</td><td>{}</td><td>{}</td></tr>\n",
        escape_text(&scenario.id),
        scenario.shard,
        scenario.attempt,
        ms_as_secs(scenario.duration_ms),
        fmt_ms(rollup.and_then(|mark| mark.overlay_event_p50_ms)),
        fmt_ms(rollup.and_then(|mark| mark.overlay_event_p99_ms)),
        fmt_ms(rollup.and_then(|mark| mark.verdict_event_p50_ms)),
        fmt_ms(rollup.and_then(|mark| mark.verdict_event_p99_ms)),
        escape_text(&scenario.reason),
        review_cell(&scenario.dir, clips),
    )
}

fn review_cell(dir: &str, clips: &[String]) -> String {
    let mut cell = String::new();
    if clips.is_empty() {
        cell.push_str("no video");
    }
    for clip in clips {
        let src = format!("{dir}/{clip}");
        let _ = write!(
            cell,
            "<video controls preload=\"metadata\" src=\"{}\"></video>",
            escape_text(&src)
        );
    }
    let dir = escape_text(dir);
    let _ = write!(
        cell,
        " <a href=\"{dir}/logcat.txt\">logcat</a> <a href=\"{dir}/instrument.txt\">instrument</a> <a href=\"{dir}/screen.png\">screen</a> <a href=\"{dir}/window.xml\">window</a>"
    );
    cell
}

fn scenario_clips(run_dir: &Path, rel: &str) -> Vec<String> {
    let mut names = Vec::new();
    let Ok(entries) = fs::read_dir(run_dir.join(rel)) else {
        return names;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("screenrecord-")
            && Path::new(&name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
        {
            names.push(name);
        }
    }
    names.sort();
    names
}

fn outcome_class(outcome: &str) -> &str {
    match outcome {
        "passed" | "failed" | "blocked" | "pending" | "error" => outcome,
        _ => "error",
    }
}

fn fmt_ms(value: Option<f64>) -> String {
    value.map_or_else(|| "-".to_string(), |ms| format!("{ms:.3}"))
}

fn ms_as_secs(ms: u64) -> String {
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

const OVERLAY_BUDGET_MS: f64 = 50.0;

/// Text table for the end of a harness run. Rows with no paired marks are skipped.
#[must_use]
pub fn render_device_timings(marks: &[MarkRollup]) -> String {
    let mut out = String::from("timings (ms)\n");
    let mut any = false;
    for mark in marks {
        if mark.overlay_samples == 0 && mark.verdict_samples == 0 {
            continue;
        }
        any = true;
        let overlay = match mark.overlay_event_p99_ms {
            Some(p99) if p99 > OVERLAY_BUDGET_MS => "over",
            Some(_) => "ok",
            None => "-",
        };
        let _ = writeln!(
            out,
            "  {:<20} overlay p50 {:>8}  p99 {:>8}  verdict p50 {:>8}  p99 {:>8}  samples {}  {}",
            mark.id,
            fmt_ms(mark.overlay_event_p50_ms),
            fmt_ms(mark.overlay_event_p99_ms),
            fmt_ms(mark.verdict_event_p50_ms),
            fmt_ms(mark.verdict_event_p99_ms),
            mark.overlay_samples,
            overlay,
        );
    }
    if !any {
        out.push_str("  no paired marks\n");
    }
    out.push_str("  budget: overlay p99 under 50 ms\n");
    out
}

fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_timings_name_a_paired_row_and_an_empty_run() {
        let row = render_device_timings(&[MarkRollup {
            id: "app-block".into(),
            overlay_event_p50_ms: Some(12.0),
            overlay_event_p99_ms: Some(40.0),
            verdict_event_p50_ms: Some(4.0),
            verdict_event_p99_ms: Some(8.0),
            overlay_samples: 20,
            verdict_samples: 20,
        }]);
        assert!(row.contains("app-block"));
        assert!(row.contains("ok"));
        assert!(render_device_timings(&[]).contains("no paired marks"));
    }
}
