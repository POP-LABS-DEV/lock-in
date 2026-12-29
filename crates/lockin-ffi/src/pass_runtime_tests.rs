use prost::Message;

use lockin_proto::commitment::v1::{
    GeneralPassGrant, GrantDecision, GrantRequest, GrantRequestStatus, GrantScope, grant_scope,
};
use lockin_proto::night::v1::PassLease;

use crate::CoreError;
use crate::pass_runtime::{
    MINUTE_MS, general_pass_active_leases, general_pass_request_lease, general_pass_revoke,
};

const NOW: i64 = 1_700_000_000_000;

struct ClockGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);
impl Drop for ClockGuard {
    fn drop(&mut self) {
        crate::clock::set_test_elapsed(None);
    }
}

fn scratch(name: &str) -> String {
    let path = std::env::temp_dir().join(format!(
        "lockin-general-pass-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("dir");
    path.to_str().expect("utf8").to_owned()
}

fn anchor(dir: &str, at: i64) -> ClockGuard {
    let guard = crate::clock::clock_test_guard();
    crate::clock::set_test_elapsed(Some(1_000));
    crate::clock::note_clock(dir.to_owned(), at, 1_000, 1, 0, false, 0).expect("anchor");
    ClockGuard(guard)
}

fn move_clock(at: i64) {
    crate::clock::set_test_elapsed(Some(1_000 + (at - NOW)));
}

fn general_pass_proof(
    files_dir: &str,
    now: i64,
    package_name: &str,
    domain: &str,
    minutes: i32,
) -> Vec<u8> {
    use lockin_crypto::RelayKey;
    let key = RelayKey::generate();
    let public = key.public_key();
    let request_id = format!("req-{now}");
    let decision = GrantDecision {
        request_id: request_id.clone(),
        status: GrantRequestStatus::Approved as i32,
        approved_minutes: minutes,
        decided_at_unix_ms: now,
        partnership_id: "pair-1".to_owned(),
        ..GrantDecision::default()
    };
    let message = decision.encode_to_vec();
    let signature = key.sign(&message);
    let request = GrantRequest {
        id: request_id,
        reason: "Need work chat".to_owned(),
        custom_minutes: minutes,
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::GeneralPass(GeneralPassGrant {
                package_name: package_name.to_owned(),
                domain: domain.to_owned(),
            })),
        }),
        ..GrantRequest::default()
    };
    let proof = crate::protection_buddy::encode_proof(
        &request,
        &[public],
        &[crate::protection_buddy::ProofPart {
            partner: &public,
            message: &message,
            signature: &signature,
        }],
    );
    assert!(crate::protection_buddy::store_trusted(
        files_dir,
        &[crate::protection_buddy::TrustedBuddy {
            partnership_id: "pair-1".to_owned(),
            public_key: public,
        }],
    ));
    proof
}

#[test]
fn test_buddy_proof_pass_request() {
    let dir = scratch("buddy");
    let _clock = anchor(&dir, NOW);

    let proof = general_pass_proof(&dir, NOW, "com.work.chat", "", 15);
    let lease_bytes = general_pass_request_lease(
        dir.clone(),
        "com.work.chat".to_owned(),
        String::new(),
        proof.clone(),
        String::new(),
        15,
        "Work communication".to_owned(),
    )
    .expect("lease");

    let lease = PassLease::decode(lease_bytes.as_slice()).expect("decode lease");
    assert_eq!(lease.plan_id, "com.work.chat");
    assert_eq!(lease.granted_minutes, 15);
    assert_eq!(lease.starts_at_unix_ms, NOW);
    assert_eq!(lease.ends_at_unix_ms, NOW + 15 * MINUTE_MS);

    let active = general_pass_active_leases(dir.clone()).expect("active");
    assert_eq!(active.len(), 1);

    // Replay attack is rejected
    let replay_err = general_pass_request_lease(
        dir.clone(),
        "com.work.chat".to_owned(),
        String::new(),
        proof,
        String::new(),
        15,
        "Work communication".to_owned(),
    );
    assert!(
        matches!(replay_err, Err(CoreError::Transition { ref reason }) if reason == "already_used")
    );
}

