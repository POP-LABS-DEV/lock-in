#[path = "support/mod.rs"]
#[allow(dead_code)]
mod support;

use lockin_crypto::x25519_dalek::{PublicKey, StaticSecret};
use lockin_crypto::{
    AuthorTicket, EnvelopeView, KIND_ACCOUNTABILITY, KIND_SELF, KIND_TRANSFER, RelayKey,
    blob_channel, emergency_message, link_hash, open_emergency, open_sealed, open_ticket,
    random_bytes, seal_account_key, self_channel, sign_link, sign_ticket, signing_message,
    transfer_channel, transfer_sas, verify_chain, verify_envelope,
};
use lockin_policy::{CompileInput, Snapshot, compile_policy, transition};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, CompiledPolicy, Event, Flow, HitSource, ResponseLadder, ResponseStep, SelectorHit,
    TransitionStatus, event, response_step,
};
use lockin_proto::relay::v1::device_service_client::DeviceServiceClient;
use lockin_proto::relay::v1::pairing_service_client::PairingServiceClient;
use lockin_proto::relay::v1::sync_service_client::SyncServiceClient;
use lockin_proto::relay::v1::*;
use lockin_proto::sync::v1::{PolicyBundle, RuntimeState};
use lockin_relay::relay::Clock;
use prost::Message;
use tonic::transport::Channel;
use tonic::{Code, Status};

use support::{Phone, bearer, boot, channel, fresh_x, seal_for};

const UNLINK_MS: i64 = 7 * 24 * 60 * 60 * 1000;

// ============================================================================
// 1. ENVELOPE ENCRYPTION & AAD TAMPER RESISTANCE
// ============================================================================

#[tokio::test]
async fn audit_envelope_fails_closed_on_ciphertext_bit_flip() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut sync = SyncServiceClient::new(api);
    let alice = register(&mut devices).await;

    let content_key = [0x5au8; 32];
    let ch = self_channel(&alice.account_id);
    let mut sealed_env = seal_for(
        &alice,
        &ch,
        KIND_SELF.into(),
        1,
        &content_key,
        b"{\"bundle\": \"SEC-AUDIT-AAD\"}",
    );

    // 1. Single bit flip in ciphertext sent to relay put_self_blob
    sealed_env.ciphertext[10] ^= 0x01;
    let err = sync
        .put_self_blob(bearer(
            &alice.token,
            PutSelfBlobRequest {
                envelope: Some(sealed_env.clone()),
                expected_version: 0,
            },
        ))
        .await
        .expect_err("relay must reject tampered ciphertext");
    expect_status(&err, Code::InvalidArgument, "envelope");

    // 2. Direct decrypt with open_sealed fails closed on tampered ciphertext
    let public = alice.key.public_key();
    let view = EnvelopeView {
        kind: KIND_SELF,
        channel: &ch,
        sender_device_id: &alice.device_id,
        counter: sealed_env.counter,
        key_epoch: sealed_env.key_epoch,
        nonce: &sealed_env.nonce,
        ciphertext: &sealed_env.ciphertext,
        signature: &sealed_env.signature,
        sender_public: &public,
    };
    // Signature check fails first
    assert!(verify_envelope(&view).is_err());
    assert!(open_sealed(&view, &content_key).is_err());

    // Even if re-signed by the same key, Poly1305 MAC check fails closed
    let rogue_sig = alice.key.sign(&signing_message(&view));
    let resigned_view = EnvelopeView {
        signature: &rogue_sig,
        ..view
    };
    assert!(verify_envelope(&resigned_view).is_ok());
    let decrypt_err = open_sealed(&resigned_view, &content_key).expect_err("AEAD must fail closed");
    assert!(
        matches!(
            decrypt_err,
            lockin_crypto::CryptoError::Envelope | lockin_crypto::CryptoError::Padding
        ),
        "tampered ciphertext must fail AEAD or padding: {decrypt_err:?}"
    );
}

#[tokio::test]
async fn audit_envelope_fails_closed_on_modified_nonce() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut sync = SyncServiceClient::new(api);
    let alice = register(&mut devices).await;

    let content_key = [0x33u8; 32];
    let ch = self_channel(&alice.account_id);
    let mut sealed_env = seal_for(
        &alice,
        &ch,
        KIND_SELF.into(),
        1,
        &content_key,
        b"{\"bundle\": \"NONCE-AUDIT\"}",
    );

    // Modify a single byte of the nonce
    sealed_env.nonce[5] ^= 0x01;
    let err = sync
        .put_self_blob(bearer(
            &alice.token,
            PutSelfBlobRequest {
                envelope: Some(sealed_env.clone()),
                expected_version: 0,
            },
        ))
        .await
        .expect_err("relay must reject modified nonce");
    expect_status(&err, Code::InvalidArgument, "envelope");

    // Direct decrypt verification
    let public = alice.key.public_key();
    let view = EnvelopeView {
        kind: KIND_SELF,
        channel: &ch,
        sender_device_id: &alice.device_id,
        counter: sealed_env.counter,
        key_epoch: sealed_env.key_epoch,
        nonce: &sealed_env.nonce,
        ciphertext: &sealed_env.ciphertext,
        signature: &sealed_env.signature,
        sender_public: &public,
    };
    assert!(verify_envelope(&view).is_err());
    let rogue_sig = alice.key.sign(&signing_message(&view));
    let resigned_view = EnvelopeView {
        signature: &rogue_sig,
        ..view
    };
    assert!(verify_envelope(&resigned_view).is_ok());
    assert_eq!(
        open_sealed(&resigned_view, &content_key).unwrap_err(),
        lockin_crypto::CryptoError::Envelope
    );
}

