//! Local block-release file. Revoked ids stay here so a later sync cannot
//! put a grant back that this device already turned on again.

use std::collections::HashSet;
use std::path::Path;

use prost::Message;

use lockin_proto::commitment::v1::{
    BlockRelease, BlockReleaseGrant, Grant, GrantScope, grant_scope,
};
use lockin_proto::sync::v1::SyncedRuntimeState;

use crate::CoreError;

#[derive(Clone, PartialEq, prost::Message)]
struct RevokedRelease {
    #[prost(string, tag = "1")]
    id: String,
    #[prost(int64, tag = "2")]
    until_unix_ms: i64,
}

#[derive(Clone, PartialEq, prost::Message)]
struct BlockReleaseRuntime {
    #[prost(message, repeated, tag = "1")]
    grants: Vec<Grant>,
    #[prost(message, repeated, tag = "2")]
    revoked: Vec<RevokedRelease>,
}

pub(super) fn open_grant_bytes(dir: &Path, now_unix_ms: i64) -> Vec<Vec<u8>> {
    let runtime = load(dir);
    let revoked = revoked_set(&runtime);
    runtime
        .grants
        .into_iter()
        .filter(|grant| grant_open(grant, now_unix_ms) && !revoked.contains(&grant.id))
        .map(|grant| grant.encode_to_vec())
        .collect()
}

pub(super) fn revoked_ids(dir: &Path, now_unix_ms: i64) -> Vec<String> {
    let mut runtime = load(dir);
    prune(&mut runtime, now_unix_ms);
    runtime.revoked.into_iter().map(|row| row.id).collect()
}

pub(super) fn write_releases(
    dir: &Path,
    releases: &[BlockRelease],
    now_unix_ms: i64,
) -> Result<(), CoreError> {
    let mut runtime = load(dir);
    for release in releases {
        let Some(grant) = issued(&runtime, release, now_unix_ms) else {
            continue;
        };
        runtime
            .grants
            .retain(|existing| !same_target(existing, release));
        upsert(&mut runtime.grants, grant, now_unix_ms);
    }
    prune(&mut runtime, now_unix_ms);
    save(dir, &runtime)
}

pub(super) fn revoke(dir: &Path, grant_ids: &[String], now_unix_ms: i64) -> Result<(), CoreError> {
    let wanted: HashSet<String> = grant_ids
        .iter()
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty())
        .collect();
    let mut runtime = load(dir);
    let mut noted = Vec::new();
    for grant in &runtime.grants {
        if wanted.contains(&grant.id) {
            noted.push((grant.id.clone(), grant.ends_at_unix_ms));
        }
    }
    for id in &wanted {
        if noted.iter().any(|(have, _)| have == id) {
            continue;
        }
        noted.push((id.clone(), until_hint(id, now_unix_ms)));
    }
    for (id, until) in noted {
        remember(&mut runtime.revoked, id, until);
    }
    runtime.grants.retain(|grant| !wanted.contains(&grant.id));
    prune(&mut runtime, now_unix_ms);
    save(dir, &runtime)
}

pub(super) fn adopt(
    dir: &Path,
    state: &SyncedRuntimeState,
    now_unix_ms: i64,
) -> Result<(), CoreError> {
    let mut runtime = load(dir);
    for id in &state.revoked_grant_ids {
        let id = id.trim();
        if id.is_empty() {
            continue;
        }
        remember(
            &mut runtime.revoked,
            id.to_owned(),
            until_hint(id, now_unix_ms),
        );
    }
    let revoked = revoked_set(&runtime);
    runtime.grants.retain(|grant| !revoked.contains(&grant.id));
    for grant in &state.active_grants {
        if is_block_release(grant) && grant_open(grant, now_unix_ms) && !revoked.contains(&grant.id)
        {
            upsert(&mut runtime.grants, grant.clone(), now_unix_ms);
        }
    }
    prune(&mut runtime, now_unix_ms);
    save(dir, &runtime)
}

pub(super) fn label_of(release: &BlockRelease) -> String {
    let label = release.label.trim();
    if !label.is_empty() {
        return label.to_owned();
    }
    let target = release.target_key.trim();
    if target.is_empty() {
        "a block".to_owned()
    } else {
        target.to_owned()
    }
}

