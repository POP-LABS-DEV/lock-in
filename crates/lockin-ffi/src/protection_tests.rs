use super::*;
use crate::flow_edit;
use crate::flows::GUARD_TAG;
use lockin_proto::commitment::v1::{GrantScope, LevelEditGrant, grant_scope};
use lockin_proto::sync::v1::PolicyBundle;
use std::path::Path;

const NOW: i64 = 1_700_000_000_000;

fn seeded(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("lockin-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.to_str().expect("utf8").to_owned();
    let bundle = crate::startup::device_startup_bundle(
        path.clone(),
        "Google".to_owned(),
        "Pixel 9".to_owned(),
        "com.android.settings".to_owned(),
        1,
    )
    .expect("startup");
    flow_edit::write_bundle(Path::new(&path), &bundle).expect("seed");
    path
}

fn bundle(path: &str) -> PolicyBundle {
    let bytes = flow_edit::read_bundle(Path::new(path)).expect("read");
    PolicyBundle::decode(bytes.as_slice()).expect("bundle")
}

fn guards_on(path: &str) -> Vec<bool> {
    bundle(path)
        .flows
        .iter()
        .filter(|flow| flow.tags.iter().any(|tag| tag == GUARD_TAG))
        .map(|flow| flow.enabled)
        .collect()
}

#[test]
fn turning_on_stores_a_hash_and_turns_the_guards_on() {
    let path = seeded("protect-on");
    assert!(guards_on(&path).iter().all(|on| !on));
    let raised = turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        true,
        60,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    let commitment = Commitment::decode(raised.as_slice()).expect("commitment");
    assert_eq!(commitment.active_level_id, DEMO_LEVEL_ID);
    let level = active_level(&commitment).expect("level");
    assert_eq!(level.lower_delay_minutes, 60);
    let stack = level.unlock.as_ref().expect("unlock");
    assert_eq!(stack.paths.len(), 2);
    let (_, password) = password_paths(stack).next().expect("password");
    assert_eq!(password.salt.len(), 16);
    assert_eq!(password.hash.len(), 32);
    assert_ne!(password.hash, b"correct horse".to_vec());
    assert!(matches!(
        stack.paths[1].kind,
        Some(unlock_path::Kind::Buddy(_))
    ));
    let guards = guards_on(&path);
    assert_ne!(guards.len(), 0);
    assert!(guards.iter().all(|on| *on));
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn a_passphrase_releases_one_held_app_and_leaves_the_level() {
    let path = seeded("app-release");
    turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        false,
        0,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    crate::hold::apply_hold_installs(path.clone(), true, Vec::new(), NOW).expect("hold on");
    let kept = "com.example.kept";
    for app in ["com.example.new", kept] {
        assert!(crate::hold::hold_new_install(path.clone(), app.to_owned(), NOW).expect("hold"));
    }
    assert!(matches!(
        release_held_app(
            path.clone(),
            "com.example.new".to_owned(),
            "gambling".to_owned(),
            "wrong one".to_owned(),
            String::new(),
            Vec::new(),
            false,
            NOW,
            String::new(),
            0,
            String::new(),
            String::new(),
        ),
        Err(CoreError::Transition { reason }) if reason == "wrong_passphrase"
    ));
    release_held_app(
        path.clone(),
        "com.example.new".to_owned(),
        "gambling".to_owned(),
        "correct horse".to_owned(),
        String::new(),
        Vec::new(),
        false,
        NOW,
        String::new(),
        0,
        String::new(),
        String::new(),
    )
    .expect("release");
    let stored = bundle(&path);
    assert_eq!(
        stored.commitment.expect("commitment").active_level_id,
        DEMO_LEVEL_ID
    );
    let flows = flow_edit::read_bundle(Path::new(&path)).expect("bytes");
    let after = PolicyBundle::decode(flows.as_slice()).expect("bundle");
    let held = |app: &str| {
        after.flows.iter().any(|flow| {
            (flow.id == "hold-installs" || flow.id == "classify-block")
                && flow.selects.iter().any(|selector| selector.key == app)
        })
    };
    assert!(!held("com.example.new"));
    assert!(held(kept));
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn off_needs_the_passphrase_and_then_waits() {
    let path = seeded("protect-off");
    turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        false,
        15,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    assert!(
        !check_protection_passphrase(path.clone(), "wrong one".to_owned(), NOW, 0, String::new())
            .unwrap()
    );
    assert!(
        check_protection_passphrase(
            path.clone(),
            " correct horse ".to_owned(),
            NOW,
            0,
            String::new()
        )
        .unwrap()
    );
    assert!(matches!(
        request_protection_off(path.clone(), "wrong one".to_owned(), String::new(), Vec::new(), false, NOW, String::new(), 0, String::new(), String::new(), String::new()),
        Err(CoreError::Transition { reason }) if reason == "wrong_passphrase"
    ));
    assert!(matches!(
        crate::bundle_store::request_stored_lower(path.clone(), OFF_LEVEL_ID.to_owned(), NOW),
        Err(CoreError::Transition { reason }) if reason == "passphrase_required"
    ));
    let waiting = request_protection_off(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        Vec::new(),
        false,
        NOW,
        String::new(),
        0,
        String::new(),
        String::new(),
        String::new(),
    )
    .expect("off");
    let pending = Commitment::decode(waiting.as_slice())
        .expect("commitment")
        .pending
        .expect("pending");
    assert_eq!(pending.to_level_id, OFF_LEVEL_ID);
    assert_eq!(pending.eligible_at_unix_ms, NOW + 15 * 60_000);
    assert!(guards_on(&path).iter().all(|on| *on));
    crate::bundle_store::complete_stored_lower(path.clone(), NOW + 15 * 60_000).expect("complete");
    assert!(guards_on(&path).iter().all(|on| !on));
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn a_short_passphrase_or_no_barrier_is_refused() {
    let path = seeded("protect-refuse");
    assert!(matches!(
        turn_on_protection(path.clone(), "short".to_owned(), String::new(), false, 0, NOW, String::new(), 0, -1, 0, 0, -1, 0, 0, 0),
        Err(CoreError::Transition { reason }) if reason == "short_passphrase"
    ));
    assert!(matches!(
        turn_on_protection(path.clone(), "   ".to_owned(), String::new(), false, 0, NOW, String::new(), 0, -1, 0, 0, -1, 0, 0, 0),
        Err(CoreError::Transition { reason }) if reason == "no_barrier"
    ));
    turn_on_protection(
        path.clone(),
        String::new(),
        String::new(),
        false,
        30,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("wait only");
    assert!(matches!(
        turn_on_protection(path.clone(), String::new(), String::new(), false, 30, NOW, String::new(), 0, -1, 0, 0, -1, 0, 0, 0),
        Err(CoreError::Transition { reason }) if reason == "already_on"
    ));
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn a_wrong_passphrase_locks_out_and_the_count_is_still_there() {
    let path = seeded("protect-lock");
    turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        false,
        0,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    for _ in 0..4 {
        assert!(matches!(
            request_protection_off(path.clone(), "nope".to_owned(), String::new(), Vec::new(), false, NOW, String::new(), 0, String::new(), String::new(), String::new()),
            Err(CoreError::Transition { reason }) if reason == "wrong_passphrase"
        ));
    }
    assert!(matches!(
        request_protection_off(path.clone(), "nope".to_owned(), String::new(), Vec::new(), false, NOW, String::new(), 0, String::new(), String::new(), String::new()),
        Err(CoreError::Transition { reason }) if reason == "locked_out"
    ));
    assert!(matches!(
        request_protection_off(
            path.clone(),
            "correct horse".to_owned(),
            String::new(),
            Vec::new(),
            false,
            NOW,
            String::new(),
         0, String::new(), String::new(),
         String::new()),
        Err(CoreError::Transition { reason }) if reason == "locked_out"
    ));
    let later = NOW + i64::from(LOCKOUT_MINUTES) * 60_000;
    request_protection_off(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        Vec::new(),
        false,
        later,
        String::new(),
        0,
        String::new(),
        String::new(),
        String::new(),
    )
    .expect("after the lockout");
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn buddy_off_needs_the_grant_unless_no_buddy_is_linked() {
    let path = seeded("protect-buddy");
    let raised = turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        true,
        0,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    let commitment = Commitment::decode(raised.as_slice()).expect("commitment");
    let offline = active_unlock(&commitment)
        .and_then(|stack| stack.offline.as_ref())
        .expect("fallback");
    assert_eq!(
        active_unlock(&commitment)
            .expect("unlock")
            .offline_after_minutes,
        15
    );
    assert_eq!(offline.paths.len(), 2);
    assert!(matches!(
        offline.paths[0].kind,
        Some(unlock_path::Kind::Password(_))
    ));
    assert!(matches!(
        &offline.paths[1].kind,
        Some(unlock_path::Kind::Wait(wait)) if wait.minutes == 60
    ));
    assert!(matches!(
        request_protection_off(
            path.clone(),
            "correct horse".to_owned(),
            String::new(),
            Vec::new(),
            true,
            NOW,
            String::new(),
         0, String::new(), String::new(),
         String::new()),
        Err(CoreError::Transition { reason }) if reason == "buddy_required"
    ));
    let stale = protection_grant(NOW - 120_000, NOW - 60_000);
    assert!(matches!(
        request_protection_off(path.clone(), "correct horse".to_owned(), String::new(), stale, true, NOW, String::new(), 0, String::new(), String::new(), String::new()),
        Err(CoreError::Transition { reason }) if reason == "buddy_required"
    ));
    request_protection_off(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        Vec::new(),
        false,
        NOW,
        String::new(),
        0,
        String::new(),
        String::new(),
        String::new(),
    )
    .expect("no buddy linked");
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn a_live_buddy_grant_lets_protection_turn_off() {
    let path = seeded("protect-grant");
    turn_on_protection(
        path.clone(),
        String::new(),
        String::new(),
        true,
        15,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    let ledger = protection_grant(NOW, NOW + 60_000);
    assert!(matches!(
        request_protection_off(
            path.clone(),
            String::new(),
            String::new(),
            ledger,
            true,
            NOW,
            String::new(),
            0,
            String::new(),
            String::new(),
            String::new(),),
        Err(CoreError::Transition { reason }) if reason == "buddy_required"
    ));
    assert!(matches!(
        request_protection_off(
            path.clone(),
            String::new(),
            String::new(),
            night_pass_proof(&path, NOW),
            true,
            NOW,
            String::new(),
            0,
            String::new(),
            String::new(),
            String::new(),),
        Err(CoreError::Transition { reason }) if reason == "buddy_required"
    ));
    let late = NOW + 30 * 60_000;
    assert!(matches!(
        request_protection_off(
            path.clone(),
            String::new(),
            String::new(),
            protection_proof(&path, NOW),
            true,
            late,
            String::new(),
            0,
            String::new(),
            String::new(),
            String::new(),),
        Err(CoreError::Transition { reason }) if reason == "buddy_required"
    ));
    let waiting = request_protection_off(
        path.clone(),
        String::new(),
        String::new(),
        protection_proof(&path, NOW),
        true,
        NOW,
        String::new(),
        0,
        String::new(),
        String::new(),
        String::new(),
    )
    .expect("off");
    let pending = Commitment::decode(waiting.as_slice())
        .expect("commitment")
        .pending
        .expect("pending");
    assert_eq!(pending.to_level_id, OFF_LEVEL_ID);
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn turning_on_with_only_a_trusted_secret_stores_the_hash() {
    let path = seeded("protect-trusted");
    let secret = "held by sam";
    let raised = turn_on_protection(
        path.clone(),
        String::new(),
        String::new(),
        false,
        60,
        NOW,
        secret.to_owned(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    let commitment = Commitment::decode(raised.as_slice()).expect("commitment");
    assert_eq!(commitment.active_level_id, DEMO_LEVEL_ID);
    let stack = active_unlock(&commitment).expect("unlock");
    assert_eq!(stack.paths.len(), 1);
    assert!(stack.offline.is_none());
    let Some(unlock_path::Kind::TrustedPerson(trusted)) = &stack.paths[0].kind else {
        panic!("trusted path");
    };
    assert_eq!(stack.paths[0].id, TRUSTED_PERSON_PATH_ID);
    assert_eq!(trusted.salt.len(), 16);
    assert_eq!(trusted.hash.len(), 32);
    assert_ne!(trusted.hash, secret.as_bytes());
    let stored = crate::flow_edit::read_bundle(Path::new(&path)).expect("bundle");
    assert!(
        !stored
            .windows(secret.len())
            .any(|window| window == secret.as_bytes())
    );
    let guards = guards_on(&path);
    assert_ne!(guards.len(), 0);
    assert!(guards.iter().all(|on| *on));
    assert!(matches!(
        crate::bundle_store::request_stored_lower(path.clone(), OFF_LEVEL_ID.to_owned(), NOW),
        Err(CoreError::Transition { reason }) if reason == "trusted_secret_required"
    ));
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn a_short_trusted_secret_is_refused() {
    let path = seeded("protect-trusted-short");
    assert!(matches!(
        turn_on_protection(path.clone(), String::new(), String::new(), false, 0, NOW, "short".to_owned(), 0, -1, 0, 0, -1, 0, 0, 0),
        Err(CoreError::Transition { reason }) if reason == "short_trusted_secret"
    ));
    let _ = std::fs::remove_dir_all(&path);
}

fn six_wrong_trusted_secrets_leave_no_strike(path: &str) {
    for _ in 0..6 {
        assert!(matches!(
            request_protection_off(
                path.to_owned(),
                "correct horse".to_owned(),
                String::new(),
                Vec::new(),
                true,
                NOW,
                "not the secret".to_owned(),
                0,
                String::new(),
                String::new(),
                String::new(),
            ),
            Err(CoreError::Transition { reason }) if reason == "wrong_trusted_secret"
        ));
    }
    let strikes = std::fs::read(Path::new(path).join(STRIKES_NAME)).unwrap_or_default();
    assert_eq!(decode_strikes(&strikes).unwrap_or_default(), []);
}

#[test]
fn the_right_trusted_secret_skips_the_passphrase_and_the_buddy_grant() {
    let path = seeded("protect-trusted-off");
    let secret = "held by sam";
    let raised = turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        true,
        60,
        NOW,
        secret.to_owned(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    let commitment = Commitment::decode(raised.as_slice()).expect("commitment");
    let stack = active_unlock(&commitment).expect("unlock");
    assert_eq!(stack.paths.len(), 3);
    let offline = stack.offline.as_ref().expect("fallback");
    assert_eq!(stack.offline_after_minutes, 15);
    assert_eq!(offline.paths.len(), 2);
    assert!(matches!(
        offline.paths[0].kind,
        Some(unlock_path::Kind::Password(_))
    ));
    assert!(matches!(
        &offline.paths[1].kind,
        Some(unlock_path::Kind::Wait(wait)) if wait.minutes == 60
    ));
    assert!(
        !check_trusted_secret(
            path.clone(),
            "not the secret".to_owned(),
            NOW,
            0,
            String::new()
        )
        .unwrap()
    );
    assert!(
        check_trusted_secret(path.clone(), format!(" {secret} "), NOW, 0, String::new()).unwrap()
    );
    six_wrong_trusted_secrets_leave_no_strike(&path);
    assert!(matches!(
        crate::bundle_store::request_stored_lower(path.clone(), OFF_LEVEL_ID.to_owned(), NOW),
        Err(CoreError::Transition { reason }) if reason == "trusted_secret_required"
    ));
    assert!(matches!(
        request_protection_off(
            path.clone(),
            "nope".to_owned(),
            String::new(),
            Vec::new(),
            false,
            NOW,
            String::new(),
         0, String::new(), String::new(),
         String::new()),
        Err(CoreError::Transition { reason }) if reason == "wrong_passphrase"
    ));
    let waiting = request_protection_off(
        path.clone(),
        String::new(),
        String::new(),
        Vec::new(),
        true,
        NOW,
        secret.to_owned(),
        0,
        String::new(),
        String::new(),
        String::new(),
    )
    .expect("off");
    let pending = Commitment::decode(waiting.as_slice())
        .expect("commitment")
        .pending
        .expect("pending");
    assert_eq!(pending.to_level_id, OFF_LEVEL_ID);
    assert_eq!(pending.eligible_at_unix_ms, NOW + 60 * 60_000);
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn a_sentence_is_stored_as_the_phrase_and_must_match() {
    let path = seeded("protect-phrase");
    let raised = turn_on_protection(
        path.clone(),
        String::new(),
        "  stay with me  ".to_owned(),
        false,
        0,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    let commitment = Commitment::decode(raised.as_slice()).expect("commitment");
    let stack = active_unlock(&commitment).expect("unlock");
    assert_eq!(stack.paths.len(), 1);
    let Some(unlock_path::Kind::Phrase(phrase)) = &stack.paths[0].kind else {
        panic!("phrase path");
    };
    assert_eq!(stack.paths[0].id, PHRASE_PATH_ID);
    assert_eq!(phrase.phrase, "stay with me");
    let stored = crate::flow_edit::read_bundle(Path::new(&path)).expect("bundle");
    assert!(
        stored
            .windows("stay with me".len())
            .any(|window| window == b"stay with me")
    );
    assert!(
        check_protection_phrase(
            path.clone(),
            " stay with me ".to_owned(),
            NOW,
            0,
            String::new()
        )
        .unwrap()
    );
    assert!(
        !check_protection_phrase(
            path.clone(),
            "Stay with me".to_owned(),
            NOW,
            0,
            String::new()
        )
        .unwrap()
    );
    for _ in 0..6 {
        assert!(matches!(
            request_protection_off(
                path.clone(),
                String::new(),
                "nope nope nope".to_owned(),
                Vec::new(),
                false,
                NOW,
                String::new(),
             0, String::new(), String::new(),
             String::new()),
            Err(CoreError::Transition { reason }) if reason == "wrong_sentence"
        ));
    }
    let strikes = std::fs::read(Path::new(&path).join(STRIKES_NAME)).unwrap_or_default();
    assert_eq!(decode_strikes(&strikes).unwrap_or_default(), []);
    request_protection_off(
        path.clone(),
        String::new(),
        "stay with me".to_owned(),
        Vec::new(),
        false,
        NOW,
        String::new(),
        0,
        String::new(),
        String::new(),
        String::new(),
    )
    .expect("off");
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn a_short_blank_or_long_sentence_is_refused_and_twelve_is_kept() {
    let path = seeded("protect-sentence-len");
    assert!(matches!(
        turn_on_protection(
            path.clone(),
            String::new(),
            "short".to_owned(),
            false,
            0,
            NOW,
            String::new(),
         0, -1, 0, 0, -1, 0, 0, 0),
        Err(CoreError::Transition { reason }) if reason == "short_sentence"
    ));
    assert!(matches!(
        turn_on_protection(
            path.clone(),
            String::new(),
            "   ".to_owned(),
            false,
            0,
            NOW,
            String::new(),
         0, -1, 0, 0, -1, 0, 0, 0),
        Err(CoreError::Transition { reason }) if reason == "empty_sentence"
    ));
    assert!(matches!(
        turn_on_protection(
            path.clone(),
            String::new(),
            "a".repeat(3001),
            false,
            0,
            NOW,
            String::new(),
         0, -1, 0, 0, -1, 0, 0, 0),
        Err(CoreError::Transition { reason }) if reason == "long_sentence"
    ));
    let twelve = "abcdefghijkl";
    let raised = turn_on_protection(
        path.clone(),
        String::new(),
        twelve.to_owned(),
        false,
        0,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("twelve");
    let commitment = Commitment::decode(raised.as_slice()).expect("commitment");
    let stack = active_unlock(&commitment).expect("unlock");
    let Some(unlock_path::Kind::Phrase(phrase)) = &stack.paths[0].kind else {
        panic!("phrase path");
    };
    assert_eq!(phrase.phrase, twelve);
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn offline_is_a_wait_when_no_passphrase_was_set() {
    let path = seeded("protect-phrase-buddy");
    let raised = turn_on_protection(
        path.clone(),
        String::new(),
        "stay with me please".to_owned(),
        true,
        0,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    let commitment = Commitment::decode(raised.as_slice()).expect("commitment");
    let stack = active_unlock(&commitment).expect("unlock");
    assert_eq!(stack.paths.len(), 2);
    assert!(matches!(
        stack.paths[0].kind,
        Some(unlock_path::Kind::Phrase(_))
    ));
    assert!(matches!(
        stack.paths[1].kind,
        Some(unlock_path::Kind::Buddy(_))
    ));
    let offline = stack.offline.as_ref().expect("fallback");
    assert_eq!(stack.offline_after_minutes, 15);
    assert_eq!(offline.paths.len(), 1);
    assert!(matches!(
        &offline.paths[0].kind,
        Some(unlock_path::Kind::Wait(wait)) if wait.minutes == 60
    ));
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn the_passphrase_is_checked_before_the_sentence() {
    let path = seeded("protect-both");
    turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
        "stay with me please".to_owned(),
        false,
        0,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    assert!(matches!(
        request_protection_off(
            path.clone(),
            "nope".to_owned(),
            "stay with me please".to_owned(),
            Vec::new(),
            false,
            NOW,
            String::new(),
         0, String::new(), String::new(),
         String::new()),
        Err(CoreError::Transition { reason }) if reason == "wrong_passphrase"
    ));
    assert!(matches!(
        request_protection_off(
            path.clone(),
            "correct horse".to_owned(),
            "not the sentence".to_owned(),
            Vec::new(),
            false,
            NOW,
            String::new(),
         0, String::new(), String::new(),
         String::new()),
        Err(CoreError::Transition { reason }) if reason == "wrong_sentence"
    ));
    request_protection_off(
        path.clone(),
        "correct horse".to_owned(),
        " stay with me please ".to_owned(),
        Vec::new(),
        false,
        NOW,
        String::new(),
        0,
        String::new(),
        String::new(),
        String::new(),
    )
    .expect("off");
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn a_trusted_secret_turns_off_without_the_sentence() {
    let path = seeded("protect-trusted-phrase");
    turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
        "stay with me please".to_owned(),
        true,
        0,
        NOW,
        "held by sam".to_owned(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    request_protection_off(
        path.clone(),
        String::new(),
        String::new(),
        Vec::new(),
        true,
        NOW,
        "held by sam".to_owned(),
        0,
        String::new(),
        String::new(),
        String::new(),
    )
    .expect("trusted off");
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn a_chosen_length_is_stored_and_a_bad_length_is_refused() {
    let path = seeded("protect-typed");
    for length in [63, 3073] {
        assert!(matches!(
            turn_on_protection(
                path.clone(),
                String::new(),
                String::new(),
                false,
                0,
                NOW,
                String::new(),
                0,
                -1,
                0,
                0,
                -1,
                0,
                0,
                length,
            ),
            Err(CoreError::Transition { reason }) if reason == "typed_length"
        ));
    }
    let raised = turn_on_protection(
        path.clone(),
        String::new(),
        String::new(),
        false,
        0,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        64,
    )
    .expect("on");
    let commitment = Commitment::decode(raised.as_slice()).expect("commitment");
    let stack = active_unlock(&commitment).expect("unlock");
    assert_eq!(stack.paths.len(), 1);
    let Some(unlock_path::Kind::TypedText(text)) = &stack.paths[0].kind else {
        panic!("typed path");
    };
    assert_eq!(stack.paths[0].id, TYPED_TEXT_PATH_ID);
    assert!(text.random);
    assert_eq!(text.custom, "");
    assert_eq!(text.length, 64);
    assert!(guards_on(&path).iter().all(|on| *on));
    let plain = seeded("protect-typed-none");
    let raised = turn_on_protection(
        plain.clone(),
        "correct horse".to_owned(),
        String::new(),
        false,
        0,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("passphrase only");
    let commitment = Commitment::decode(raised.as_slice()).expect("commitment");
    let stack = active_unlock(&commitment).expect("unlock");
    assert!(
        stack
            .paths
            .iter()
            .all(|path| { !matches!(path.kind, Some(unlock_path::Kind::TypedText(_))) })
    );
    let _ = std::fs::remove_dir_all(&path);
    let _ = std::fs::remove_dir_all(&plain);
}

#[test]
fn typed_challenge_holds_until_the_exact_line_and_a_miss_does_not_lower() {
    let path = seeded("protect-typed-check");
    turn_on_protection(
        path.clone(),
        String::new(),
        String::new(),
        false,
        0,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        64,
    )
    .expect("on");
    let line = crate::typed_challenge::typed_challenge(path.clone()).expect("line");
    assert_eq!(line.chars().count(), 64);
    assert!(
        line.chars()
            .all(|ch| { crate::typed_challenge::TYPED_ALPHABET.contains(ch) })
    );
    assert_eq!(
        crate::typed_challenge::typed_challenge(path.clone()).expect("same"),
        line
    );
    assert!(!crate::typed_challenge::check_typed(path.clone(), "WRONG".to_owned(), NOW).unwrap());
    assert_eq!(
        crate::typed_challenge::typed_challenge(path.clone()).expect("kept"),
        line
    );
    assert!(crate::typed_challenge::check_typed(path.clone(), line.clone(), NOW).unwrap());
    assert!(!Path::new(&path).join("policy_typed_challenge").exists());
    assert!(matches!(
        request_protection_off(
            path.clone(),
            String::new(),
            String::new(),
            Vec::new(),
            false,
            NOW,
            String::new(),
            0,
            String::new(),
            "not-the-line".to_owned(),
            String::new(),),
        Err(CoreError::Transition { reason }) if reason == "wrong_typed"
    ));
    let still = stored_commitment(&path).expect("still on");
    assert_eq!(still.active_level_id, DEMO_LEVEL_ID);
    assert!(still.pending.is_none());
    let waiting = request_protection_off(
        path.clone(),
        String::new(),
        String::new(),
        Vec::new(),
        false,
        NOW,
        String::new(),
        0,
        String::new(),
        line,
        String::new(),
    )
    .expect("lower");
    let lowered = Commitment::decode(waiting.as_slice()).expect("commitment");
    assert_eq!(lowered.active_level_id, OFF_LEVEL_ID);
    assert!(lowered.pending.is_none());
    assert!(!Path::new(&path).join("policy_typed_challenge").exists());
    assert!(!Path::new(&path).join("policy_typed_accepted").exists());
    let _ = std::fs::remove_dir_all(&path);
}

fn weekday_window_is_on(path: &str, open: i64) {
    assert!(matches!(
        turn_on_protection(
            path.to_owned(),
            "correct horse".to_owned(),
            String::new(),
            false,
            60,
            open,
            String::new(),
            0,
            9 * 60,
            9 * 60,
            1,
            -1,
            0,
            0,
            0,
        ),
        Err(CoreError::Transition { reason }) if reason == "window_times"
    ));
    assert!(matches!(
        turn_on_protection(
            path.to_owned(),
            "correct horse".to_owned(),
            String::new(),
            false,
            60,
            open,
            String::new(),
            0,
            9 * 60,
            17 * 60,
            0,
            -1,
            0,
            0,
            0,
        ),
        Err(CoreError::Transition { reason }) if reason == "window_days"
    ));
    let raised = turn_on_protection(
        path.to_owned(),
        "correct horse".to_owned(),
        String::new(),
        true,
        60,
        open,
        String::new(),
        0,
        9 * 60,
        17 * 60,
        1,
        9 * 60,
        17 * 60,
        1,
        0,
    )
    .expect("on");
    let commitment = Commitment::decode(raised.as_slice()).expect("commitment");
    let stack = active_unlock(&commitment).expect("unlock");
    let Some(unlock_path::Kind::Window(password_window)) = &stack.paths[0].kind else {
        panic!("password window");
    };
    assert!(matches!(
        password_window.method,
        Some(window_path::Method::Password(_))
    ));
    assert_eq!(password_window.windows[0].days, vec![1]);
    assert_eq!(password_window.windows[0].start_minute, 9 * 60);
    assert_eq!(password_window.windows[0].end_minute, 17 * 60);
    let Some(unlock_path::Kind::Window(buddy_window)) =
        stack.paths.last().and_then(|path| path.kind.as_ref())
    else {
        panic!("buddy window");
    };
    assert!(matches!(
        buddy_window.method,
        Some(window_path::Method::Buddy(_))
    ));
}

#[test]
fn a_closed_window_does_not_strike_or_start_the_wait() {
    let path = seeded("protect-window");
    let open = monday_at(10 * 60);
    let closed = monday_at(18 * 60);
    weekday_window_is_on(&path, open);

    assert!(matches!(
        request_protection_off(
            path.clone(),
            "nope".to_owned(),
            String::new(),
            Vec::new(),
            true,
            closed,
            String::new(),
            0,
            String::new(),
            String::new(),
            String::new(),),
        Err(CoreError::Transition { reason }) if reason == "outside_window"
    ));
    let stored = stored_commitment(&path).expect("stored");
    assert!(stored.pending.is_none());
    assert_eq!(strike_rows(&path), []);
    assert!(
        !check_protection_passphrase(
            path.clone(),
            "correct horse".to_owned(),
            closed,
            0,
            String::new()
        )
        .unwrap()
    );
    assert_eq!(strike_rows(&path), []);

    let proof = protection_proof(&path, open);
    assert!(matches!(
        request_protection_off(
            path.clone(),
            "nope".to_owned(),
            String::new(),
            proof.clone(),
            true,
            open,
            String::new(),
            0,
            String::new(),
            String::new(),
            String::new(),),
        Err(CoreError::Transition { reason }) if reason == "wrong_passphrase"
    ));
    assert_eq!(strike_rows(&path).len(), 1);
    let waiting = request_protection_off(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        proof,
        true,
        open,
        String::new(),
        0,
        String::new(),
        String::new(),
        String::new(),
    )
    .expect("lower");
    let pending = Commitment::decode(waiting.as_slice())
        .expect("commitment")
        .pending
        .expect("pending");
    assert_eq!(pending.to_level_id, OFF_LEVEL_ID);
    assert_eq!(pending.eligible_at_unix_ms, open + 60 * 60_000);
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn setup_chips_stay_on_the_level_delay() {
    for minutes in [0, 5, 15, 30, 60, 120, 240, 720, 1440] {
        let path = seeded(&format!("protect-chip-{minutes}"));
        let raised = turn_on_protection(
            path.clone(),
            "correct horse".to_owned(),
            String::new(),
            false,
            minutes,
            NOW,
            String::new(),
            0,
            -1,
            0,
            0,
            -1,
            0,
            0,
            0,
        )
        .expect("on");
        let commitment = Commitment::decode(raised.as_slice()).expect("commitment");
        let level = active_level(&commitment).expect("level");
        assert_eq!(level.lower_delay_minutes, minutes);
        assert_eq!(level.unlock.as_ref().expect("unlock").routes, []);
        let waiting = request_protection_off(
            path.clone(),
            "correct horse".to_owned(),
            String::new(),
            Vec::new(),
            false,
            NOW,
            String::new(),
            0,
            String::new(),
            String::new(),
            String::new(),
        )
        .expect("start");
        if minutes == 0 {
            let done = Commitment::decode(waiting.as_slice()).expect("commitment");
            assert_eq!(done.active_level_id, OFF_LEVEL_ID);
            assert!(done.pending.is_none());
            assert!(guards_on(&path).iter().all(|on| !on));
            crate::bundle_store::complete_stored_lower(path.clone(), NOW).expect("again");
            let again = stored_commitment(&path).expect("stored");
            assert_eq!(again.active_level_id, OFF_LEVEL_ID);
            assert!(again.pending.is_none());
            let _ = std::fs::remove_dir_all(&path);
            continue;
        }
        let pending = Commitment::decode(waiting.as_slice())
            .expect("commitment")
            .pending
            .expect("pending");
        let eligible = NOW + i64::from(minutes) * 60_000;
        assert_eq!(pending.eligible_at_unix_ms, eligible);
        assert!(matches!(
            crate::bundle_store::complete_stored_lower(path.clone(), eligible - 1),
            Err(CoreError::Transition { reason }) if reason == "not_eligible"
        ));
        let stored = stored_commitment(&path).expect("stored");
        assert_eq!(stored.active_level_id, DEMO_LEVEL_ID);
        assert!(stored.pending.is_some());
        let _ = std::fs::remove_dir_all(&path);
    }
}

#[test]
fn a_wait_route_stamps_the_pending_clock_and_does_not_finish_itself() {
    let path = seeded("protect-wait-route");
    let raised = turn_on_protection_route(
        path.clone(),
        String::new(),
        String::new(),
        false,
        15,
        NOW,
        String::new(),
        true,
        0,
    )
    .expect("on");
    let commitment = Commitment::decode(raised.as_slice()).expect("commitment");
    let level = active_level(&commitment).expect("level");
    assert_eq!(level.lower_delay_minutes, 0);
    let stack = level.unlock.as_ref().expect("unlock");
    assert_eq!(stack.paths, []);
    assert_eq!(stack.routes.len(), 1);
    assert_eq!(stack.routes[0].id, WAIT_ROUTE_ID);
    assert_eq!(stack.routes[0].steps.len(), 1);
    assert!(matches!(
        stack.routes[0].steps[0].kind,
        Some(unlock_path::Kind::Wait(WaitPath { minutes: 15 }))
    ));
    assert!(matches!(
        crate::bundle_store::request_stored_lower(path.clone(), OFF_LEVEL_ID.to_owned(), NOW),
        Err(CoreError::Transition { reason }) if reason == "route_wait"
    ));
    let waiting = request_protection_off(
        path.clone(),
        String::new(),
        String::new(),
        Vec::new(),
        false,
        NOW,
        String::new(),
        0,
        WAIT_ROUTE_ID.to_owned(),
        String::new(),
        String::new(),
    )
    .expect("start");
    let started = Commitment::decode(waiting.as_slice()).expect("commitment");
    assert_eq!(started.active_level_id, DEMO_LEVEL_ID);
    let pending = started.pending.expect("pending");
    let eligible = NOW + 15 * 60_000;
    assert_eq!(pending.eligible_at_unix_ms, eligible);
    assert!(matches!(
        crate::bundle_store::complete_stored_lower(path.clone(), eligible - 1),
        Err(CoreError::Transition { reason }) if reason == "not_eligible"
    ));
    let held = stored_commitment(&path).expect("held");
    assert_eq!(held.active_level_id, DEMO_LEVEL_ID);
    crate::bundle_store::complete_stored_lower(path.clone(), eligible).expect("eligible");
    assert_eq!(
        stored_commitment(&path).expect("off").active_level_id,
        OFF_LEVEL_ID
    );
    let _ = std::fs::remove_dir_all(&path);
}

fn stacked_route_wait_is_refused() {
    let stacked = seeded("protect-wait-stacked");
    turn_on_protection_route(
        stacked.clone(),
        String::new(),
        String::new(),
        false,
        15,
        NOW,
        String::new(),
        true,
        0,
    )
    .expect("on");
    let mut commitment = stored_commitment(&stacked).expect("stored");
    for level in &mut commitment.levels {
        if level.id == DEMO_LEVEL_ID {
            level.lower_delay_minutes = 15;
        }
    }
    store_commitment(&stacked, commitment).expect("rewrite");
    assert!(matches!(
        request_protection_off(
            stacked.clone(),
            String::new(),
            String::new(),
            Vec::new(),
            false,
            NOW,
            String::new(),
            0,
            WAIT_ROUTE_ID.to_owned(),
            String::new(),
            String::new(),
        ),
        Err(CoreError::Transition { reason }) if reason == "stacked_delay"
    ));
    assert!(
        stored_commitment(&stacked)
            .expect("stored")
            .pending
            .is_none()
    );
    let _ = std::fs::remove_dir_all(&stacked);
}

#[test]
fn a_route_wait_does_not_start_until_the_passphrase_passes_and_does_not_stack() {
    let path = seeded("protect-wait-after");
    let raised = turn_on_protection_route(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        false,
        15,
        NOW,
        String::new(),
        false,
        0,
    )
    .expect("on");
    let commitment = Commitment::decode(raised.as_slice()).expect("commitment");
    let stack = active_unlock(&commitment).expect("unlock");
    assert_eq!(stack.routes[0].steps.len(), 2);
    assert!(matches!(
        stack.routes[0].steps[0].kind,
        Some(unlock_path::Kind::Password(_))
    ));
    assert!(matches!(
        request_protection_off(
            path.clone(),
            "nope".to_owned(),
            String::new(),
            Vec::new(),
            false,
            NOW,
            String::new(),
            0,
            WAIT_ROUTE_ID.to_owned(),
            String::new(),
            String::new(),),
        Err(CoreError::Transition { reason }) if reason == "wrong_passphrase"
    ));
    let blocked = stored_commitment(&path).expect("blocked");
    assert!(blocked.pending.is_none());
    assert_eq!(blocked.active_level_id, DEMO_LEVEL_ID);
    let waiting = request_protection_off(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        Vec::new(),
        false,
        NOW + 5_000,
        String::new(),
        0,
        WAIT_ROUTE_ID.to_owned(),
        String::new(),
        String::new(),
    )
    .expect("start");
    let pending = Commitment::decode(waiting.as_slice())
        .expect("commitment")
        .pending
        .expect("pending");
    assert_eq!(pending.eligible_at_unix_ms, NOW + 5_000 + 15 * 60_000);
    assert_eq!(
        stored_commitment(&path)
            .expect("stored")
            .levels
            .iter()
            .find(|level| level.id == DEMO_LEVEL_ID)
            .expect("level")
            .lower_delay_minutes,
        0
    );

    stacked_route_wait_is_refused();
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn a_relay_down_for_fifteen_minutes_uses_the_offline_stack() {
    let path = seeded("protect-offline-down");
    turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        true,
        15,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    let lost = NOW - 15 * 60_000;
    crate::relay_note::note_relay(path.clone(), false, lost).expect("down");
    let proof = protection_proof(&path, NOW);
    assert!(matches!(
        request_protection_off(
            path.clone(),
            "nope".to_owned(),
            String::new(),
            proof.clone(),
            true,
            NOW,
            String::new(),
            0,
            String::new(),
            String::new(),
            String::new(),),
        Err(CoreError::Transition { reason }) if reason == "wrong_passphrase"
    ));
    assert!(stored_commitment(&path).expect("stored").pending.is_none());
    assert!(matches!(
        request_protection_off(
            path.clone(),
            "correct horse".to_owned(),
            String::new(),
            proof.clone(),
            true,
            NOW,
            String::new(),
            0,
            String::new(),
            String::new(),
            String::new(),),
        Err(CoreError::Transition { reason }) if reason == "offline_wait"
    ));
    assert!(stored_commitment(&path).expect("stored").pending.is_none());
    let later = NOW + 60 * 60_000;
    let waiting = request_protection_off(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        proof,
        true,
        later,
        String::new(),
        0,
        String::new(),
        String::new(),
        String::new(),
    )
    .expect("level wait");
    let pending = Commitment::decode(waiting.as_slice())
        .expect("commitment")
        .pending
        .expect("pending");
    assert_eq!(pending.to_level_id, OFF_LEVEL_ID);
    assert_eq!(pending.eligible_at_unix_ms, later + 15 * 60_000);
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn inside_fifteen_minutes_the_signed_buddy_proof_still_applies() {
    let path = seeded("protect-offline-early");
    turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        true,
        15,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    let lost = NOW - 15 * 60_000 + 1;
    crate::relay_note::note_relay(path.clone(), false, lost).expect("down");
    assert!(
        request_protection_off(
            path.clone(),
            "correct horse".to_owned(),
            String::new(),
            protection_proof(&path, NOW),
            true,
            NOW,
            String::new(),
            0,
            String::new(),
            String::new(),
            String::new(),
        )
        .is_ok()
    );
    let pending = stored_commitment(&path)
        .expect("stored")
        .pending
        .expect("pending");
    assert_eq!(pending.eligible_at_unix_ms, NOW + 15 * 60_000);
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn an_unlinked_buddy_skips_the_offline_stack() {
    let path = seeded("protect-offline-unlinked");
    turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        true,
        15,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    let lost = NOW - 60 * 60_000;
    crate::relay_note::note_relay(path.clone(), false, lost).expect("down");
    let waiting = request_protection_off(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        Vec::new(),
        false,
        NOW,
        String::new(),
        0,
        String::new(),
        String::new(),
        String::new(),
    )
    .expect("skipped");
    let pending = Commitment::decode(waiting.as_slice())
        .expect("commitment")
        .pending
        .expect("pending");
    assert_eq!(pending.eligible_at_unix_ms, NOW + 15 * 60_000);
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn a_passphrase_only_offline_clone_still_requires_the_buddy() {
    let path = seeded("protect-offline-old");
    turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        true,
        15,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    let mut commitment = stored_commitment(&path).expect("commitment");
    let active = commitment.active_level_id.clone();
    let stack = commitment
        .levels
        .iter_mut()
        .find(|level| level.id == active)
        .and_then(|level| level.unlock.as_mut())
        .expect("unlock");
    let password = stack.offline.as_ref().expect("offline").paths[0].clone();
    stack.offline_after_minutes = 0;
    stack.offline = Some(Box::new(BarrierStack {
        paths: vec![password],
        ..BarrierStack::default()
    }));
    store_commitment(&path, commitment).expect("store");
    crate::relay_note::note_relay(path.clone(), false, NOW - 20 * 60_000).expect("down");
    assert!(matches!(
        request_protection_off(
            path.clone(),
            "correct horse".to_owned(),
            String::new(),
            Vec::new(),
            true,
            NOW,
            String::new(),
            0,
            String::new(),
            String::new(),
            String::new(),),
        Err(CoreError::Transition { reason }) if reason == "buddy_required"
    ));
    assert!(matches!(
        request_protection_off(
            path.clone(),
            "correct horse".to_owned(),
            String::new(),
            protection_grant(NOW, NOW + 60_000),
            true,
            NOW,
            String::new(),
            0,
            String::new(),
            String::new(),
            String::new(),),
        Err(CoreError::Transition { reason }) if reason == "buddy_required"
    ));
    let waiting = request_protection_off(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        protection_proof(&path, NOW),
        true,
        NOW,
        String::new(),
        0,
        String::new(),
        String::new(),
        String::new(),
    )
    .expect("buddy proof");
    let pending = Commitment::decode(waiting.as_slice())
        .expect("commitment")
        .pending
        .expect("pending");
    assert_eq!(pending.eligible_at_unix_ms, NOW + 15 * 60_000);
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn the_night_pass_offline_path_cannot_turn_protection_off() {
    let path = seeded("protect-offline-night");
    turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        true,
        0,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    let mut commitment = stored_commitment(&path).expect("commitment");
    let active = commitment.active_level_id.clone();
    let stack = commitment
        .levels
        .iter_mut()
        .find(|level| level.id == active)
        .and_then(|level| level.unlock.as_mut())
        .expect("unlock");
    stack.offline_after_minutes = 15;
    stack.offline = Some(Box::new(BarrierStack {
        paths: vec![
            UnlockPath {
                id: "offline-wait".to_owned(),
                kind: Some(unlock_path::Kind::Wait(WaitPath { minutes: 60 })),
            },
            UnlockPath {
                id: "offline-type".to_owned(),
                kind: Some(unlock_path::Kind::TypedText(TypedTextPath {
                    custom: "I still want this open.".to_owned(),
                    ..TypedTextPath::default()
                })),
            },
        ],
        ..BarrierStack::default()
    }));
    store_commitment(&path, commitment).expect("store");
    crate::relay_note::note_relay(path.clone(), false, NOW - 20 * 60_000).expect("down");
    assert!(matches!(
        request_protection_off(
            path.clone(),
            "correct horse".to_owned(),
            "I still want this open.".to_owned(),
            night_pass_proof(&path, NOW),
            true,
            NOW + 60 * 60_000,
            String::new(),
            0,
            String::new(),
            "I still want this open.".to_owned(),
            String::new(),),
        Err(CoreError::Transition { reason }) if reason == "buddy_required"
    ));
    assert!(stored_commitment(&path).expect("stored").pending.is_none());
    let _ = std::fs::remove_dir_all(&path);
}

fn monday_at(minute: i64) -> i64 {
    // 2024-01-01 00:00 UTC was a Monday.
    1_704_067_200_000 + minute * 60_000
}

fn strike_rows(path: &str) -> Vec<(String, i32, i64)> {
    let bytes = std::fs::read(Path::new(path).join(STRIKES_NAME)).unwrap_or_default();
    decode_strikes(&bytes).unwrap_or_default()
}

fn protection_grant(start: i64, end: i64) -> Vec<u8> {
    use lockin_proto::commitment::v1::Grant;
    Grant {
        reason: crate::protection_buddy::PROTECTION_GRANT_REASON.to_owned(),
        starts_at_unix_ms: start,
        ends_at_unix_ms: end,
        passed_path_ids: vec![BUDDY_PATH_ID.to_owned()],
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::LevelEdit(LevelEditGrant::default())),
        }),
        ..Grant::default()
    }
    .encode_to_vec()
}

fn protection_proof(files_dir: &str, now: i64) -> Vec<u8> {
    signed_proof(files_dir, now, false)
}

pub(crate) fn night_pass_proof(files_dir: &str, now: i64) -> Vec<u8> {
    signed_proof(files_dir, now, true)
}

fn signed_proof(files_dir: &str, now: i64, night: bool) -> Vec<u8> {
    use lockin_crypto::RelayKey;
    use lockin_proto::commitment::v1::{
        GrantDecision, GrantRequest, GrantRequestStatus, NightPassGrant,
    };
    let key = RelayKey::generate();
    let public = key.public_key();
    let decision = GrantDecision {
        request_id: "req-1".to_owned(),
        status: GrantRequestStatus::Approved as i32,
        approved_minutes: 30,
        decided_at_unix_ms: now,
        partnership_id: "pair-1".to_owned(),
        ..GrantDecision::default()
    };
    let message = decision.encode_to_vec();
    let signature = key.sign(&message);
    let request = GrantRequest {
        id: "req-1".to_owned(),
        reason: if night {
            "Open one app.".to_owned()
        } else {
            crate::protection_buddy::PROTECTION_GRANT_REASON.to_owned()
        },
        custom_minutes: 30,
        scope: Some(GrantScope {
            kind: Some(if night {
                grant_scope::Kind::NightPass(NightPassGrant {
                    night_plan_id: "night".to_owned(),
                })
            } else {
                grant_scope::Kind::LevelEdit(LevelEditGrant::default())
            }),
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
fn a_fresh_key_naming_the_real_partnership_does_not_pass() {
    use lockin_crypto::RelayKey;
    use lockin_proto::commitment::v1::{GrantDecision, GrantRequest, GrantRequestStatus};

    let path = seeded("protect-buddy-self");
    turn_on_protection(
        path.clone(),
        String::new(),
        String::new(),
        true,
        15,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    let mut commitment = stored_commitment(&path).expect("commitment");
    let active = commitment.active_level_id.clone();
    let stack = commitment
        .levels
        .iter_mut()
        .find(|level| level.id == active)
        .and_then(|level| level.unlock.as_mut())
        .expect("unlock");
    let mut pinned = false;
    for item in &mut stack.paths {
        if let Some(unlock_path::Kind::Buddy(buddy)) = &mut item.kind {
            buddy.partnership_ids = vec!["real-pair".to_owned()];
            pinned = true;
        }
    }
    assert!(pinned, "buddy path");
    store_commitment(&path, commitment).expect("store");
    let configured = RelayKey::generate();
    assert!(crate::protection_buddy::store_trusted(
        &path,
        &[crate::protection_buddy::TrustedBuddy {
            partnership_id: "real-pair".to_owned(),
            public_key: configured.public_key(),
        }],
    ));
    let attacker = RelayKey::generate();
    let public = attacker.public_key();
    let decision = GrantDecision {
        request_id: "req-1".to_owned(),
        status: GrantRequestStatus::Approved as i32,
        approved_minutes: 30,
        decided_at_unix_ms: NOW,
        partnership_id: "real-pair".to_owned(),
        ..GrantDecision::default()
    };
    let message = decision.encode_to_vec();
    let signature = attacker.sign(&message);
    let request = GrantRequest {
        id: "req-1".to_owned(),
        reason: crate::protection_buddy::PROTECTION_GRANT_REASON.to_owned(),
        custom_minutes: 30,
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::LevelEdit(LevelEditGrant::default())),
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
    assert!(!check_buddy_proof(path.clone(), proof, NOW, 0));
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn a_locked_jump_keeps_the_wait_on_elapsed_time() {
    let _guard = crate::clock::clock_test_guard();
    struct ClearElapsed;
    impl Drop for ClearElapsed {
        fn drop(&mut self) {
            crate::clock::set_test_elapsed(None);
        }
    }
    let _clear = ClearElapsed;
    let path = seeded("protect-clock");
    turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        false,
        15,
        NOW,
        String::new(),
        0,
        -1,
        0,
        0,
        -1,
        0,
        0,
        0,
    )
    .expect("on");
    crate::clock::note_clock(path.clone(), NOW, 10_000, 1, 0, true, 0).expect("anchor");
    crate::clock::set_test_elapsed(Some(11_000));
    let wall = NOW + 3 * 3_600_000;
    let waiting = request_protection_off(
        path.clone(),
        "correct horse".to_owned(),
        String::new(),
        Vec::new(),
        false,
        wall,
        String::new(),
        0,
        String::new(),
        String::new(),
        String::new(),
    )
    .expect("wait");
    let pending = Commitment::decode(waiting.as_slice())
        .expect("commitment")
        .pending
        .expect("pending");
    let trusted = NOW + 1_000;
    assert_eq!(pending.eligible_at_unix_ms, trusted + 15 * 60_000);
    assert!(wall > pending.eligible_at_unix_ms);
    assert!(matches!(
        crate::bundle_store::complete_stored_lower(path.clone(), wall),
        Err(CoreError::Transition { reason }) if reason == "not_eligible"
    ));
    let _ = std::fs::remove_dir_all(&path);
}
