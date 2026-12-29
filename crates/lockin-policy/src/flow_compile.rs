//! Compile the RB1 subset of a bundle into [`CompiledPolicy`].
//!
//! Pure: no IO, no `evaluate`, no `fire`, no writers. Stored flow bytes are not rewritten.
//! [`CompiledFlow`] has no executable flag. A flow that cannot run stays in `flows` with
//! diagnostic code `not_executable`.

use std::collections::HashMap;

use lockin_proto::extension::v1::ExtensionManifest;
use lockin_proto::policy::v1::{
    CompiledFlow, CompiledPolicy, Diagnostic, Flow, MissingPolicy, NodeBinding, Profile,
    ProfileKind,
};
use lockin_proto::sync::v1::PolicyBundle;

#[path = "flow_compile_walk.rs"]
mod walk;

/// Bundle plus the catalog snapshot the caller supplies.
///
/// `new_edit` defaults to false. Set it for a new edit. An empty weekday list is then rejected.
pub struct CompileInput<'a> {
    pub bundle: &'a PolicyBundle,
    pub catalog: &'a [ExtensionManifest],
    pub new_edit: bool,
}

impl<'a> CompileInput<'a> {
    #[must_use]
    pub fn new(bundle: &'a PolicyBundle) -> Self {
        Self {
            bundle,
            catalog: &[],
            new_edit: false,
        }
    }
}

struct Ctx<'a> {
    flow_id: &'a str,
    profiles: &'a [Profile],
    catalog: &'a [&'a ExtensionManifest],
    new_edit: bool,
}

#[derive(Default)]
struct Out {
    nodes: Vec<NodeBinding>,
    diagnostics: Vec<Diagnostic>,
    ids: HashMap<String, u8>,
    hard: bool,
    signal: bool,
    reason: String,
}

impl Out {
    fn bind(&mut self, flow_id: &str, node_id: &str, path: &str) {
        self.nodes.push(NodeBinding {
            node_id: node_id.to_owned(),
            flow_id: flow_id.to_owned(),
            path: path.to_owned(),
        });
    }

    fn note(&mut self, node_id: &str, code: &str, detail: &str) {
        self.diagnostics.push(Diagnostic {
            node_id: node_id.to_owned(),
            code: code.to_owned(),
            detail: detail.to_owned(),
        });
    }

    fn hard(&mut self, detail: &str) {
        if self.reason.is_empty() {
            self.reason = detail.to_owned();
        }
        self.hard = true;
    }

    fn unavailable(&mut self, name: &str) {
        self.note("", "unavailable", name);
        self.hard("unavailable action is not a block");
    }

    fn note_id(&mut self, id: &str) {
        if id.is_empty() {
            return;
        }
        let count = {
            let seen = self.ids.entry(id.to_owned()).or_insert(0);
            *seen = seen.saturating_add(1);
            *seen
        };
        if count == 2 {
            self.note(id, "duplicate", "duplicate node_id");
            self.hard("duplicate node_id");
        }
    }

    fn finish(mut self, flow_id: &str) -> CompiledFlow {
        if self.hard {
            let reason = self.reason.clone();
            self.note("", "not_executable", &reason);
            // A rejected flow stays in the list. It has no respond binding to run.
            self.nodes.retain(|node| !node.path.starts_with("respond"));
        }
        CompiledFlow {
            flow_id: flow_id.to_owned(),
            nodes: self.nodes,
            diagnostics: self.diagnostics,
        }
    }
}

/// Compile every flow. Not-executable flows remain in `flows` with code `not_executable`.
#[must_use]
pub fn compile_policy(input: &CompileInput<'_>) -> CompiledPolicy {
    let mut catalog: Vec<&ExtensionManifest> = input.catalog.iter().collect();
    for installed in &input.bundle.extensions {
        if let Some(manifest) = &installed.manifest
            && !catalog.iter().any(|have| have.id == manifest.id)
        {
            catalog.push(manifest);
        }
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for flow in &input.bundle.flows {
        *counts.entry(flow.id.as_str()).or_insert(0) += 1;
    }
    let mut flows = Vec::with_capacity(input.bundle.flows.len());
    for flow in &input.bundle.flows {
        flows.push(compile_flow(
            flow,
            &input.bundle.profiles,
            &catalog,
            input.new_edit,
            counts[flow.id.as_str()] > 1,
        ));
    }
    CompiledPolicy {
        policy_revision: input.bundle.revision,
        flows,
        diagnostics: Vec::new(),
    }
}

fn compile_flow(
    flow: &Flow,
    profiles: &[Profile],
    catalog: &[&ExtensionManifest],
    new_edit: bool,
    duplicate: bool,
) -> CompiledFlow {
    let mut out = Out::default();
    if duplicate {
        out.note("", "duplicate", "duplicate flow id");
        out.hard("duplicate flow id");
    }
    if flow.screen_watch {
        out.note("", "deferred", "screen-watch");
        out.hard("deferred; not a block");
    } else if night_generated(flow, profiles) {
        out.note("", "deferred", "night-generated");
        out.hard("deferred; not a block");
    }
    walk::check_lines(flow, &mut out);
    walk::check_universe(flow, catalog, &mut out);
    walk::check_scope(flow, profiles, &mut out);
    walk::check_selects(flow, catalog, &mut out);
    let ctx = Ctx {
        flow_id: &flow.id,
        profiles,
        catalog,
        new_edit,
    };
    if let Some(gate) = &flow.gate {
        walk::walk_gate(&ctx, gate, "gate", &mut out);
    }
    walk::check_steps(flow, &ctx, &mut out);
    apply_missing(flow, &mut out);
    out.finish(&flow.id)
}

fn night_generated(flow: &Flow, profiles: &[Profile]) -> bool {
    flow.id.starts_with("night:")
        || profiles.iter().any(|profile| {
            !flow.profile_id.is_empty()
                && profile.id == flow.profile_id
                && profile.kind() == ProfileKind::Night
        })
}

fn apply_missing(flow: &Flow, out: &mut Out) {
    if !out.signal && flow.missing_input.is_none() {
        return;
    }
    // Missing, expired, and unavailable facts stay unknown until after the tree.
    let policy = flow.missing_input.as_ref().map_or(
        MissingPolicy::Unspecified,
        lockin_proto::policy::v1::MissingInput::policy,
    );
    match policy {
        MissingPolicy::Unspecified => out.note(
            "",
            "legacy_missing",
            "unspecified missing policy keeps today's when_missing and is labeled legacy",
        ),
        MissingPolicy::HoldAffected => out.note("", "missing_input", "hold_affected"),
        MissingPolicy::SkipAndReport => out.note("", "missing_input", "skip_and_report"),
        MissingPolicy::LastTrusted => out.note("", "missing_input", "last_trusted"),
    }
}

#[cfg(test)]
#[path = "flow_compile_tests.rs"]
mod tests;
