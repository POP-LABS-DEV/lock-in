use std::fs;
use std::path::Path;

use crate::error::HarnessError;

use super::{is_social_app_case, social_app_replay, window_replay};

#[derive(Debug)]
pub(crate) struct ReplayCase {
    pub(crate) id: String,
    pub(crate) decision: String,
    pub(crate) flow: String,
    pub(crate) surface: String,
    pub(crate) got_decision: String,
    pub(crate) got_flow: String,
    pub(crate) got_surface: String,
    pub(crate) phases_ok: bool,
}

impl ReplayCase {
    pub(crate) fn ok(&self) -> bool {
        self.phases_ok
            && self.decision == self.got_decision
            && self.flow == self.got_flow
            && self.surface == self.got_surface
    }
}

pub(crate) fn run_replays(root: &Path) -> Result<Vec<ReplayCase>, HarnessError> {
    let dir = root.join("harness/replays");
    let entries = fs::read_dir(&dir)
        .map_err(|err| HarnessError::Check(format!("replay {}: {err}", dir.display())))?;
    let mut ids = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| HarnessError::Check(format!("replay: {err}")))?;
        if entry
            .file_type()
            .map_err(|err| HarnessError::Check(format!("replay: {err}")))?
            .is_dir()
        {
            ids.push(entry.file_name());
        }
    }
    ids.sort();
    ids.into_iter()
        .map(|id| run_case(root, &dir.join(&id), &id.to_string_lossy()))
        .collect()
}

pub(crate) fn run_case(root: &Path, dir: &Path, id: &str) -> Result<ReplayCase, HarnessError> {
    let expect_path = dir.join("expect.toml");
    let text = fs::read_to_string(&expect_path)
        .map_err(|err| HarnessError::Check(format!("replay {}: {err}", expect_path.display())))?;
    if is_social_app_case(&text) {
        return social_app_replay(root, dir, id, &text);
    }
    if let Some(case) = named_replay(dir, id, &text)? {
        return Ok(case);
    }
    window_replay(dir, id, &expect_path)
}

pub(crate) fn recorded(
    id: &str,
    decision: String,
    flow: String,
    surface: String,
    got: (String, String, String),
    phases_ok: bool,
) -> ReplayCase {
    ReplayCase {
        id: id.to_owned(),
        decision,
        flow,
        surface,
        got_decision: got.0,
        got_flow: got.1,
        got_surface: got.2,
        phases_ok,
    }
}

fn named_replay(dir: &Path, id: &str, text: &str) -> Result<Option<ReplayCase>, HarnessError> {
    if crate::extension_replay::is_extension_case(text) {
        let report = crate::extension_replay::run(dir, id, text)?;
        return Ok(Some(recorded(
            id,
            report.decision,
            report.flow,
            report.surface,
            (report.got_decision, report.got_flow, report.got_surface),
            true,
        )));
    }
    if crate::pause_replay::is_pause_case(text) {
        let report = crate::pause_replay::run(id, text)?;
        return Ok(Some(recorded(
            id,
            report.decision,
            report.flow,
            report.surface,
            (report.got_decision, report.got_flow, report.got_surface),
            report.phases_ok,
        )));
    }
    if crate::reflect_replay::is_reflect_case(text) {
        let report = crate::reflect_replay::run(id, text)?;
        return Ok(Some(recorded(
            id,
            report.decision,
            report.flow,
            report.surface,
            (report.got_decision, report.got_flow, report.got_surface),
            report.phases_ok,
        )));
    }
    if crate::unlock_replay::is_unlock_case(text) {
        let report = crate::unlock_replay::run(id, text)?;
        return Ok(Some(recorded(
            id,
            report.decision,
            report.flow,
            report.surface,
            (report.got_decision, report.got_flow, report.got_surface),
            report.phases_ok,
        )));
    }
    if crate::profile_replay::is_profile_case(text) {
        let report = crate::profile_replay::run(id, text)?;
        return Ok(Some(recorded(
            id,
            report.decision,
            report.flow,
            report.surface,
            (report.got_decision, report.got_flow, report.got_surface),
            report.phases_ok,
        )));
    }
    if crate::classify_replay::is_classify_case(text) {
        let report = crate::classify_replay::run(dir, id, text)?;
        return Ok(Some(recorded(
            id,
            report.decision,
            report.flow,
            report.surface,
            (report.got_decision, report.got_flow, report.got_surface),
            true,
        )));
    }
    if crate::draft_replay::is_draft_case(text) {
        let report = crate::draft_replay::run(dir, id, text)?;
        return Ok(Some(recorded(
            id,
            report.decision,
            report.flow,
            report.surface,
            (report.got_decision, report.got_flow, report.got_surface),
            true,
        )));
    }
    Ok(None)
}
