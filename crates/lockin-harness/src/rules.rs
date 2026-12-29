//! Host cases for saving a rule into the bundle file. No device.
//!
//! `just harness check` calls `apply_flow_edit` and `reapply_flow_edits`, then
//! `window_event` and `evaluate` on `bundle_wire` from `policy_store.pb`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use lockin_ffi::{
    DEMO_APP_ID, DEMO_FLOW_ID, DEMO_LEVEL_ID, EDITS_NAME, apply_flow_edit, evaluate,
    reapply_flow_edits, startup_bundle, window_event,
};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Explanation, Flow, ResponseLadder, ResponseStep, Verdict,
    WindowSnapshot, response_step,
};
use lockin_proto::sync::v1::{PolicyBundle, PolicyStore};
use prost::Message;

use crate::model::Vector;

const APPS: &str = "lockin.builtin.apps";
const EDITOR: &str = "editor";
const TIKTOK: &str = "com.zhiliaoapp.musically";
const TWITTER: &str = "com.twitter.android";
const CHROME: &str = "com.android.chrome";
const TIKTOK_COPY: &str = "Blocks TikTok.";
const TWITTER_COPY: &str = "Blocks X.";
const INSTAGRAM_COPY: &str = "Instagram is blocked.";

const HOST_IDS: &[&str] = &["rule-save", "rule-replace", "rule-remove", "rule-restore"];
const STORE_NAME: &str = "policy_store.pb";

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct RuleLine {
    id: &'static str,
    ok: bool,
    detail: String,
}

struct Seed {
    bytes: Vec<u8>,
    bundle: PolicyBundle,
}

