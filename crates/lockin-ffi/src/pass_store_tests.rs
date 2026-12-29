use std::fs;
use std::path::Path;

use lockin_proto::night::v1::NightRuntime;
use prost::Message;

use crate::CoreError;
use crate::pass_store::{
    HEADER_LEN, MAGIC, MIN_SEALED_LEN, VERSION, pass_store_get_seq, pass_store_seal,
    pass_store_unseal,
};

fn scratch(name: &str) -> String {
    let dir =
        std::env::temp_dir().join(format!("lockin-pass-store-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create scratch dir");
    dir.to_str().expect("utf8").to_owned()
}

#[test]
fn test_roundtrip_sealing_and_unsealing_with_derived_key() {
    let dir = scratch("roundtrip-derived");
    let payload = b"hello protected pass store payload".to_vec();

    // With empty key, it uses hardware key derivation fallback
    let sealed = pass_store_seal(dir.clone(), payload.clone(), Vec::new()).expect("seal");
    assert!(sealed.len() >= MIN_SEALED_LEN);
    assert_eq!(&sealed[0..4], MAGIC);
    assert_eq!(sealed[4], VERSION);

    let unsealed = pass_store_unseal(dir.clone(), sealed, Vec::new()).expect("unseal");
    assert_eq!(unsealed, payload);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn test_roundtrip_sealing_and_unsealing_with_explicit_key() {
    let dir = scratch("roundtrip-explicit");
    let key = vec![0x42u8; 32];
    let payload = b"payload encrypted with hardware keystore key".to_vec();

    let sealed = pass_store_seal(dir.clone(), payload.clone(), key.clone()).expect("seal");
    let unsealed = pass_store_unseal(dir.clone(), sealed, key).expect("unseal");
    assert_eq!(unsealed, payload);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn test_bit_flip_tampering_triggers_fail_closed() {
    let dir = scratch("tamper-bit-flip");
    let payload = b"sensitive pass data to be protected against tampering".to_vec();
    let key = vec![0x77u8; 32];

    let sealed = pass_store_seal(dir.clone(), payload, key.clone()).expect("seal");

    // Test flipping bits across various offsets: magic, version, seq, nonce, ciphertext, auth tag
    let test_offsets = [
        0,                // magic
        4,                // version
        HEADER_LEN - 1,   // nonce end
        HEADER_LEN,       // ciphertext start
        HEADER_LEN + 5,   // inside ciphertext
        sealed.len() - 1, // auth tag byte
    ];

    for offset in test_offsets {
        let mut tampered = sealed.clone();
        tampered[offset] ^= 0x01; // flip one bit

        let result = pass_store_unseal(dir.clone(), tampered, key.clone());
        match result {
            Err(CoreError::Transition { reason }) => {
                assert!(
                    reason == "tampered_pass_store" || reason == "rollback_detected",
                    "unexpected transition reason: {reason} at offset {offset}"
                );
            }
            Err(other) => panic!("unexpected error type: {other:?} at offset {offset}"),
            Ok(_) => panic!("tampered sealed payload at offset {offset} must not unseal!"),
        }
    }

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn test_rollback_replay_attack_fails_closed() {
    let dir = scratch("rollback-replay");
    let key = vec![0x11u8; 32];

    let payload_v1 = b"pass version 1 (active pass)".to_vec();
    let sealed_v1 = pass_store_seal(dir.clone(), payload_v1.clone(), key.clone()).expect("seal v1");
    let seq_1 = pass_store_get_seq(dir.clone()).expect("seq 1");
    assert_eq!(seq_1, 1);

    // Later, state updates to pass version 2
    let payload_v2 = b"pass version 2 (pass spent/consumed)".to_vec();
    let sealed_v2 = pass_store_seal(dir.clone(), payload_v2.clone(), key.clone()).expect("seal v2");
    let seq_2 = pass_store_get_seq(dir.clone()).expect("seq 2");
    assert_eq!(seq_2, 2);

    // Current version 2 unseals normally
    let unsealed_v2 = pass_store_unseal(dir.clone(), sealed_v2, key.clone()).expect("unseal v2");
    assert_eq!(unsealed_v2, payload_v2);

    // Attacker attempts to replay sealed_v1 (rollback attack to restore spent pass)
    let rollback_result = pass_store_unseal(dir.clone(), sealed_v1, key);
    match rollback_result {
        Err(CoreError::Transition { reason }) => {
            assert_eq!(reason, "rollback_detected");
        }
        other => panic!("expected rollback_detected, got {other:?}"),
    }

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn test_sequence_monotonicity_across_multiple_seal_cycles() {
    let dir = scratch("seq-monotonicity");
    assert_eq!(pass_store_get_seq(dir.clone()).expect("initial seq"), 0);

    for i in 1..=10u64 {
        let payload = format!("payload iteration {i}").into_bytes();
        let sealed = pass_store_seal(dir.clone(), payload, Vec::new()).expect("seal");
        let seq = pass_store_get_seq(dir.clone()).expect("get seq");
        assert_eq!(seq, i);

        // Sequence encoded in header matches
        let mut header_seq = [0u8; 8];
        header_seq.copy_from_slice(&sealed[5..13]);
        assert_eq!(u64::from_be_bytes(header_seq), i);
    }

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn test_aad_directory_binding() {
    let dir_a = scratch("aad-dir-a");
    let dir_b = scratch("aad-dir-b");
    let payload = b"bound to dir a".to_vec();

    let sealed = pass_store_seal(dir_a.clone(), payload, Vec::new()).expect("seal");

    // Attempting to unseal in dir_b must fail closed because AAD binds files_dir
    let err = pass_store_unseal(dir_b.clone(), sealed, Vec::new()).unwrap_err();
    match err {
        CoreError::Transition { reason } => assert_eq!(reason, "tampered_pass_store"),
        other => panic!("expected tampered_pass_store, got {other:?}"),
    }

    let _ = fs::remove_dir_all(dir_a);
    let _ = fs::remove_dir_all(dir_b);
}

#[test]
fn test_night_runtime_migration_from_legacy_pb() {
    use lockin_proto::night::v1::NightState;

    let dir = scratch("legacy-migration");
    let legacy_path = Path::new(&dir).join("policy_night_runtime.pb");
    let sealed_path = Path::new(&dir).join("policy_night_runtime.sealed");

    let legacy_runtime = NightRuntime {
        state: Some(NightState {
            passes_used: 3,
            budget_used_minutes: 45,
            ..NightState::default()
        }),
        grants: Vec::new(),
    };
    fs::write(&legacy_path, legacy_runtime.encode_to_vec()).expect("write legacy pb");

    assert!(!sealed_path.exists());

    // read_night_runtime falls back gracefully to legacy pb
    let bytes = crate::night_runtime::read_night_runtime(dir.clone()).expect("read night runtime");
    let decoded = NightRuntime::decode(bytes.as_slice()).expect("decode");
    assert_eq!(decoded.state.as_ref().unwrap().passes_used, 3);
    assert_eq!(decoded.state.as_ref().unwrap().budget_used_minutes, 45);

    // On subsequent write_runtime, it seals the vault
    crate::night_runtime::write_runtime(&dir, &decoded).expect("write runtime");

    assert!(sealed_path.exists());
    assert!(!legacy_path.exists()); // Legacy file cleaned up

    // Subsequent read unseals from sealed vault
    let bytes_after = crate::night_runtime::read_night_runtime(dir.clone()).expect("read sealed");
    let decoded_after = NightRuntime::decode(bytes_after.as_slice()).expect("decode");
    assert_eq!(decoded_after.state.as_ref().unwrap().passes_used, 3);

    let _ = fs::remove_dir_all(dir);
}