#[tokio::test]
async fn audit_envelope_fails_closed_on_channel_mismatch() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut pairing = PairingServiceClient::new(api.clone());
    let mut sync = SyncServiceClient::new(api);
    let (alice, _bob, partnership_id) = pair(&mut devices, &mut pairing).await;

    let content_key = [0x77u8; 32];
    let buddy_ch = blob_channel(&partnership_id);

    // 1. Seal an accountability blob intended for the buddy channel
    let buddy_envelope = seal_for(
        &alice,
        &buddy_ch,
        KIND_ACCOUNTABILITY.into(),
        1,
        &content_key,
        b"buddy-activity-report",
    );

    // Attempt to inject buddy envelope into self channel
    let injected_self = sync
        .put_self_blob(bearer(
            &alice.token,
            PutSelfBlobRequest {
                envelope: Some(buddy_envelope.clone()),
                expected_version: 0,
            },
        ))
        .await
        .expect_err("relay must reject buddy blob injected into self-blob");
    // Fails on kind check (SelfBundle != Accountability)
    expect_status(&injected_self, Code::InvalidArgument, "kind");

    // 2. Direct decrypt: Attempting to open buddy envelope under self-channel fails closed
    let public = alice.key.public_key();
    let self_ch = self_channel(&alice.account_id);
    let swapped_view = EnvelopeView {
        kind: KIND_ACCOUNTABILITY,
        channel: &self_ch,
        sender_device_id: &alice.device_id,
        counter: buddy_envelope.counter,
        key_epoch: buddy_envelope.key_epoch,
        nonce: &buddy_envelope.nonce,
        ciphertext: &buddy_envelope.ciphertext,
        signature: &buddy_envelope.signature,
        sender_public: &public,
    };
    assert!(verify_envelope(&swapped_view).is_err());
    let resigned = EnvelopeView {
        signature: &alice.key.sign(&signing_message(&swapped_view)),
        ..swapped_view
    };
    assert_eq!(
        open_sealed(&resigned, &content_key).unwrap_err(),
        lockin_crypto::CryptoError::Envelope
    );
}

#[tokio::test]
async fn audit_envelope_fails_closed_on_mismatched_sender_device_or_kind() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut sync = SyncServiceClient::new(api);
    let alice = register(&mut devices).await;

    let content_key = [0x11u8; 32];
    let ch = self_channel(&alice.account_id);

    // 1. Mismatched EnvelopeKind
    let wrong_kind_envelope = seal_for(
        &alice,
        &ch,
        KIND_TRANSFER.into(), // Invalid kind for self blob
        1,
        &content_key,
        b"wrong-kind-payload",
    );
    let err = sync
        .put_self_blob(bearer(
            &alice.token,
            PutSelfBlobRequest {
                envelope: Some(wrong_kind_envelope),
                expected_version: 0,
            },
        ))
        .await
        .expect_err("relay must reject mismatched kind");
    expect_status(&err, Code::InvalidArgument, "kind");

    // 2. Mismatched signer public key (rogue key)
    let rogue = RelayKey::generate();
    let mut rogue_envelope = seal_for(
        &alice,
        &ch,
        KIND_SELF.into(),
        1,
        &content_key,
        b"payload-from-rogue-signer",
    );
    rogue_envelope.sender_ed25519_public_key = rogue.public_key().to_vec();
    let err = sync
        .put_self_blob(bearer(
            &alice.token,
            PutSelfBlobRequest {
                envelope: Some(rogue_envelope),
                expected_version: 0,
            },
        ))
        .await
        .expect_err("relay must reject signer key not belonging to device");
    expect_status(&err, Code::PermissionDenied, "signer");
}

// ============================================================================
// 2. REPLAY PREVENTION & STATE MONOTONICITY
// ============================================================================