struct Want {
    decision: Decision,
    flow: &'static str,
    headline: &'static str,
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(id: &str) -> Result<Self, String> {
        let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("lockin-rule-{id}-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).map_err(|err| format!("create {}: {err}", path.display()))?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Prints the host rule cases. True when a verdict or the bundle file is wrong.
#[must_use]
pub(crate) fn rules_failed() -> bool {
    let lines = rules_lines();
    println!("rules");
    let drifted = lines.len() != HOST_IDS.len()
        || lines.iter().zip(HOST_IDS).any(|(line, id)| line.id != *id);
    if drifted {
        println!("  case ids do not match the host id list");
    }
    let mut failed = drifted;
    for line in &lines {
        let state = if line.ok { "ok" } else { "mismatch" };
        if !line.ok {
            failed = true;
        }
        println!("  {:<16} {state}", line.id);
        if !line.ok {
            for row in line.detail.lines() {
                println!("    {row}");
            }
        }
    }
    failed
}

/// True when `id` is a host rule case. It does not need a device scenario.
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
        return Some(format!("rule host case {id} has no vector"));
    };
    let listed = vector.scenarios.iter().any(|scenario| scenario == id);
    if vector.status == "covered" && listed {
        None
    } else {
        Some(format!("vector {id} is not a covered host rule scenario"))
    }
}

fn rules_lines() -> Vec<RuleLine> {
    vec![rule_save(), rule_replace(), rule_remove(), rule_restore()]
}

fn rule_save() -> RuleLine {
    let id = "rule-save";
    let scratch = match Scratch::new(id) {
        Ok(scratch) => scratch,
        Err(err) => return line(id, &[err]),
    };
    let mut misses = Vec::new();
    let Some(seed) = seed(scratch.path(), &mut misses) else {
        return line(id, &misses);
    };
    let Some(on_disk) = apply(
        scratch.path(),
        &editor(TIKTOK_COPY, TIKTOK),
        false,
        &mut misses,
    ) else {
        return line(id, &misses);
    };
    let saved = match decode(&on_disk) {
        Ok(bundle) => bundle,
        Err(err) => return line(id, &[err]),
    };
    kept_demo(
        &mut misses,
        &seed.bundle,
        &saved,
        1,
        seed.bundle.revision + 1,
    );
    expect_editor(&mut misses, &saved, TIKTOK, TIKTOK_COPY);
    expect_edits(scratch.path(), &mut misses, Some((TIKTOK, TIKTOK_COPY)));
    judge_file(
        &mut misses,
        &on_disk,
        &[
            ("tiktok", TIKTOK, block(EDITOR, TIKTOK_COPY)),
            (
                "instagram",
                DEMO_APP_ID,
                block(DEMO_FLOW_ID, INSTAGRAM_COPY),
            ),
            ("chrome", CHROME, allow()),
        ],
    );
    line(id, &misses)
}

fn rule_replace() -> RuleLine {
    let id = "rule-replace";
    let scratch = match Scratch::new(id) {
        Ok(scratch) => scratch,
        Err(err) => return line(id, &[err]),
    };
    let mut misses = Vec::new();
    let Some(seed) = seed(scratch.path(), &mut misses) else {
        return line(id, &misses);
    };
    if apply(
        scratch.path(),
        &editor(TIKTOK_COPY, TIKTOK),
        false,
        &mut misses,
    )
    .is_none()
    {
        return line(id, &misses);
    }
    let Some(on_disk) = apply(
        scratch.path(),
        &editor(TWITTER_COPY, TWITTER),
        false,
        &mut misses,
    ) else {
        return line(id, &misses);
    };
    let saved = match decode(&on_disk) {
        Ok(bundle) => bundle,
        Err(err) => return line(id, &[err]),
    };
    kept_demo(
        &mut misses,
        &seed.bundle,
        &saved,
        1,
        seed.bundle.revision + 2,
    );
    expect_editor(&mut misses, &saved, TWITTER, TWITTER_COPY);
    judge_file(
        &mut misses,
        &on_disk,
        &[
            ("replaced", TWITTER, block(EDITOR, TWITTER_COPY)),
            ("old target", TIKTOK, allow()),
            (
                "instagram",
                DEMO_APP_ID,
                block(DEMO_FLOW_ID, INSTAGRAM_COPY),
            ),
        ],
    );
    line(id, &misses)
}

fn rule_remove() -> RuleLine {
    let id = "rule-remove";
    let scratch = match Scratch::new(id) {
        Ok(scratch) => scratch,
        Err(err) => return line(id, &[err]),
    };
    let mut misses = Vec::new();
    let Some(seed) = seed(scratch.path(), &mut misses) else {
        return line(id, &misses);
    };
    if apply(
        scratch.path(),
        &editor(TIKTOK_COPY, TIKTOK),
        false,
        &mut misses,
    )
    .is_none()
    {
        return line(id, &misses);
    }
    let Some(on_disk) = apply(scratch.path(), &id_only(), true, &mut misses) else {
        return line(id, &misses);
    };
    let saved = match decode(&on_disk) {
        Ok(bundle) => bundle,
        Err(err) => return line(id, &[err]),
    };
    kept_demo(
        &mut misses,
        &seed.bundle,
        &saved,
        0,
        seed.bundle.revision + 2,
    );
    if saved.flows.iter().any(|flow| flow.id == EDITOR) {
        misses.push("editor flow is still in the bundle file".to_owned());
    }
    expect_edits(scratch.path(), &mut misses, None);
    judge_file(
        &mut misses,
        &on_disk,
        &[
            ("removed", TIKTOK, allow()),
            (
                "instagram",
                DEMO_APP_ID,
                block(DEMO_FLOW_ID, INSTAGRAM_COPY),
            ),
        ],
    );
    line(id, &misses)
}

fn rule_restore() -> RuleLine {
    let id = "rule-restore";
    let scratch = match Scratch::new(id) {
        Ok(scratch) => scratch,
        Err(err) => return line(id, &[err]),
    };
    let mut misses = Vec::new();
    if seed(scratch.path(), &mut misses).is_none() {
        return line(id, &misses);
    }
    if apply(
        scratch.path(),
        &editor(TIKTOK_COPY, TIKTOK),
        false,
        &mut misses,
    )
    .is_none()
    {
        return line(id, &misses);
    }
    let Some(startup) = seed(scratch.path(), &mut misses) else {
        return line(id, &misses);
    };
    let overwritten = match published_bundle(scratch.path()) {
        Ok(bytes) => bytes,
        Err(err) => return line(id, &[format!("read startup overwrite: {err}")]),
    };
    if overwritten != startup.bytes {
        misses.push("startup overwrite is not startup_bundle".to_owned());
    }
    match decode(&overwritten) {
        Ok(bundle) if bundle.flows.iter().any(|flow| flow.id == EDITOR) => {
            misses.push("startup overwrite still has the editor flow".to_owned());
        }
        Ok(_) => {}
        Err(err) => misses.push(err),
    }
    judge_file(
        &mut misses,
        &overwritten,
        &[("before restore", TIKTOK, allow())],
    );
    let restored = match reapply_flow_edits(scratch.path()) {
        Ok(bytes) => bytes,
        Err(err) => return line(id, &[err.to_string()]),
    };
    let on_disk = match published_bundle(scratch.path()) {
        Ok(bytes) => bytes,
        Err(err) => return line(id, &[format!("read restored bundle: {err}")]),
    };
    if restored != on_disk {
        misses.push("reapply_flow_edits return value is not the bundle file".to_owned());
    }
    let saved = match decode(&on_disk) {
        Ok(bundle) => bundle,
        Err(err) => return line(id, &[err]),
    };
    kept_demo(
        &mut misses,
        &startup.bundle,
        &saved,
        1,
        startup.bundle.revision + 1,
    );
    expect_editor(&mut misses, &saved, TIKTOK, TIKTOK_COPY);
    judge_file(
        &mut misses,
        &on_disk,
        &[
            ("restored", TIKTOK, block(EDITOR, TIKTOK_COPY)),
            (
                "instagram",
                DEMO_APP_ID,
                block(DEMO_FLOW_ID, INSTAGRAM_COPY),
            ),
            ("chrome", CHROME, allow()),
        ],
    );
    line(id, &misses)
}

fn seed(dir: &Path, misses: &mut Vec<String>) -> Option<Seed> {
    let bytes = startup_bundle(
        "Google".to_owned(),
        "sdk_gphone64_x86_64".to_owned(),
        "com.android.settings".to_owned(),
        0,
    );
    let store = PolicyStore {
        bundle_wire: bytes.clone(),
        ..PolicyStore::default()
    };
    if let Err(err) = fs::write(dir.join(STORE_NAME), store.encode_to_vec()) {
        misses.push(format!("write startup bundle: {err}"));
        return None;
    }
    match decode(&bytes) {
        Ok(bundle) => Some(Seed { bytes, bundle }),
        Err(err) => {
            misses.push(err);
            None
        }
    }
}

fn published_bundle(dir: &Path) -> Result<Vec<u8>, String> {
    let bytes = fs::read(dir.join(STORE_NAME)).map_err(|err| err.to_string())?;
    let store = PolicyStore::decode(bytes.as_slice()).map_err(|err| err.to_string())?;
    Ok(store.bundle_wire)
}

fn apply(dir: &Path, flow: &[u8], remove: bool, misses: &mut Vec<String>) -> Option<Vec<u8>> {
    let saved = match apply_flow_edit(dir, flow, remove) {
        Ok(bytes) => bytes,
        Err(err) => {
            misses.push(err.to_string());
            return None;
        }
    };
    let on_disk = match published_bundle(dir) {
        Ok(bytes) => bytes,
        Err(err) => {
            misses.push(format!("read bundle: {err}"));
            return None;
        }
    };
    if saved != on_disk {
        misses.push("apply_flow_edit return value is not the bundle file".to_owned());
    }
    Some(on_disk)
}

fn judge_file(misses: &mut Vec<String>, bundle: &[u8], rows: &[(&str, &str, Want)]) {
    for (label, package, want) in rows {
        match judge(bundle, package) {
            Ok(verdict) => expect(misses, label, &verdict, want),
            Err(err) => misses.push(format!("{label}: {err}")),
        }
    }
}

fn judge(bundle: &[u8], package: &str) -> Result<Verdict, String> {
    let snapshot = WindowSnapshot {
        package_name: package.to_owned(),
        ..WindowSnapshot::default()
    }
    .encode_to_vec();
    let event = window_event(bundle.to_vec(), snapshot, Vec::new(), 1)
        .map_err(|err| format!("window_event: {err}"))?;
    let context = EvalContext {
        now_unix_ms: 1,
        ..EvalContext::default()
    }
    .encode_to_vec();
    let encoded =
        evaluate(bundle.to_vec(), context, event).map_err(|err| format!("evaluate: {err}"))?;
    Verdict::decode(encoded.as_slice()).map_err(|err| format!("verdict: {err}"))
}

fn expect(misses: &mut Vec<String>, label: &str, verdict: &Verdict, want: &Want) {
    let headline = verdict
        .explanation
        .as_ref()
        .map_or("", |item| item.headline.as_str());
    if verdict.decision() == want.decision
        && verdict.flow_id == want.flow
        && headline == want.headline
    {
        return;
    }
    misses.push(format!(
        "{label}: decision {} flow {} headline {headline:?}, expected {} flow {} headline {:?}",
        decision_name(verdict.decision()),
        shown(&verdict.flow_id),
        decision_name(want.decision),
        shown(want.flow),
        want.headline,
    ));
}

fn kept_demo(
    misses: &mut Vec<String>,
    before: &PolicyBundle,
    after: &PolicyBundle,
    extra_flows: usize,
    revision: i64,
) {
    if after.extensions.len() != before.extensions.len() {
        misses.push(format!(
            "extensions {} to {}",
            before.extensions.len(),
            after.extensions.len()
        ));
    }
    if level(after) != DEMO_LEVEL_ID {
        misses.push(format!("level {}", level(after)));
    }
    let expected_flows = before.flows.len() + extra_flows;
    if after.flows.len() != expected_flows {
        misses.push(format!(
            "flow count {}, expected {expected_flows}",
            after.flows.len()
        ));
    }
    if after.revision != revision {
        misses.push(format!("revision {}, expected {revision}", after.revision));
    }
    match (
        flow_summary(before, DEMO_FLOW_ID),
        flow_summary(after, DEMO_FLOW_ID),
    ) {
        (Some(left), Some(right)) if left == right && left == INSTAGRAM_COPY => {}
        (_, got) => misses.push(format!("instagram flow {got:?}")),
    }
}

fn expect_editor(misses: &mut Vec<String>, bundle: &PolicyBundle, package: &str, summary: &str) {
    let found: Vec<_> = bundle
        .flows
        .iter()
        .filter(|flow| flow.id == EDITOR)
        .collect();
    if found.len() != 1 {
        misses.push(format!("editor count {}", found.len()));
        return;
    }
    let flow = found[0];
    let key = flow.selects.first().map_or("", |item| item.key.as_str());
    if !flow.enabled || flow.summary != summary || key != package {
        misses.push(format!(
            "editor enabled {} summary {:?} key {key:?}",
            flow.enabled, flow.summary
        ));
    }
}

fn expect_edits(dir: &Path, misses: &mut Vec<String>, saved: Option<(&str, &str)>) {
    let path = dir.join(EDITS_NAME);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) => {
            misses.push(format!("read edits: {err}"));
            return;
        }
    };
    let bundle = match decode(&bytes) {
        Ok(bundle) => bundle,
        Err(err) => {
            misses.push(format!("edits: {err}"));
            return;
        }
    };
    match saved {
        Some((package, summary)) => expect_editor(misses, &bundle, package, summary),
        None if bundle.flows.iter().any(|flow| flow.id == EDITOR) => {
            misses.push("edits file still has the editor flow".to_owned());
        }
        None => {}
    }
}