#[test]
fn test_typed_friction_pass_request() {
    let dir = scratch("friction");
    let _clock = anchor(&dir, NOW);

    // Valid friction phrase mints a daytime pass lease
    let friction = "I understand this is a temporary 15 minute exception";
    let lease_bytes = general_pass_request_lease(
        dir.clone(),
        "com.work.chat".to_owned(),
        String::new(),
        Vec::new(),
        friction.to_owned(),
        15,
        "Emergency work reply".to_owned(),
    )
    .expect("friction lease");

    let lease = PassLease::decode(lease_bytes.as_slice()).expect("decode lease");
    assert_eq!(lease.plan_id, "com.work.chat");
    assert_eq!(lease.granted_minutes, 15);
    assert_eq!(lease.starts_at_unix_ms, NOW);
    assert_eq!(lease.ends_at_unix_ms, NOW + 15 * MINUTE_MS);

    // Wrong friction string fails
    let wrong_friction_err = general_pass_request_lease(
        dir.clone(),
        "com.work.chat".to_owned(),
        String::new(),
        Vec::new(),
        "wrong confirmation".to_owned(),
        15,
        String::new(),
    );
    assert!(
        matches!(wrong_friction_err, Err(CoreError::Transition { ref reason }) if reason == "wrong_friction")
    );

    // Missing target fails
    let empty_target_err = general_pass_request_lease(
        dir.clone(),
        String::new(),
        String::new(),
        Vec::new(),
        friction.to_owned(),
        15,
        String::new(),
    );
    assert!(
        matches!(empty_target_err, Err(CoreError::Transition { ref reason }) if reason == "empty_target")
    );

    // Exceeding max minutes fails
    let minutes_err = general_pass_request_lease(
        dir,
        "com.work.chat".to_owned(),
        String::new(),
        Vec::new(),
        friction.to_owned(),
        120,
        String::new(),
    );
    assert!(
        matches!(minutes_err, Err(CoreError::Transition { ref reason }) if reason == "minutes")
    );
}

#[test]
fn test_lease_expiration_after_elapsed_time() {
    let dir = scratch("expiration");
    let _clock = anchor(&dir, NOW);

    let friction = "I understand this is a temporary 15 minute exception";
    let _ = general_pass_request_lease(
        dir.clone(),
        String::new(),
        "github.com".to_owned(),
        Vec::new(),
        friction.to_owned(),
        15,
        "Need docs".to_owned(),
    )
    .expect("lease");

    // Active while time is within 15 minutes
    let active = general_pass_active_leases(dir.clone()).expect("active");
    assert_eq!(active.len(), 1);

    // Active grants through night_runtime::active_grants also sees the daytime grant
    let engine_grants =
        crate::night_runtime::active_grants(&dir, NOW + 5 * MINUTE_MS).expect("active grants");
    assert_eq!(engine_grants.len(), 1);

    // Advance clock past 15 minutes
    move_clock(NOW + 16 * MINUTE_MS);
    let expired_active = general_pass_active_leases(dir.clone()).expect("active");
    assert_eq!(expired_active.len(), 0);

    let expired_engine =
        crate::night_runtime::active_grants(&dir, NOW + 16 * MINUTE_MS).expect("active grants");
    assert_eq!(expired_engine.len(), 0);
}

#[test]
fn test_revocation() {
    let dir = scratch("revocation");
    let _clock = anchor(&dir, NOW);

    let friction = "I understand this is a temporary 15 minute exception";
    let lease_bytes = general_pass_request_lease(
        dir.clone(),
        "com.work.chat".to_owned(),
        String::new(),
        Vec::new(),
        friction.to_owned(),
        15,
        "Quick fix".to_owned(),
    )
    .expect("lease");

    let lease = PassLease::decode(lease_bytes.as_slice()).expect("decode lease");
    assert_eq!(
        general_pass_active_leases(dir.clone())
            .expect("active")
            .len(),
        1
    );

    // Revoke the pass
    general_pass_revoke(dir.clone(), lease.grant_id).expect("revoke");

    // Active leases is now empty immediately
    assert!(
        general_pass_active_leases(dir.clone())
            .expect("active")
            .is_empty()
    );
    assert!(
        crate::night_runtime::active_grants(&dir, NOW)
            .expect("active grants")
            .is_empty()
    );
}