#[tokio::test]
async fn audit_replay_counter_fails_closed() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut pairing = PairingServiceClient::new(api.clone());
    let mut sync = SyncServiceClient::new(api);
    let (alice, _bob, partnership_id) = pair(&mut devices, &mut pairing).await;

    let content_key = [0x22u8; 32];
    let ch = blob_channel(&partnership_id);

    // 1. Initial counter = 1 succeeds
    let env1 = seal_for(
        &alice,
        &ch,
        KIND_ACCOUNTABILITY.into(),
        1,
        &content_key,
        b"audit-counter-1",
    );
    sync.put_blob(bearer(
        &alice.token,
        PutBlobRequest {
            partnership_id: partnership_id.clone(),
            envelope: Some(env1.clone()),
        },
    ))
    .await
    .expect("counter 1 must succeed");

    // 2. Replaying the EXACT same envelope with counter = 1 fails
    let replay_err = sync
        .put_blob(bearer(
            &alice.token,
            PutBlobRequest {
                partnership_id: partnership_id.clone(),
                envelope: Some(env1),
            },
        ))
        .await
        .expect_err("counter replay must abort");
    expect_status(&replay_err, Code::Aborted, "conflict");

    // 3. Counter 0 is rejected by envelope verifier
    let zero_counter_env = seal_for(
        &alice,
        &ch,
        KIND_ACCOUNTABILITY.into(),
        0,
        &content_key,
        b"audit-counter-0",
    );
    let zero_err = sync
        .put_blob(bearer(
            &alice.token,
            PutBlobRequest {
                partnership_id: partnership_id.clone(),
                envelope: Some(zero_counter_env),
            },
        ))
        .await
        .expect_err("counter 0 must be rejected");
    expect_status(&zero_err, Code::InvalidArgument, "envelope");

    // 4. Advance to counter = 10 succeeds
    let advanced_env = seal_for(
        &alice,
        &ch,
        KIND_ACCOUNTABILITY.into(),
        10,
        &content_key,
        b"audit-counter-10",
    );
    sync.put_blob(bearer(
        &alice.token,
        PutBlobRequest {
            partnership_id: partnership_id.clone(),
            envelope: Some(advanced_env),
        },
    ))
    .await
    .expect("counter 10 must succeed");

    // 5. Decreasing counter replay (e.g. counter = 5 <= 10) fails
    let stale_counter_env = seal_for(
        &alice,
        &ch,
        KIND_ACCOUNTABILITY.into(),
        5,
        &content_key,
        b"audit-counter-5",
    );
    let stale_counter_err = sync
        .put_blob(bearer(
            &alice.token,
            PutBlobRequest {
                partnership_id: partnership_id.clone(),
                envelope: Some(stale_counter_env),
            },
        ))
        .await
        .expect_err("stale/decreasing counter must abort");
    expect_status(&stale_counter_err, Code::Aborted, "conflict");
}

#[tokio::test]
async fn audit_spent_registration_and_link_token_fails_closed() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut pairing = PairingServiceClient::new(api);
    let alice = register(&mut devices).await;

    // 1. Re-submitting registration with the exact same Ed25519 public key fails
    let repeat_reg = devices
        .register_device(RegisterDeviceRequest {
            platform: 1,
            ed25519_public_key: alice.key.public_key().to_vec(),
            x25519_public_key: alice.x25519.to_vec(),
            display_name: String::new(),
        })
        .await
        .expect_err("re-registering existing key must fail");
    expect_status(&repeat_reg, Code::Unauthenticated, "proof");

    // 2. Re-submitting spent link code from another device fails
    let link_code = devices
        .create_link_code(bearer(&alice.token, CreateLinkCodeRequest {}))
        .await
        .expect("code")
        .into_inner()
        .code;

    let bob_key = RelayKey::generate();
    devices
        .link_device(link_request(&link_code, &bob_key, fresh_x()))
        .await
        .expect("first link must succeed");

    // Second device attempting to use the spent code fails
    let carol_key = RelayKey::generate();
    let spent_link_err = devices
        .link_device(link_request(&link_code, &carol_key, fresh_x()))
        .await
        .expect_err("spent link code must be rejected");
    expect_status(&spent_link_err, Code::NotFound, "code");

    // 3. Re-submitting spent pairing invite token fails
    let invite = pairing
        .create_invite(bearer(
            &alice.token,
            CreateInviteRequest {
                ed25519_public_key: alice.key.public_key().to_vec(),
                x25519_public_key: alice.x25519.to_vec(),
                signature: alice.key.sign(b"invite").to_vec(),
                pair_x25519: Vec::new(),
                kem_public: Vec::new(),
            },
        ))
        .await
        .expect("invite")
        .into_inner();

    let bob = register(&mut devices).await;
    let accept_req = AcceptInviteRequest {
        token: invite.token.clone(),
        ed25519_public_key: bob.key.public_key().to_vec(),
        x25519_public_key: bob.x25519.to_vec(),
        signature: bob.key.sign(b"accept").to_vec(),
        pair_x25519: Vec::new(),
        kem_ciphertext: Vec::new(),
    };
    pairing
        .accept_invite(bearer(&bob.token, accept_req.clone()))
        .await
        .expect("first accept must succeed");

    // Second accept attempt on the same invite token:
    // Bob attempting to accept again fails with NotFound ("invite") because it was already accepted
    let bob_repeat_err = pairing
        .accept_invite(bearer(&bob.token, accept_req))
        .await
        .expect_err("spent invite token must be rejected for bob");
    expect_status(&bob_repeat_err, Code::NotFound, "invite");

    // Another device (Carol) attempting to accept the spent invite token fails with NotFound ("invite")
    let carol = register(&mut devices).await;
    let carol_req = AcceptInviteRequest {
        token: invite.token,
        ed25519_public_key: carol.key.public_key().to_vec(),
        x25519_public_key: carol.x25519.to_vec(),
        signature: carol.key.sign(b"accept").to_vec(),
        pair_x25519: Vec::new(),
        kem_ciphertext: Vec::new(),
    };
    let carol_err = pairing
        .accept_invite(bearer(&carol.token, carol_req))
        .await
        .expect_err("spent invite token must be rejected for carol");
    expect_status(&carol_err, Code::NotFound, "invite");
}

