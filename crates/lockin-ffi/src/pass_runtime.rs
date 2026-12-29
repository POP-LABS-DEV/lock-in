//! Daytime general pass engine.
//!
//! Manages daytime exception passes for apps and domains.
//! Storage file is `policy_general_runtime.pb` in `files_dir`.
//! Grants minted here automatically reach the policy engine through `active_grants`.

use std::path::Path;

use prost::Message;

use lockin_proto::commitment::v1::{
    GeneralPassGrant, Grant, GrantRequest, GrantScope, grant_scope,
};
use lockin_proto::night::v1::PassLease;

use crate::protection_buddy::{load_trusted, verified_buddies};
use crate::{CoreError, decode_error};

pub const RUNTIME_NAME: &str = "policy_general_runtime.pb";
pub const MINUTE_MS: i64 = 60_000;
pub const MAX_PASS_MINUTES: i32 = 60;

/// Daytime general pass runtime state holding granted daytime passes.
#[derive(Clone, PartialEq, prost::Message)]
pub struct GeneralPassRuntime {
    #[prost(message, repeated, tag = "1")]
    pub grants: Vec<Grant>,
}

/// Mints one daytime general pass lease and records it. Returns an encoded [`PassLease`].
///
/// `buddy_proof` is an `LBP1` proof of signed buddy approval.
/// When `buddy_proof` is empty, `typed_friction` must match the expected confirmation phrase.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with stable reason tokens (`no_clock`, `minutes`,
/// `empty_target`, `no_approval`, `wrong_target`, `wrong_scope`, `already_used`,
/// `wrong_friction`).
/// Returns [`CoreError::Store`] when the runtime cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn general_pass_request_lease(
    files_dir: String,
    package_name: String,
    domain: String,
    buddy_proof: Vec<u8>,
    typed_friction: String,
    requested_minutes: i32,
    reason: String,
) -> Result<Vec<u8>, CoreError> {
    if package_name.trim().is_empty() && domain.trim().is_empty() {
        return Err(refused("empty_target"));
    }
    if requested_minutes <= 0 || requested_minutes > MAX_PASS_MINUTES {
        return Err(refused("minutes"));
    }
    let (now, _) = trusted_now(&files_dir)?;
    let mut runtime = read_decoded(&files_dir)?;

    let (grant, minutes) = if !buddy_proof.is_empty() {
        let (mut g, cap) = buddy_grant(
            &files_dir,
            &package_name,
            &domain,
            &buddy_proof,
            &runtime,
            now,
            &reason,
        )?;
        let m = requested_minutes.min(cap).min(MAX_PASS_MINUTES);
        if m <= 0 {
            return Err(refused("minutes"));
        }
        g.ends_at_unix_ms = now + i64::from(m) * MINUTE_MS;
        (g, m)
    } else if !typed_friction.trim().is_empty() {
        if !friction_matches(&typed_friction, requested_minutes) {
            return Err(refused("wrong_friction"));
        }
        let m = requested_minutes.min(MAX_PASS_MINUTES);
        let grant_id = format!("pass-general-{now}-{}", runtime.grants.len() + 1);
        let grant_reason = if reason.is_empty() {
            "Friction exception".to_owned()
        } else {
            reason.clone()
        };
        let g = Grant {
            id: grant_id,
            scope: Some(GrantScope {
                kind: Some(grant_scope::Kind::GeneralPass(GeneralPassGrant {
                    package_name: package_name.clone(),
                    domain: domain.clone(),
                })),
            }),
            starts_at_unix_ms: now,
            ends_at_unix_ms: now + i64::from(m) * MINUTE_MS,
            passed_path_ids: vec!["typed_friction".to_owned()],
            reason: grant_reason,
            request_id: format!("friction-{now}"),
            ..Grant::default()
        };
        (g, m)
    } else {
        return Err(refused("no_approval"));
    };

    runtime.grants.push(grant.clone());
    write_runtime(&files_dir, &runtime)?;

    let plan_id = if package_name.is_empty() {
        domain
    } else {
        package_name
    };
    Ok(PassLease {
        grant_id: grant.id,
        plan_id,
        starts_at_unix_ms: grant.starts_at_unix_ms,
        ends_at_unix_ms: grant.ends_at_unix_ms,
        granted_minutes: minutes,
        reason: grant.reason,
    }
    .encode_to_vec())
}

/// Encoded [`PassLease`] for every daytime general pass active at the trusted instant.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `no_clock` when the trusted clock is missing.
/// Returns [`CoreError::Decode`] or [`CoreError::Store`] when the runtime cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn general_pass_active_leases(files_dir: String) -> Result<Vec<Vec<u8>>, CoreError> {
    let (now, _) = trusted_now(&files_dir)?;
    Ok(active_general_grants(&files_dir, now)?
        .into_iter()
        .map(|grant| {
            let plan_id = match grant.scope.as_ref().and_then(|s| s.kind.as_ref()) {
                Some(grant_scope::Kind::GeneralPass(p)) => {
                    if p.package_name.is_empty() {
                        p.domain.clone()
                    } else {
                        p.package_name.clone()
                    }
                }
                _ => String::new(),
            };
            PassLease {
                grant_id: grant.id,
                plan_id,
                starts_at_unix_ms: grant.starts_at_unix_ms,
                ends_at_unix_ms: grant.ends_at_unix_ms,
                granted_minutes: i32::try_from(
                    (grant.ends_at_unix_ms - grant.starts_at_unix_ms) / MINUTE_MS,
                )
                .unwrap_or(i32::MAX),
                reason: grant.reason,
            }
            .encode_to_vec()
        })
        .collect())
}