fn editor(summary: &str, package: &str) -> Vec<u8> {
    let explanation = Explanation {
        headline: summary.to_owned(),
        ..Explanation::default()
    };
    Flow {
        id: EDITOR.to_owned(),
        title: summary.to_owned(),
        summary: summary.to_owned(),
        enabled: true,
        selects: vec![SelectorRef {
            extension_id: APPS.to_owned(),
            kind: "app".to_owned(),
            key: package.to_owned(),
            label: summary.to_owned(),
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
    .encode_to_vec()
}

fn id_only() -> Vec<u8> {
    Flow {
        id: EDITOR.to_owned(),
        ..Flow::default()
    }
    .encode_to_vec()
}

fn block(flow: &'static str, headline: &'static str) -> Want {
    Want {
        decision: Decision::Block,
        flow,
        headline,
    }
}

fn allow() -> Want {
    Want {
        decision: Decision::Allow,
        flow: "",
        headline: "",
    }
}

fn decode(bytes: &[u8]) -> Result<PolicyBundle, String> {
    PolicyBundle::decode(bytes).map_err(|err| format!("bundle: {err}"))
}

fn flow_summary<'a>(bundle: &'a PolicyBundle, id: &str) -> Option<&'a str> {
    let found: Vec<_> = bundle.flows.iter().filter(|flow| flow.id == id).collect();
    if found.len() == 1 {
        Some(found[0].summary.as_str())
    } else {
        None
    }
}

fn level(bundle: &PolicyBundle) -> &str {
    bundle
        .commitment
        .as_ref()
        .map_or("", |item| item.active_level_id.as_str())
}

fn line(id: &'static str, misses: &[String]) -> RuleLine {
    RuleLine {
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

fn shown(flow: &str) -> &str {
    if flow.is_empty() { "-" } else { flow }
}

#[cfg(test)]
mod tests {
    use super::{HOST_IDS, rules_lines};

    #[test]
    fn host_rule_cases_match() {
        let lines = rules_lines();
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