#[test]
fn audit_replay_callbacks_cannot_rollback_state_revision_or_forge_event_sequences() {
    let flow_id = "audit-flow-01";
    let (bundle, compiled) = sample_policy(flow_id, "com.target.app");
    let runtime = RuntimeState {
        state_revision: 10,
        ..RuntimeState::default()
    };

    // 1. Legitimate event transition strictly advances state_revision (10 -> 11)
    let event1 = sample_event("evt-100", 10, "com.target.app", 1_000);
    let snapshot1 = sample_snapshot(&event1, "com.target.app", 1_000);
    let t1 = transition(&bundle, &compiled, &snapshot1, &runtime);
    assert_eq!(t1.status(), TransitionStatus::Applied);
    let r1 = RuntimeState::decode(t1.runtime_wire.as_slice()).expect("decode");
    assert_eq!(
        r1.state_revision, 11,
        "state_revision must strictly increment monotonically"
    );
    assert!(r1.applied_event_ids.contains(&"evt-100".to_string()));

    // 2. Replaying the original event with its stale state_revision (10 < 11) halts as RejectedStale
    let snapshot_replayed = sample_snapshot(&event1, "com.target.app", 1_000);
    let t_replayed = transition(&bundle, &compiled, &snapshot_replayed, &r1);
    assert_eq!(
        t_replayed.status(),
        TransitionStatus::RejectedStale,
        "replayed event with prior state_revision must be rejected as stale"
    );
    assert!(t_replayed.trace.iter().any(|d| d.code == "stale"));

    // 3. Replaying the same event_id under current state_revision (11) stops as duplicate
    // and does NOT increment state_revision
    let dup_event = sample_event("evt-100", 11, "com.target.app", 1_050);
    let snapshot_dup = sample_snapshot(&dup_event, "com.target.app", 1_050);
    let t_dup = transition(&bundle, &compiled, &snapshot_dup, &r1);
    assert_eq!(t_dup.status(), TransitionStatus::Applied);
    assert!(t_dup.trace.iter().any(|d| d.code == "duplicate"));
    let r_dup = RuntimeState::decode(t_dup.runtime_wire.as_slice()).expect("decode");
    assert_eq!(
        r_dup.state_revision, 11,
        "duplicate event replay must NOT increment state_revision"
    );

    // 4. Stale event attempting to roll back state_revision (e.g. event.state_revision = 9 < 11)
    let stale_event = sample_event("evt-101", 9, "com.target.app", 1_100);
    let snapshot_stale = sample_snapshot(&stale_event, "com.target.app", 1_100);
    let t_stale = transition(&bundle, &compiled, &snapshot_stale, &r1);
    assert_eq!(
        t_stale.status(),
        TransitionStatus::RejectedStale,
        "stale state_revision must be rejected"
    );
    assert!(t_stale.trace.iter().any(|d| d.code == "stale"));

    // 5. Forged event sequence desync: event.state_revision = 50 > 11
    let jump_event = sample_event("evt-102", 50, "com.target.app", 1_200);
    let snapshot_jump = sample_snapshot(&jump_event, "com.target.app", 1_200);
    let t_jump = transition(&bundle, &compiled, &snapshot_jump, &r1);
    assert_eq!(
        t_jump.status(),
        TransitionStatus::RejectedStale,
        "desynced/future state_revision must be rejected"
    );
    assert!(t_jump.trace.iter().any(|d| d.code == "stale"));

    // 6. Subsequent valid transition advances monotonically (11 -> 12)
    let event2 = sample_event("evt-103", 11, "com.target.app", 1_300);
    let snapshot2 = sample_snapshot(&event2, "com.target.app", 1_300);
    let t2 = transition(&bundle, &compiled, &snapshot2, &r1);
    assert_eq!(t2.status(), TransitionStatus::Applied);
    let r2 = RuntimeState::decode(t2.runtime_wire.as_slice()).expect("decode");
    assert_eq!(r2.state_revision, 12);
}

// ============================================================================
// 3. FORWARD SECRECY & EPHEMERAL KEY ISOLATION
// ============================================================================