fn issued(
    runtime: &BlockReleaseRuntime,
    release: &BlockRelease,
    now_unix_ms: i64,
) -> Option<Grant> {
    let mut grant = mint(release, now_unix_ms)?;
    if runtime.revoked.iter().any(|row| row.id == grant.id) {
        let base = grant.id.clone();
        grant.id = format!("{base}-{now_unix_ms}");
    }
    Some(grant)
}

fn mint(release: &BlockRelease, now_unix_ms: i64) -> Option<Grant> {
    if release.until_unix_ms <= now_unix_ms {
        return None;
    }
    let target = release.target_key.trim();
    Some(Grant {
        id: format!(
            "block-release-{}-{target}-{}",
            release.flow_id, release.until_unix_ms
        ),
        starts_at_unix_ms: now_unix_ms,
        ends_at_unix_ms: release.until_unix_ms,
        reason: label_of(release),
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::BlockRelease(BlockReleaseGrant {
                flow_id: release.flow_id.clone(),
                target_key: target.to_owned(),
            })),
        }),
        ..Grant::default()
    })
}

fn upsert(grants: &mut Vec<Grant>, grant: Grant, now_unix_ms: i64) {
    grants.retain(|existing| existing.ends_at_unix_ms > now_unix_ms);
    if let Some(existing) = grants.iter_mut().find(|existing| existing.id == grant.id) {
        if grant.ends_at_unix_ms > existing.ends_at_unix_ms {
            existing.ends_at_unix_ms = grant.ends_at_unix_ms;
        }
        return;
    }
    grants.push(grant);
}

fn same_target(grant: &Grant, release: &BlockRelease) -> bool {
    let Some(grant_scope::Kind::BlockRelease(scope)) =
        grant.scope.as_ref().and_then(|s| s.kind.as_ref())
    else {
        return false;
    };
    scope.flow_id == release.flow_id && scope.target_key == release.target_key.trim()
}

fn grant_open(grant: &Grant, now_unix_ms: i64) -> bool {
    grant.starts_at_unix_ms <= now_unix_ms && now_unix_ms < grant.ends_at_unix_ms
}

fn is_block_release(grant: &Grant) -> bool {
    matches!(
        grant.scope.as_ref().and_then(|scope| scope.kind.as_ref()),
        Some(grant_scope::Kind::BlockRelease(_))
    )
}

fn remember(rows: &mut Vec<RevokedRelease>, id: String, until_unix_ms: i64) {
    if rows.iter().any(|row| row.id == id) {
        return;
    }
    rows.push(RevokedRelease { id, until_unix_ms });
}

fn until_hint(id: &str, now_unix_ms: i64) -> i64 {
    id.rsplit_once('-')
        .and_then(|(_, tail)| tail.parse::<i64>().ok())
        .filter(|until| *until > now_unix_ms)
        .unwrap_or(i64::MAX)
}

fn revoked_set(runtime: &BlockReleaseRuntime) -> HashSet<String> {
    runtime.revoked.iter().map(|row| row.id.clone()).collect()
}

fn prune(runtime: &mut BlockReleaseRuntime, now_unix_ms: i64) {
    runtime
        .grants
        .retain(|grant| grant.ends_at_unix_ms > now_unix_ms);
    runtime
        .revoked
        .retain(|row| row.until_unix_ms > now_unix_ms);
}

fn load(dir: &Path) -> BlockReleaseRuntime {
    let bytes = std::fs::read(dir.join(super::RUNTIME_NAME)).unwrap_or_default();
    BlockReleaseRuntime::decode(bytes.as_slice()).unwrap_or_default()
}

fn save(dir: &Path, runtime: &BlockReleaseRuntime) -> Result<(), CoreError> {
    std::fs::create_dir_all(dir).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })?;
    std::fs::write(dir.join(super::RUNTIME_NAME), runtime.encode_to_vec()).map_err(|err| {
        CoreError::Store {
            reason: err.to_string(),
        }
    })
}