/// Revokes the specified general pass grant immediately.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] or [`CoreError::Store`] when the runtime cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn general_pass_revoke(files_dir: String, grant_id: String) -> Result<Vec<u8>, CoreError> {
    let mut runtime = read_decoded(&files_dir)?;
    runtime.grants.retain(|grant| grant.id != grant_id);
    write_runtime(&files_dir, &runtime)?;
    Ok(runtime.encode_to_vec())
}

/// Encoded [`GeneralPassRuntime`] from `policy_general_runtime.pb`. Read only. A missing file is empty.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when the file is not a general pass runtime.
/// Returns [`CoreError::Store`] when the file cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn read_general_pass_runtime(files_dir: String) -> Result<Vec<u8>, CoreError> {
    Ok(read_decoded(&files_dir)?.encode_to_vec())
}

/// Daytime general pass grants active at `now`.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] or [`CoreError::Store`] when the runtime cannot be read.
pub(crate) fn active_general_grants(files_dir: &str, now: i64) -> Result<Vec<Grant>, CoreError> {
    Ok(read_decoded(files_dir)?
        .grants
        .into_iter()
        .filter(|grant| {
            general_pass_grant(grant).is_some()
                && grant.starts_at_unix_ms <= now
                && now < grant.ends_at_unix_ms
        })
        .collect())
}

fn general_pass_grant(grant: &Grant) -> Option<&GeneralPassGrant> {
    match grant.scope.as_ref().and_then(|scope| scope.kind.as_ref()) {
        Some(grant_scope::Kind::GeneralPass(pass)) => Some(pass),
        _ => None,
    }
}

fn is_general_pass_request(request: &GrantRequest) -> bool {
    general_pass_of_request(request).is_some()
}

fn general_pass_of_request(request: &GrantRequest) -> Option<&GeneralPassGrant> {
    match request.scope.as_ref().and_then(|scope| scope.kind.as_ref()) {
        Some(grant_scope::Kind::GeneralPass(pass)) => Some(pass),
        _ => None,
    }
}

fn friction_matches(typed: &str, requested_minutes: i32) -> bool {
    let t = typed.trim();
    let expected_param =
        format!("I understand this is a temporary {requested_minutes} minute exception");
    t.eq_ignore_ascii_case(&expected_param)
        || t.eq_ignore_ascii_case("I understand this is a temporary 15 minute exception")
        || t.eq_ignore_ascii_case("I understand this is a temporary exception")
}

fn buddy_grant(
    files_dir: &str,
    package_name: &str,
    domain: &str,
    proof: &[u8],
    runtime: &GeneralPassRuntime,
    now: i64,
    reason: &str,
) -> Result<(Grant, i32), CoreError> {
    let trusted = load_trusted(files_dir);
    let verified = verified_buddies(proof, 1, &trusted, is_general_pass_request)
        .ok_or_else(|| refused("no_approval"))?;

    let pass = general_pass_of_request(&verified.request).ok_or_else(|| refused("wrong_scope"))?;
    if !package_name.is_empty() && pass.package_name != package_name {
        return Err(refused("wrong_target"));
    }
    if !domain.is_empty() && pass.domain != domain {
        return Err(refused("wrong_target"));
    }
    let request_id = verified.request.id.clone();
    if !request_id.is_empty()
        && runtime
            .grants
            .iter()
            .any(|grant| grant.request_id == request_id)
    {
        return Err(refused("already_used"));
    }
    let grant_reason = if !reason.is_empty() {
        reason.to_owned()
    } else if !verified.request.reason.is_empty() {
        verified.request.reason.clone()
    } else {
        "General daytime pass".to_owned()
    };
    let grant = Grant {
        id: format!("pass-general-{now}-{}", runtime.grants.len() + 1),
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::GeneralPass(GeneralPassGrant {
                package_name: package_name.to_owned(),
                domain: domain.to_owned(),
            })),
        }),
        starts_at_unix_ms: now,
        ends_at_unix_ms: 0,
        passed_path_ids: vec!["buddy".to_owned()],
        reason: grant_reason,
        request_id,
        ..Grant::default()
    };
    Ok((grant, verified.minutes))
}

fn trusted_now(files_dir: &str) -> Result<(i64, i32), CoreError> {
    let clock = crate::clock::anchored_clock(files_dir).ok_or_else(|| refused("no_clock"))?;
    if clock.instant_unix_ms <= 0 {
        return Err(refused("no_clock"));
    }
    Ok((clock.instant_unix_ms, clock.offset_minutes.unwrap_or(0)))
}

fn refused(reason: &str) -> CoreError {
    CoreError::Transition {
        reason: reason.to_owned(),
    }
}

fn read_decoded(files_dir: &str) -> Result<GeneralPassRuntime, CoreError> {
    let path = Path::new(files_dir).join(RUNTIME_NAME);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) if bytes.is_empty() => return Ok(GeneralPassRuntime::default()),
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(GeneralPassRuntime::default());
        }
        Err(err) => {
            return Err(CoreError::Store {
                reason: err.to_string(),
            });
        }
    };
    GeneralPassRuntime::decode(bytes.as_slice())
        .map_err(|error| decode_error("GeneralPassRuntime", &error))
}

fn write_runtime(files_dir: &str, runtime: &GeneralPassRuntime) -> Result<(), CoreError> {
    let path = Path::new(files_dir).join(RUNTIME_NAME);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| CoreError::Store {
            reason: err.to_string(),
        })?;
    }
    std::fs::write(&path, runtime.encode_to_vec()).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })
}