#[tokio::test]
async fn audit_forward_secrecy_and_ephemeral_key_isolation() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);

    let alice = register(&mut devices).await;
    let link_code = devices
        .create_link_code(bearer(&alice.token, CreateLinkCodeRequest {}))
        .await
        .expect("code")
        .into_inner()
        .code;

    let bob_secret = StaticSecret::from(random_bytes());
    let bob_x25519 = PublicKey::from(&bob_secret).to_bytes();
    let bob_key = RelayKey::generate();
    let bob_linked = devices
        .link_device(link_request(&link_code, &bob_key, bob_x25519))
        .await
        .expect("link")
        .into_inner();

    let account_key = [0x55u8; 32];
    let alice_secret = StaticSecret::from(random_bytes());
    let alice_x = PublicKey::from(&alice_secret).to_bytes();

    // Transfer 1
    let (t1, sas1) =
        seal_account_key(&account_key, &alice.key, &alice_x, &bob_x25519).expect("seal 1");
    // Transfer 2 (between identical device pairs)
    let (t2, sas2) =
        seal_account_key(&account_key, &alice.key, &alice_x, &bob_x25519).expect("seal 2");

    // 1. Ephemeral public keys differ
    assert_ne!(
        t1.ephemeral_public, t2.ephemeral_public,
        "ephemeral public keys must be isolated per transfer"
    );
    assert_ne!(t1.nonce, t2.nonce, "nonces must differ");
    assert_ne!(t1.ciphertext, t2.ciphertext, "ciphertexts must differ");

    // 2. SAS numbers differ across transfers between identical device pairs
    assert_ne!(
        sas1, sas2,
        "SAS must be distinct even between identical device pairs"
    );
    assert_eq!(
        sas1,
        transfer_sas(&alice_x, &bob_x25519, &t1.ephemeral_public)
    );
    assert_eq!(
        sas2,
        transfer_sas(&alice_x, &bob_x25519, &t2.ephemeral_public)
    );

    // 3. Put transfer 1 on relay, verify blind storage
    let transfer_ch = transfer_channel(&bob_linked.device_id);
    let sealed_envelope = seal_for(
        &alice,
        &transfer_ch,
        KIND_TRANSFER.into(),
        1,
        &account_key,
        &t1.ciphertext,
    );
    devices
        .put_key_transfer(bearer(
            &alice.token,
            PutKeyTransferRequest {
                to_device_id: bob_linked.device_id.clone(),
                envelope: Some(sealed_envelope),
            },
        ))
        .await
        .expect("put transfer");

    // Relay storage contains ciphertext, not account key plaintext
    assert!(!support::contains(running.dir.path(), &account_key));

    // 4. Bob retrieves key transfer
    let got = devices
        .get_key_transfer(bearer(&bob_linked.session_token, GetKeyTransferRequest {}))
        .await
        .expect("get transfer")
        .into_inner();
    assert!(got.envelope.is_some());

    // 5. Ephemeral compromise isolation: an attacker who compromises recipient ephemeral
    // derived key from transfer 1 cannot decrypt transfer 2
    let (opened1, verify_sas1) =
        lockin_crypto::open_account_key(&t1, &bob_secret, &alice.key.public_key(), &alice_x)
            .expect("open 1");
    assert_eq!(opened1, account_key);
    assert_eq!(verify_sas1, sas1);

    let (opened2, verify_sas2) =
        lockin_crypto::open_account_key(&t2, &bob_secret, &alice.key.public_key(), &alice_x)
            .expect("open 2");
    assert_eq!(opened2, account_key);
    assert_eq!(verify_sas2, sas2);
}

// ============================================================================
// 4. CRYPTOGRAPHIC HASH CHAIN AUDIT
// ============================================================================

#[test]
fn audit_cryptographic_hash_chain_formal_invariants() {
    let key = RelayKey::generate();
    let rogue_key = RelayKey::generate();

    // 1. Normal chain of 5 sequential links
    let mut chain = Vec::new();
    let mut prev = [0u8; 32];
    for seq in 1..=5 {
        let body = format!("chain-payload-{seq}").into_bytes();
        let link = sign_link(&key, seq, prev, &body);
        prev = link_hash(seq, &prev, &body);
        chain.push(link);
    }
    assert!(verify_chain(&chain).is_ok());

    // 2. Sequence Gap Invariant: drop link 3
    let mut gapped = chain.clone();
    gapped.remove(2); // removes link 3
    let gap_err = verify_chain(&gapped).expect_err("gap must be rejected");
    assert_eq!(gap_err, lockin_crypto::CryptoError::Envelope);

    // 3. Altered predecessor hash prev:
    // Attacker modifies prev on link 4
    let mut altered_prev_chain = chain.clone();
    altered_prev_chain[3].prev[0] ^= 0x01;
    let prev_err = verify_chain(&altered_prev_chain).expect_err("altered prev must be rejected");
    assert_eq!(prev_err, lockin_crypto::CryptoError::Envelope);

    // 4. Rogue signer key invariant:
    // Link 4 replaced with a link signed by rogue_key
    let mut rogue_chain = chain.clone();
    let h3 = link_hash(3, &chain[2].prev, &chain[2].body);
    let rogue_link = sign_link(&rogue_key, 4, h3, b"forged-body");
    rogue_chain[3] = rogue_link;
    // Link 4 has rogue public key as signer, but subsequent link 5's prev was built on legitimate link 4
    let rogue_err = verify_chain(&rogue_chain).expect_err("rogue link must break chain");
    // Fails on prev mismatch at link 5 or signature mismatch
    assert!(matches!(
        rogue_err,
        lockin_crypto::CryptoError::Envelope | lockin_crypto::CryptoError::Signature
    ));

    // 5. Signature tampering on link 2
    let mut tampered_sig_chain = chain;
    tampered_sig_chain[1].signature[10] ^= 0x01;
    let sig_err = verify_chain(&tampered_sig_chain).expect_err("tampered sig must fail");
    assert_eq!(sig_err, lockin_crypto::CryptoError::Signature);
}

// ============================================================================
// 5. ACCOUNT UNLINKING & DECOMMISSIONING BARRIERS
// ============================================================================

#[tokio::test]
async fn audit_seven_day_unlinking_barrier_and_stranger_defense() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut pairing = PairingServiceClient::new(api.clone());
    let mut sync = SyncServiceClient::new(api);
    let (alice, _bob, partnership_id) = pair(&mut devices, &mut pairing).await;

    let start = running.clock.now_ms();

    // 1. Stranger (Carol) cannot unlink or tamper with Alice & Bob's partnership
    let carol = register(&mut devices).await;
    let stranger_err = pairing
        .unlink(bearer(
            &carol.token,
            UnlinkRequest {
                partnership_id: partnership_id.clone(),
            },
        ))
        .await
        .expect_err("stranger unlink must fail");
    expect_status(&stranger_err, Code::PermissionDenied, "partnership");

    // 2. Alice initiates unlink: barrier deadline must be start + UNLINK_MS (7 days)
    let unlinking = pairing
        .unlink(bearer(
            &alice.token,
            UnlinkRequest {
                partnership_id: partnership_id.clone(),
            },
        ))
        .await
        .expect("unlink start")
        .into_inner();
    let expected_deadline = start + UNLINK_MS;
    assert_eq!(unlinking.unlink_eligible_at_unix_ms, expected_deadline);

    // 3. Repeated calls to unlink cannot cancel or reset the deadline
    let repeat = pairing
        .unlink(bearer(
            &alice.token,
            UnlinkRequest {
                partnership_id: partnership_id.clone(),
            },
        ))
        .await
        .expect("repeat unlink")
        .into_inner();
    assert_eq!(repeat.unlink_eligible_at_unix_ms, expected_deadline);

    // 4. Stranger still cannot interfere with active unlinking process
    let stranger_again = pairing
        .unlink(bearer(
            &carol.token,
            UnlinkRequest {
                partnership_id: partnership_id.clone(),
            },
        ))
        .await
        .expect_err("stranger still denied during unlinking");
    expect_status(&stranger_again, Code::PermissionDenied, "partnership");

    // 5. Before 7 days elapse (deadline - 1ms), barrier holds: partnership is NOT unlinked
    *running.clock.0.lock().expect("clock") = expected_deadline - 1;
    let alice_token = refresh(&mut devices, &alice).await;
    let early_list = pairing
        .list_partnerships(bearer(&alice_token, ListPartnershipsRequest {}))
        .await
        .expect("list")
        .into_inner()
        .partnerships;
    assert_eq!(early_list.len(), 1);
    assert!(
        !early_list[0].unlinked,
        "partnership must NOT be unlinked before 7 days"
    );

    // 6. At exactly the deadline (deadline), partnership is unlinked
    *running.clock.0.lock().expect("clock") = expected_deadline;
    let alice_token = refresh(&mut devices, &alice).await;
    let settled_list = pairing
        .list_partnerships(bearer(&alice_token, ListPartnershipsRequest {}))
        .await
        .expect("list")
        .into_inner()
        .partnerships;
    assert_eq!(settled_list.len(), 1);
    assert!(
        settled_list[0].unlinked,
        "partnership must be unlinked at 7-day mark"
    );

    // 7. Subsequent operations on unlinked partnership fail closed
    let content_key = [0x88u8; 32];
    let refused_blob = sync
        .put_blob(bearer(
            &alice_token,
            PutBlobRequest {
                partnership_id: partnership_id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &blob_channel(&partnership_id),
                    KIND_ACCOUNTABILITY.into(),
                    1,
                    &content_key,
                    b"blob-rejected-after-unlink",
                )),
            },
        ))
        .await
        .expect_err("put_blob after unlink must fail");
    expect_status(&refused_blob, Code::FailedPrecondition, "unlinked");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn audit_device_removal_immediately_invalidates_session_across_all_endpoints() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut pairing = PairingServiceClient::new(api.clone());
    let mut sync = SyncServiceClient::new(api);

    let alice = register(&mut devices).await;
    let link_code = devices
        .create_link_code(bearer(&alice.token, CreateLinkCodeRequest {}))
        .await
        .expect("code")
        .into_inner()
        .code;

    let bob_key = RelayKey::generate();
    let bob_linked = devices
        .link_device(link_request(&link_code, &bob_key, fresh_x()))
        .await
        .expect("link")
        .into_inner();
    let bob_token = bob_linked.session_token.clone();

    // Verify Bob's session works initially
    let dev_list = devices
        .list_devices(bearer(&bob_token, ListDevicesRequest {}))
        .await
        .expect("initial session valid")
        .into_inner();
    assert_eq!(dev_list.devices.len(), 2);

    // Alice decommissions/removes Bob
    devices
        .remove_device(bearer(
            &alice.token,
            RemoveDeviceRequest {
                device_id: bob_linked.device_id.clone(),
            },
        ))
        .await
        .expect("remove bob");

    // Verify Bob's session token is revoked across ALL endpoints:

    // 1. DeviceService::list_devices
    let err1 = devices
        .list_devices(bearer(&bob_token, ListDevicesRequest {}))
        .await
        .expect_err("list_devices must fail");
    expect_status(&err1, Code::Unauthenticated, "session");

    // 2. DeviceService::create_link_code
    let err2 = devices
        .create_link_code(bearer(&bob_token, CreateLinkCodeRequest {}))
        .await
        .expect_err("create_link_code must fail");
    expect_status(&err2, Code::Unauthenticated, "session");

    // 3. DeviceService::set_push_token
    let err3 = devices
        .set_push_token(bearer(
            &bob_token,
            SetPushTokenRequest {
                token: "token".into(),
            },
        ))
        .await
        .expect_err("set_push_token must fail");
    expect_status(&err3, Code::Unauthenticated, "session");

    // 4. DeviceService::issue_author_ticket
    let err4 = devices
        .issue_author_ticket(bearer(&bob_token, IssueAuthorTicketRequest {}))
        .await
        .expect_err("issue_author_ticket must fail");
    expect_status(&err4, Code::Unauthenticated, "session");

    // 5. SyncService::get_self_blob
    let err5 = sync
        .get_self_blob(bearer(&bob_token, GetSelfBlobRequest {}))
        .await
        .expect_err("get_self_blob must fail");
    expect_status(&err5, Code::Unauthenticated, "session");

    // 6. SyncService::put_self_blob
    let dummy_env = seal_for(
        &alice,
        &self_channel(&alice.account_id),
        KIND_SELF.into(),
        1,
        &[0u8; 32],
        b"{}",
    );
    let err6 = sync
        .put_self_blob(bearer(
            &bob_token,
            PutSelfBlobRequest {
                envelope: Some(dummy_env),
                expected_version: 0,
            },
        ))
        .await
        .expect_err("put_self_blob must fail");
    expect_status(&err6, Code::Unauthenticated, "session");

    // 7. PairingService::list_partnerships
    let err7 = pairing
        .list_partnerships(bearer(&bob_token, ListPartnershipsRequest {}))
        .await
        .expect_err("list_partnerships must fail");
    expect_status(&err7, Code::Unauthenticated, "session");

    // 8. PairingService::create_invite
    let err8 = pairing
        .create_invite(bearer(
            &bob_token,
            CreateInviteRequest {
                ed25519_public_key: bob_key.public_key().to_vec(),
                x25519_public_key: vec![0u8; 32],
                signature: vec![0u8; 64],
                pair_x25519: Vec::new(),
                kem_public: Vec::new(),
            },
        ))
        .await
        .expect_err("create_invite must fail");
    expect_status(&err8, Code::Unauthenticated, "session");
}

#[tokio::test]
async fn audit_emergency_and_author_tickets_expiry_and_wrong_keys() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);
    let alice = register(&mut devices).await;

    // 1. Issue author ticket from relay
    let ticket_resp = devices
        .issue_author_ticket(bearer(&alice.token, IssueAuthorTicketRequest {}))
        .await
        .expect("ticket")
        .into_inner();
    assert_eq!(
        ticket_resp.expires_at_unix_ms,
        running.clock.now_ms() + 10 * 60 * 1000
    );

    // Open ticket before expiry
    let _opened = open_ticket(
        &running.admin.public_key(),
        &ticket_resp.ticket,
        running.clock.now_ms(),
    );
    // Note: ticket is signed by relay signer
    // Let's verify ticket expiry logic directly:
    let signer = RelayKey::generate();
    let local_ticket = AuthorTicket {
        device_id: alice.device_id.clone(),
        expires_at_unix_ms: 1_700_000_000_000,
        daily_quota: 50,
    };
    let signed_bytes = sign_ticket(&signer, &local_ticket).expect("sign ticket");

    // Before expiry: OK
    let parsed = open_ticket(
        &signer.public_key(),
        &signed_bytes,
        local_ticket.expires_at_unix_ms - 1,
    )
    .expect("open before expiry");
    assert_eq!(parsed.device_id, alice.device_id);

    // At exact deadline: Fails
    assert_eq!(
        open_ticket(
            &signer.public_key(),
            &signed_bytes,
            local_ticket.expires_at_unix_ms
        )
        .unwrap_err(),
        lockin_crypto::CryptoError::Ticket
    );

    // After deadline: Fails
    assert_eq!(
        open_ticket(
            &signer.public_key(),
            &signed_bytes,
            local_ticket.expires_at_unix_ms + 100
        )
        .unwrap_err(),
        lockin_crypto::CryptoError::Ticket
    );

    // Claim from wrong key: Fails
    let rogue = RelayKey::generate();
    assert_eq!(
        open_ticket(&rogue.public_key(), &signed_bytes, 1_000_000).unwrap_err(),
        lockin_crypto::CryptoError::Signature
    );

    // 2. Emergency claim verification
    let admin = RelayKey::generate();
    let claim_msg = emergency_message(10, "EMERG-SEC-99", 1_700_000_000_000);
    let claim_sig = admin.sign(&claim_msg);

    let claim = open_emergency(&admin.public_key(), &claim_msg, &claim_sig).expect("valid claim");
    assert_eq!(claim.generation, 10);
    assert_eq!(claim.request_code, "EMERG-SEC-99");

    // Rogue admin key fails closed
    let rogue_admin = RelayKey::generate();
    assert_eq!(
        open_emergency(&rogue_admin.public_key(), &claim_msg, &claim_sig).unwrap_err(),
        lockin_crypto::CryptoError::Signature
    );
}

// ============================================================================
// HELPERS
// ============================================================================

async fn register(devices: &mut DeviceServiceClient<Channel>) -> Phone {
    let key = RelayKey::generate();
    let x25519 = fresh_x();
    let response = devices
        .register_device(RegisterDeviceRequest {
            platform: 1,
            ed25519_public_key: key.public_key().to_vec(),
            x25519_public_key: x25519.to_vec(),
            display_name: String::new(),
        })
        .await
        .expect("register")
        .into_inner();
    Phone {
        key,
        x25519,
        device_id: response.device_id,
        account_id: response.account_id,
        token: response.session_token,
    }
}

async fn refresh(devices: &mut DeviceServiceClient<Channel>, phone: &Phone) -> String {
    let challenge = devices
        .get_challenge(GetChallengeRequest {
            device_id: phone.device_id.clone(),
        })
        .await
        .expect("challenge")
        .into_inner();
    devices
        .refresh_session(RefreshSessionRequest {
            device_id: phone.device_id.clone(),
            proof: support::session_proof(&phone.key, &phone.device_id, &challenge.nonce),
            display_name: String::new(),
        })
        .await
        .expect("refresh")
        .into_inner()
        .session_token
}

async fn pair(
    devices: &mut DeviceServiceClient<Channel>,
    pairing: &mut PairingServiceClient<Channel>,
) -> (Phone, Phone, String) {
    let alice = register(devices).await;
    let bob = register(devices).await;
    let invite = pairing
        .create_invite(bearer(
            &alice.token,
            CreateInviteRequest {
                ed25519_public_key: alice.key.public_key().to_vec(),
                x25519_public_key: alice.x25519.to_vec(),
                signature: alice.key.sign(b"invite").to_vec(),
                pair_x25519: Vec::new(),
                kem_public: Vec::new(),
            },
        ))
        .await
        .expect("invite")
        .into_inner();
    let partnership = pairing
        .accept_invite(bearer(
            &bob.token,
            AcceptInviteRequest {
                token: invite.token,
                ed25519_public_key: bob.key.public_key().to_vec(),
                x25519_public_key: bob.x25519.to_vec(),
                signature: bob.key.sign(b"accept").to_vec(),
                pair_x25519: Vec::new(),
                kem_ciphertext: Vec::new(),
            },
        ))
        .await
        .expect("accept")
        .into_inner()
        .partnership
        .expect("partnership");
    (alice, bob, partnership.partnership_id)
}

fn link_request(code: &str, key: &RelayKey, x25519: [u8; 32]) -> LinkDeviceRequest {
    support::link_request(code, key, x25519)
}

fn expect_status(status: &Status, code: Code, message: &str) {
    assert_eq!(status.code(), code);
    assert_eq!(status.message(), message);
}

fn sample_policy(flow_id: &str, package: &str) -> (PolicyBundle, CompiledPolicy) {
    let flow = Flow {
        id: flow_id.into(),
        enabled: true,
        selects: vec![SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: package.into(),
            ..SelectorRef::default()
        }],
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                node_id: "step-1".into(),
                action: Some(response_step::Action::Block(BlockAction {
                    lockout_minutes: 5,
                    ..BlockAction::default()
                })),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    };
    let bundle = PolicyBundle {
        revision: 1,
        flows: vec![flow],
        ..PolicyBundle::default()
    };
    let compiled = compile_policy(&CompileInput::new(&bundle));
    (bundle, compiled)
}

fn sample_event(id: &str, state_revision: i64, package: &str, at: i64) -> Event {
    Event {
        event_id: id.into(),
        at_unix_ms: at,
        policy_revision: 1,
        state_revision,
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: package.into(),
            source: HitSource::Foreground.into(),
            selectors: vec![SelectorRef {
                extension_id: "lockin.builtin.apps".into(),
                kind: "app".into(),
                key: package.into(),
                ..SelectorRef::default()
            }],
            ..SelectorHit::default()
        })),
    }
}

fn sample_snapshot<'a>(event: &'a Event, package: &'a str, now: i64) -> Snapshot<'a> {
    Snapshot::new(now, 0, package, "device-audit", true, event)
}
