//! JSON crypto helper shared by `lockin-envelope` and the phone.
//!
//! Private keys stay in this process. Ops are `keygen`, `load_device`, `pair`,
//! `pair_begin`, `pair_accept`, `pair_root`, `pair_finish`, `content_key`,
//! `seal`, `open`, `sign`, `mint`, `save_links`, `load_links`, `safety`,
//! `attest`, `split`, `combine`, and `transfer`.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::account::{open_account_key, random_account_key, seal_account_key};
use crate::attest::{judge, pinned_measurements, report_data, shares_allowed};
use crate::buddy::{DecisionCheck, mint_grant};
use crate::envelope::{EnvelopeView, SealInput, content_key, open_sealed, seal};
use crate::error::BuddyError;
use crate::identity::{RelayKey, hex_decode_32, hex_encode, random_bytes, write_secret};
use crate::pair::{
    OpenAccept, PairState, accept_pair, begin_pair, complete_accept, finish_pair, open_accept,
};
use crate::recovery::{
    derive_recovery_auth_key, format_recovery_key, generate_recovery_secret, open_offline_backup,
    parse_recovery_key, seal_offline_backup, unwrap_recovery_blob, wrap_recovery_blob,
};
use crate::safety::{safety_number, transfer_sas};
use crate::share::{combine_secret, split_secret};

const ENVELOPE_VERSION: u64 = 1;

#[derive(Default)]
pub struct Helper {
    keys: HashMap<String, RelayKey>,
    x25519: HashMap<String, Zeroizing<[u8; 32]>>,
    pairs: HashMap<String, PairState>,
    accepts: HashMap<String, OpenAccept>,
    next: u64,
}

impl Helper {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Envelope helper JSON, version 1.
    ///
    /// Each line is one object. `version` is the integer 1. A request also has
    /// `op`. A response also has `ok`. A missing required field, any other
    /// version, or a truncated body is rejected.
    #[must_use]
    pub fn line(&mut self, line: &str) -> String {
        let value: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(_) => return err("json"),
        };
        if !version_ok(&value) {
            return err("version");
        }
        let Some(op) = value.get("op").and_then(Value::as_str) else {
            return err("op");
        };
        stamp(&match op {
            "keygen" => keygen(self),
            "load_device" => load_device(self, &value),
            "pair" => pair_op(&value),
            "pair_begin" => pair_begin(self),
            "pair_accept" => pair_accept(self, &value),
            "pair_root" => pair_root(self, &value),
            "pair_finish" => pair_finish(self, &value),
            "content_key" => content_op(&value),
            "seal" => seal_op(self, &value),
            "open" => open_op(&value),
            "sign" => sign_op(self, &value),
            "mint" => mint_op(&value),
            "save_links" => save_links(&value),
            "load_links" => load_links(&value),
            "safety" => safety_op(&value),
            "attest" => attest_op(&value),
            "split" => split_op(&value),
            "combine" => combine_op(&value),
            "transfer" => transfer_op(self, &value),
            "recovery_generate" => recovery_generate_op(),
            "recovery_parse" => recovery_parse_op(&value),
            "recovery_sign" => recovery_sign_op(&value),
            "recovery_wrap" => recovery_wrap_op(&value),
            "recovery_unwrap" => recovery_unwrap_op(&value),
            "backup_seal" => backup_seal_op(&value),
            "backup_open" => backup_open_op(&value),
            _ => err("op"),
        })
    }

    #[cfg(test)]
    fn ask_line(&mut self, line: &str) -> String {
        let mut value: Value = serde_json::from_str(line).expect("request");
        value["version"] = json!(ENVELOPE_VERSION);
        Helper::line(self, &value.to_string())
    }
}

fn keygen(helper: &mut Helper) -> String {
    helper.next = helper.next.saturating_add(1);
    let id = format!("k{}", helper.next);
    let signing = RelayKey::generate();
    let ed25519 = signing.public_key();
    let secret = StaticSecret::from(random_bytes());
    let x25519 = PublicKey::from(&secret).to_bytes();
    helper.keys.insert(id.clone(), signing);
    helper
        .x25519
        .insert(id.clone(), Zeroizing::new(secret.to_bytes()));
    json!({
        "ok": true,
        "id": id,
        "ed25519": hex_encode(&ed25519),
        "x25519": hex_encode(&x25519),
    })
    .to_string()
}

fn pair_op(value: &Value) -> String {
    let Some(partnership_id) = value.get("partnership_id").and_then(Value::as_str) else {
        return err("partnership");
    };
    if partnership_id.is_empty() {
        return err("partnership");
    }
    let Ok(state) = begin_pair() else {
        return err("pair");
    };
    let Ok((accept, root)) = accept_pair(&state.x25519_public, &state.kem_public, partnership_id)
    else {
        return err("pair");
    };
    let Ok(finished) = finish_pair(
        state,
        &accept.x25519_public,
        &accept.kem_ciphertext,
        partnership_id,
    ) else {
        return err("pair");
    };
    if finished != root {
        return err("pair");
    }
    json!({"ok": true, "root": hex_encode(&root)}).to_string()
}

fn content_op(value: &Value) -> String {
    let Ok(root) = decode_key(value.get("root")) else {
        return err("root");
    };
    let Some(purpose) = value.get("purpose").and_then(Value::as_str) else {
        return err("purpose");
    };
    let key = content_key(&root, purpose);
    json!({"ok": true, "key": hex_encode(&key)}).to_string()
}

fn seal_op(helper: &Helper, value: &Value) -> String {
    let Some(material) = helper.keys.get(text(value, "key_id")) else {
        return err("key");
    };
    let Ok(key) = decode_key(value.get("content_key")) else {
        return err("key");
    };
    let Some(channel) = value.get("channel").and_then(Value::as_str) else {
        return err("channel");
    };
    let Some(sender) = value.get("sender").and_then(Value::as_str) else {
        return err("sender");
    };
    let Some(counter) = value.get("counter").and_then(Value::as_u64) else {
        return err("counter");
    };
    let Ok(kind) = json_u8(value, "kind") else {
        return err("kind");
    };
    let Ok(plaintext) = decode_hex_field(value, "plaintext") else {
        return err("plaintext");
    };
    let Ok(key_epoch) = json_u32(value, "key_epoch") else {
        return err("epoch");
    };
    let Ok(sealed) = seal(&SealInput {
        kind,
        channel,
        sender_device_id: sender,
        counter,
        key_epoch,
        plaintext: &plaintext,
        key: &key,
        signer: material,
    }) else {
        return err("envelope");
    };
    json!({
        "ok": true,
        "nonce": hex_encode(&sealed.nonce),
        "ciphertext": hex_encode(&sealed.ciphertext),
        "signature": hex_encode(&sealed.signature),
    })
    .to_string()
}

fn open_op(value: &Value) -> String {
    let Ok(key) = decode_key(value.get("content_key")) else {
        return err("key");
    };
    let Some(channel) = value.get("channel").and_then(Value::as_str) else {
        return err("channel");
    };
    let Some(sender) = value.get("sender").and_then(Value::as_str) else {
        return err("sender");
    };
    let Some(counter) = value.get("counter").and_then(Value::as_u64) else {
        return err("counter");
    };
    let Ok(kind) = json_u8(value, "kind") else {
        return err("kind");
    };
    let Ok(nonce) = decode_hex_field(value, "nonce") else {
        return err("nonce");
    };
    let Ok(ciphertext) = decode_hex_field(value, "ciphertext") else {
        return err("ciphertext");
    };
    let Ok(signature) = decode_hex_field(value, "signature") else {
        return err("signature");
    };
    let Ok(sender_public) = decode_key(value.get("sender_public")) else {
        return err("sender_public");
    };
    let Ok(key_epoch) = json_u32(value, "key_epoch") else {
        return err("epoch");
    };
    let view = EnvelopeView {
        kind,
        channel,
        sender_device_id: sender,
        counter,
        key_epoch,
        nonce: &nonce,
        ciphertext: &ciphertext,
        signature: &signature,
        sender_public: &sender_public,
    };
    match open_sealed(&view, &key) {
        Ok(plaintext) => json!({"ok": true, "plaintext": hex_encode(&plaintext)}).to_string(),
        Err(_) => err("envelope"),
    }
}

fn sign_op(helper: &Helper, value: &Value) -> String {
    let Some(material) = helper.keys.get(text(value, "key_id")) else {
        return err("key");
    };
    let Ok(message) = decode_hex_field(value, "message") else {
        return err("message");
    };
    let signature = material.sign(&message);
    json!({"ok": true, "signature": hex_encode(&signature)}).to_string()
}

fn mint_op(value: &Value) -> String {
    let Ok(allowed) = decode_keys(value.get("allowed")) else {
        return err("allowed");
    };
    let Some(items) = value.get("decisions").and_then(Value::as_array) else {
        return err("decisions");
    };
    let mut partners = Vec::new();
    let mut messages = Vec::new();
    let mut signatures = Vec::new();
    let mut minutes = Vec::new();
    let mut approved = Vec::new();
    for item in items {
        let Ok(partner) = decode_key(item.get("partner")) else {
            return err("partner");
        };
        let Ok(message) = decode_hex_field(item, "message") else {
            return err("message");
        };
        let Ok(signature) = decode_hex_field(item, "signature") else {
            return err("signature");
        };
        let Ok(approved_minutes) = json_i32(item, "approved_minutes") else {
            return err("minutes");
        };
        let Some(is_approved) = item.get("approved").and_then(Value::as_bool) else {
            return err("approved");
        };
        partners.push(partner);
        messages.push(message);
        signatures.push(signature);
        minutes.push(approved_minutes);
        approved.push(is_approved);
    }
    let checks: Vec<DecisionCheck<'_>> = (0..partners.len())
        .map(|index| DecisionCheck {
            partner: &partners[index],
            message: &messages[index],
            signature: &signatures[index],
            approved_minutes: minutes[index],
            approved: approved[index],
        })
        .collect();
    let Ok(asked) = json_i32(value, "asked_minutes") else {
        return err("asked");
    };
    let Ok(cap) = json_i32(value, "cap") else {
        return err("cap");
    };
    let Some(min_approvals) = value.get("min_approvals").and_then(Value::as_u64) else {
        return err("quorum");
    };
    let Ok(min_approvals) = usize::try_from(min_approvals) else {
        return err("quorum");
    };
    match mint_grant(&allowed, &checks, asked, min_approvals, cap) {
        Ok(minted) => {
            let approvers: Vec<String> =
                minted.approvers.iter().map(|key| hex_encode(key)).collect();
            json!({
                "ok": true,
                "minutes": minted.minutes,
                "approvers": approvers,
            })
            .to_string()
        }
        Err(error) => err(buddy_code(&error)),
    }
}

fn buddy_code(error: &BuddyError) -> &'static str {
    match error {
        BuddyError::Signature => "signature",
        BuddyError::Unlinked => "unlinked",
        BuddyError::Minutes => "minutes",
        BuddyError::Quorum => "quorum",
        BuddyError::Empty => "empty",
    }
}

fn load_device(helper: &mut Helper, value: &Value) -> String {
    let dir = text(value, "dir");
    if dir.is_empty() {
        return err("dir");
    }
    let dir = Path::new(dir);
    if fs::create_dir_all(dir).is_err() {
        return err("dir");
    }
    let seed_path = dir.join("ed25519.seed");
    let signing = if seed_path.is_file() {
        match RelayKey::load(&seed_path) {
            Ok(key) => key,
            Err(_) => return err("key"),
        }
    } else {
        let key = RelayKey::generate();
        if key.store(&seed_path).is_err() {
            return err("key");
        }
        key
    };
    helper.next = helper.next.saturating_add(1);
    let id = format!("k{}", helper.next);
    let Ok(x25519) = load_x25519(helper, &id, dir) else {
        return err("key");
    };
    let ed25519 = signing.public_key();
    helper.keys.insert(id.clone(), signing);
    json!({
        "ok": true,
        "id": id,
        "ed25519": hex_encode(&ed25519),
        "x25519": hex_encode(&x25519),
    })
    .to_string()
}

fn pair_begin(helper: &mut Helper) -> String {
    let Ok(state) = begin_pair() else {
        return err("pair");
    };
    helper.next = helper.next.saturating_add(1);
    let id = format!("p{}", helper.next);
    let x25519 = state.x25519_public;
    let kem = state.kem_public.clone();
    helper.pairs.insert(id.clone(), state);
    json!({
        "ok": true,
        "id": id,
        "x25519": hex_encode(&x25519),
        "kem_public": hex_encode(&kem),
    })
    .to_string()
}

fn pair_accept(helper: &mut Helper, value: &Value) -> String {
    let Ok(kem) = decode_hex_field(value, "their_kem") else {
        return err("key");
    };
    let Ok(opened) = open_accept(&kem) else {
        return err("pair");
    };
    helper.next = helper.next.saturating_add(1);
    let id = format!("a{}", helper.next);
    let x25519 = opened.x25519_public;
    let ciphertext = opened.kem_ciphertext.clone();
    helper.accepts.insert(id.clone(), opened);
    json!({
        "ok": true,
        "id": id,
        "x25519": hex_encode(&x25519),
        "kem_ciphertext": hex_encode(&ciphertext),
    })
    .to_string()
}

fn pair_root(helper: &mut Helper, value: &Value) -> String {
    let id = text(value, "id");
    let Some(opened) = helper.accepts.remove(id) else {
        return err("pair");
    };
    let Ok(their_x) = decode_key(value.get("their_x")) else {
        return err("key");
    };
    let partnership_id = text(value, "partnership_id");
    if partnership_id.is_empty() {
        return err("partnership");
    }
    let Ok(root) = complete_accept(opened, &their_x, partnership_id) else {
        return err("pair");
    };
    json!({"ok": true, "root": hex_encode(&root)}).to_string()
}

fn pair_finish(helper: &mut Helper, value: &Value) -> String {
    let id = text(value, "id");
    let Some(state) = helper.pairs.remove(id) else {
        return err("pair");
    };
    let Ok(their_x) = decode_key(value.get("their_x")) else {
        return err("key");
    };
    let Ok(ciphertext) = decode_hex_field(value, "kem_ciphertext") else {
        return err("key");
    };
    let partnership_id = text(value, "partnership_id");
    if partnership_id.is_empty() {
        return err("partnership");
    }
    let Ok(root) = finish_pair(state, &their_x, &ciphertext, partnership_id) else {
        return err("pair");
    };
    json!({"ok": true, "root": hex_encode(&root)}).to_string()
}

fn save_links(value: &Value) -> String {
    let dir = text(value, "dir");
    if dir.is_empty() {
        return err("dir");
    }
    let Some(links) = value.get("links").and_then(Value::as_array) else {
        return err("links");
    };
    for link in links {
        let partnership = text(link, "partnership_id");
        if partnership.is_empty() || decode_key(link.get("partner_ed")).is_err() {
            return err("links");
        }
        if decode_key(link.get("content_key")).is_err() {
            return err("links");
        }
        if link.get("counter").and_then(Value::as_u64).is_none() {
            return err("links");
        }
    }
    let Ok(bytes) = serde_json::to_vec(links) else {
        return err("links");
    };
    if write_secret(&Path::new(dir).join("links.json"), &bytes).is_err() {
        return err("links");
    }
    json!({"ok": true}).to_string()
}

fn load_links(value: &Value) -> String {
    let dir = text(value, "dir");
    if dir.is_empty() {
        return err("dir");
    }
    let path = Path::new(dir).join("links.json");
    if !path.is_file() {
        return json!({"ok": true, "links": []}).to_string();
    }
    let Ok(bytes) = fs::read(&path) else {
        return err("links");
    };
    let Ok(links) = serde_json::from_slice::<Value>(&bytes) else {
        return err("links");
    };
    if !links.is_array() {
        return err("links");
    }
    json!({"ok": true, "links": links}).to_string()
}

fn load_x25519(helper: &mut Helper, id: &str, dir: &Path) -> Result<[u8; 32], ()> {
    let secret_path = dir.join("x25519.secret");
    let public_path = dir.join("x25519.pub");
    if secret_path.is_file() {
        let bytes = fs::read(&secret_path).map_err(|_| ())?;
        let Some(secret) = array32(&bytes) else {
            return Err(());
        };
        let public = PublicKey::from(&StaticSecret::from(secret)).to_bytes();
        if public_path.is_file() {
            let stored = fs::read(&public_path).map_err(|_| ())?;
            if stored.as_slice() != public {
                return array32(&stored).ok_or(());
            }
        } else if write_secret(&public_path, &public).is_err() {
            return Err(());
        }
        helper.x25519.insert(id.to_owned(), Zeroizing::new(secret));
        return Ok(public);
    }
    if public_path.is_file() {
        let stored = fs::read(&public_path).map_err(|_| ())?;
        return array32(&stored).ok_or(());
    }
    let secret = StaticSecret::from(random_bytes());
    let secret_bytes = secret.to_bytes();
    let public = PublicKey::from(&secret).to_bytes();
    if write_secret(&secret_path, &secret_bytes).is_err() {
        return Err(());
    }
    if write_secret(&public_path, &public).is_err() {
        return Err(());
    }
    helper
        .x25519
        .insert(id.to_owned(), Zeroizing::new(secret_bytes));
    Ok(public)
}

fn array32(bytes: &[u8]) -> Option<[u8; 32]> {
    bytes.try_into().ok()
}

fn safety_op(value: &Value) -> String {
    let Ok(left) = decode_key(value.get("left")) else {
        return err("key");
    };
    let Ok(right) = decode_key(value.get("right")) else {
        return err("key");
    };
    json!({"ok": true, "digits": safety_number(&left, &right)}).to_string()
}

fn attest_op(value: &Value) -> String {
    let Ok(report) = decode_hex_or_empty(value, "report") else {
        return err("report");
    };
    let Ok(spki) = decode_hex_or_empty(value, "tls_spki") else {
        return err("spki");
    };
    let Ok(nonce) = decode_hex_or_empty(value, "nonce") else {
        return err("nonce");
    };
    let expected = report_data(&spki, &nonce);
    let catalog = text(value, "catalog");
    let pins = pinned_measurements(catalog);
    let trust = judge_pins(&report, &expected, &pins);
    json!({
        "ok": true,
        "trust": trust_name(trust),
        "shares_allowed": shares_allowed(trust),
    })
    .to_string()
}

fn judge_pins(report: &[u8], expected: &[u8; 64], pins: &[[u8; 48]]) -> crate::attest::Trust {
    if pins.is_empty() {
        return judge(report, expected, None);
    }
    let mut fallback = crate::attest::Trust::DevOnly;
    for pin in pins {
        let judged = judge(report, expected, Some(pin));
        if judged == crate::attest::Trust::Unverified || judged == crate::attest::Trust::FakeMatch {
            return judged;
        }
        fallback = judged;
    }
    fallback
}

fn trust_name(trust: crate::attest::Trust) -> &'static str {
    match trust {
        crate::attest::Trust::DevOnly => "dev_only",
        crate::attest::Trust::FakeMatch => "fake_match",
        crate::attest::Trust::Unverified => "unverified",
    }
}

fn split_op(value: &Value) -> String {
    let Ok(secret) = decode_hex_field(value, "secret") else {
        return err("secret");
    };
    let Ok(threshold) = json_u8(value, "threshold") else {
        return err("threshold");
    };
    let Ok(count) = json_u8(value, "count") else {
        return err("count");
    };
    match split_secret(&secret, threshold, count) {
        Ok(shares) => {
            let encoded: Vec<String> = shares.iter().map(|part| hex_encode(part)).collect();
            json!({"ok": true, "shares": encoded}).to_string()
        }
        Err(_) => err("share"),
    }
}

fn combine_op(value: &Value) -> String {
    let Some(items) = value.get("parts").and_then(Value::as_array) else {
        return err("parts");
    };
    let mut parts = Vec::with_capacity(items.len());
    for item in items {
        let Some(text) = item.as_str() else {
            return err("parts");
        };
        let Ok(bytes) = data_encoding::HEXLOWER.decode(text.as_bytes()) else {
            return err("parts");
        };
        parts.push(bytes);
    }
    let Ok(threshold) = json_u8(value, "threshold") else {
        return err("threshold");
    };
    match combine_secret(&parts, threshold) {
        Ok(secret) => json!({"ok": true, "secret": hex_encode(&secret)}).to_string(),
        Err(_) => err("share"),
    }
}

fn transfer_op(helper: &Helper, value: &Value) -> String {
    match text(value, "action") {
        "new" => {
            let key = random_account_key();
            json!({"ok": true, "account_key": hex_encode(&key)}).to_string()
        }
        "wrap" => transfer_wrap(helper, value),
        "seal" => transfer_seal(helper, value),
        "sas" => transfer_sas_op(value),
        "open" => transfer_open(helper, value),
        _ => err("transfer"),
    }
}

fn transfer_wrap(helper: &Helper, value: &Value) -> String {
    let Ok(secret) = x_secret(helper, text(value, "key_id")) else {
        return err("key");
    };
    let Ok(peer) = decode_key(value.get("peer_x")) else {
        return err("key");
    };
    let Ok(key) = crate::account::transfer_envelope_key(&secret, &peer) else {
        return err("transfer");
    };
    json!({"ok": true, "key": hex_encode(&key)}).to_string()
}

fn transfer_seal(helper: &Helper, value: &Value) -> String {
    let Some(material) = helper.keys.get(text(value, "key_id")) else {
        return err("key");
    };
    let Ok(secret) = x_secret(helper, text(value, "key_id")) else {
        return err("key");
    };
    let Ok(account_key) = decode_key(value.get("account_key")) else {
        return err("key");
    };
    let Ok(recipient) = decode_key(value.get("recipient_x")) else {
        return err("key");
    };
    let sender_x = PublicKey::from(&secret).to_bytes();
    let Ok((transfer, sas)) = seal_account_key(&account_key, material, &sender_x, &recipient)
    else {
        return err("transfer");
    };
    json!({
        "ok": true,
        "sas": sas,
        "sender_x": hex_encode(&sender_x),
        "ephemeral": hex_encode(&transfer.ephemeral_public),
        "nonce": hex_encode(&transfer.nonce),
        "ciphertext": hex_encode(&transfer.ciphertext),
        "signature": hex_encode(&transfer.signature),
    })
    .to_string()
}

fn transfer_sas_op(value: &Value) -> String {
    let Ok(sender) = decode_key(value.get("sender_x")) else {
        return err("key");
    };
    let Ok(recipient) = decode_key(value.get("recipient_x")) else {
        return err("key");
    };
    let Ok(ephemeral) = decode_key(value.get("ephemeral")) else {
        return err("key");
    };
    json!({"ok": true, "sas": transfer_sas(&sender, &recipient, &ephemeral)}).to_string()
}

fn transfer_open(helper: &Helper, value: &Value) -> String {
    let Ok(secret) = x_secret(helper, text(value, "key_id")) else {
        return err("key");
    };
    let Ok(sender_ed) = decode_key(value.get("sender_ed")) else {
        return err("key");
    };
    let Ok(sender_x) = decode_key(value.get("sender_x")) else {
        return err("key");
    };
    let Ok(ephemeral) = decode_key(value.get("ephemeral")) else {
        return err("key");
    };
    let Ok(nonce) = decode_hex_field(value, "nonce") else {
        return err("nonce");
    };
    let Ok(ciphertext) = decode_hex_field(value, "ciphertext") else {
        return err("ciphertext");
    };
    let Ok(signature) = decode_hex_field(value, "signature") else {
        return err("signature");
    };
    let Ok(nonce) = array_n::<24>(&nonce) else {
        return err("nonce");
    };
    let Ok(signature) = array_n::<64>(&signature) else {
        return err("signature");
    };
    let transfer = crate::account::AccountTransfer {
        ephemeral_public: ephemeral,
        nonce,
        ciphertext,
        signature,
    };
    match open_account_key(&transfer, &secret, &sender_ed, &sender_x) {
        Ok((key, sas)) => {
            json!({"ok": true, "account_key": hex_encode(&key), "sas": sas}).to_string()
        }
        Err(_) => err("transfer"),
    }
}

fn recovery_generate_op() -> String {
    let secret = generate_recovery_secret();
    let Ok(auth) = derive_recovery_auth_key(&secret) else {
        return err("recovery");
    };
    json!({
        "ok": true,
        "key": format_recovery_key(&secret),
        "auth_pub": hex_encode(&auth.public_key()),
    })
    .to_string()
}

fn recovery_parse_op(value: &Value) -> String {
    let Ok(secret) = parse_recovery_key(text(value, "key")) else {
        return err("key");
    };
    let Ok(auth) = derive_recovery_auth_key(&secret) else {
        return err("recovery");
    };
    json!({
        "ok": true,
        "key": format_recovery_key(&secret),
        "auth_pub": hex_encode(&auth.public_key()),
    })
    .to_string()
}

fn recovery_sign_op(value: &Value) -> String {
    let Ok(secret) = parse_recovery_key(text(value, "key")) else {
        return err("key");
    };
    let Ok(message) = decode_hex_field(value, "message") else {
        return err("message");
    };
    let Ok(auth) = derive_recovery_auth_key(&secret) else {
        return err("recovery");
    };
    let sig = auth.sign(&message);
    json!({
        "ok": true,
        "auth_pub": hex_encode(&auth.public_key()),
        "signature": hex_encode(&sig),
    })
    .to_string()
}

fn recovery_wrap_op(value: &Value) -> String {
    let Ok(secret) = parse_recovery_key(text(value, "key")) else {
        return err("key");
    };
    let Ok(plaintext) = decode_hex_field(value, "plaintext") else {
        return err("plaintext");
    };
    match wrap_recovery_blob(&secret, &plaintext) {
        Ok(blob) => json!({"ok": true, "blob": hex_encode(&blob)}).to_string(),
        Err(_) => err("recovery"),
    }
}

fn recovery_unwrap_op(value: &Value) -> String {
    let Ok(secret) = parse_recovery_key(text(value, "key")) else {
        return err("key");
    };
    let Ok(blob) = decode_hex_field(value, "blob") else {
        return err("blob");
    };
    match unwrap_recovery_blob(&secret, &blob) {
        Ok(plaintext) => json!({"ok": true, "plaintext": hex_encode(&plaintext)}).to_string(),
        Err(_) => err("recovery"),
    }
}

fn backup_seal_op(value: &Value) -> String {
    let passphrase = text(value, "passphrase");
    let Ok(plaintext) = decode_hex_field(value, "plaintext") else {
        return err("plaintext");
    };
    match seal_offline_backup(passphrase, &plaintext) {
        Ok(archive) => json!({"ok": true, "archive": hex_encode(&archive)}).to_string(),
        Err(_) => err("backup"),
    }
}

fn backup_open_op(value: &Value) -> String {
    let passphrase = text(value, "passphrase");
    let Ok(archive) = decode_hex_field(value, "archive") else {
        return err("archive");
    };
    match open_offline_backup(passphrase, &archive) {
        Ok(plaintext) => json!({"ok": true, "plaintext": hex_encode(&plaintext)}).to_string(),
        Err(_) => err("backup"),
    }
}

fn x_secret(helper: &Helper, id: &str) -> Result<StaticSecret, ()> {
    let bytes = helper.x25519.get(id).ok_or(())?;
    Ok(StaticSecret::from(**bytes))
}

fn array_n<const N: usize>(bytes: &[u8]) -> Result<[u8; N], ()> {
    bytes.try_into().map_err(|_| ())
}

fn decode_hex_or_empty(value: &Value, name: &str) -> Result<Vec<u8>, ()> {
    match value.get(name).and_then(Value::as_str) {
        None | Some("") => Ok(Vec::new()),
        Some(_) => decode_hex_field(value, name),
    }
}

fn version_ok(value: &Value) -> bool {
    value.get("version").and_then(Value::as_u64) == Some(ENVELOPE_VERSION)
}

fn stamp(body: &str) -> String {
    let Ok(mut value) = serde_json::from_str::<Value>(body) else {
        return err("json");
    };
    value["version"] = json!(ENVELOPE_VERSION);
    value.to_string()
}

fn err(code: &str) -> String {
    json!({"version": ENVELOPE_VERSION, "ok": false, "error": code}).to_string()
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or("")
}

fn decode_hex_field(value: &Value, name: &str) -> Result<Vec<u8>, ()> {
    let text = value.get(name).and_then(Value::as_str).ok_or(())?;
    data_encoding::HEXLOWER
        .decode(text.as_bytes())
        .map_err(|_| ())
}

fn decode_key(value: Option<&Value>) -> Result<[u8; 32], ()> {
    let text = value.and_then(Value::as_str).ok_or(())?;
    hex_decode_32(text).map_err(|_| ())
}

fn decode_keys(value: Option<&Value>) -> Result<Vec<[u8; 32]>, ()> {
    let items = value.and_then(Value::as_array).ok_or(())?;
    let mut keys = Vec::with_capacity(items.len());
    for item in items {
        keys.push(decode_key(Some(item))?);
    }
    Ok(keys)
}

fn json_u8(value: &Value, name: &str) -> Result<u8, ()> {
    let number = value.get(name).and_then(Value::as_u64).ok_or(())?;
    u8::try_from(number).map_err(|_| ())
}

fn json_u32(value: &Value, name: &str) -> Result<u32, ()> {
    let Some(number) = value.get(name).and_then(Value::as_u64) else {
        return Ok(0);
    };
    u32::try_from(number).map_err(|_| ())
}

fn json_i32(value: &Value, name: &str) -> Result<i32, ()> {
    let number = value.get(name).and_then(Value::as_i64).ok_or(())?;
    i32::try_from(number).map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::Helper;
    use crate::identity::verify;
    use serde_json::{Value, json};

    #[test]
    fn sign_verifies_and_mint_rejects_a_longer_approval_and_a_bad_signature() {
        let mut helper = Helper::new();
        let created = parsed(&helper.ask_line(r#"{"op":"keygen"}"#));
        assert_eq!(created["ok"], true);
        let id = created["id"].as_str().expect("id");
        let public = created["ed25519"].as_str().expect("public");
        let message = data_encoding::HEXLOWER.encode(b"req-1|30|approved");
        let signed = parsed(
            &helper.ask_line(
                &json!({
                    "op": "sign",
                    "key_id": id,
                    "message": message,
                })
                .to_string(),
            ),
        );
        assert_eq!(signed["ok"], true);
        let signature = signed["signature"].as_str().expect("signature");
        let public_bytes = crate::identity::hex_decode_32(public).expect("public");
        let message_bytes = data_encoding::HEXLOWER
            .decode(message.as_bytes())
            .expect("message");
        let signature_bytes = data_encoding::HEXLOWER
            .decode(signature.as_bytes())
            .expect("signature");
        assert!(verify(&public_bytes, &message_bytes, &signature_bytes).is_ok());

        let mismatched = mint(&mut helper, public, &message, signature, 40);
        assert_eq!(mismatched["ok"], false);
        assert_eq!(mismatched["error"], "signature");

        let long_message = data_encoding::HEXLOWER.encode(b"req-1|40|approved");
        let long_signed = parsed(
            &helper.ask_line(
                &json!({
                    "op": "sign",
                    "key_id": id,
                    "message": long_message,
                })
                .to_string(),
            ),
        );
        assert_eq!(long_signed["ok"], true);
        let long_signature = long_signed["signature"].as_str().expect("signature");
        let too_long = mint(&mut helper, public, &long_message, long_signature, 40);
        assert_eq!(too_long["ok"], false);
        assert_eq!(too_long["error"], "minutes");

        let forged = mint(&mut helper, public, &message, &"00".repeat(64), 30);
        assert_eq!(forged["ok"], false);
        assert_eq!(forged["error"], "signature");
    }

    #[test]
    fn hybrid_pair_returns_one_root() {
        let mut helper = Helper::new();
        let paired = parsed(&helper.ask_line(r#"{"op":"pair","partnership_id":"pair-1"}"#));
        assert_eq!(paired["ok"], true);
        let root = paired["root"].as_str().expect("root");
        assert_eq!(root.len(), 64);
    }

    #[test]
    fn split_pair_matches_across_two_helpers() {
        let mut inviter = Helper::new();
        let mut acceptor = Helper::new();
        let begun = parsed(&inviter.ask_line(r#"{"op":"pair_begin"}"#));
        assert_eq!(begun["ok"], true);
        let accepted = parsed(
            &acceptor.ask_line(
                &json!({
                    "op": "pair_accept",
                    "their_kem": begun["kem_public"],
                })
                .to_string(),
            ),
        );
        assert_eq!(accepted["ok"], true);
        let finished = parsed(
            &inviter.ask_line(
                &json!({
                    "op": "pair_finish",
                    "id": begun["id"],
                    "their_x": accepted["x25519"],
                    "kem_ciphertext": accepted["kem_ciphertext"],
                    "partnership_id": "pair-2",
                })
                .to_string(),
            ),
        );
        let rooted = parsed(
            &acceptor.ask_line(
                &json!({
                    "op": "pair_root",
                    "id": accepted["id"],
                    "their_x": begun["x25519"],
                    "partnership_id": "pair-2",
                })
                .to_string(),
            ),
        );
        assert_eq!(finished["ok"], true);
        assert_eq!(finished["root"], rooted["root"]);
    }

    fn mint(
        helper: &mut Helper,
        public: &str,
        message: &str,
        signature: &str,
        minutes: i32,
    ) -> Value {
        parsed(
            &helper.ask_line(
                &json!({
                    "op": "mint",
                    "allowed": [public],
                    "asked_minutes": 30,
                    "min_approvals": 1,
                    "cap": 30,
                    "decisions": [{
                        "partner": public,
                        "message": message,
                        "signature": signature,
                        "approved_minutes": minutes,
                        "approved": true,
                    }],
                })
                .to_string(),
            ),
        )
    }

    fn parsed(line: &str) -> Value {
        serde_json::from_str(line).expect("json")
    }

    #[test]
    fn safety_number_ignores_key_order() {
        let mut helper = Helper::new();
        let left = parsed(&helper.ask_line(r#"{"op":"keygen"}"#));
        let right = parsed(&helper.ask_line(r#"{"op":"keygen"}"#));
        let swapped = parsed(&helper.ask_line(r#"{"op":"keygen"}"#));
        let digits = parsed(
            &helper.ask_line(
                &json!({
                    "op": "safety",
                    "left": left["ed25519"],
                    "right": right["ed25519"],
                })
                .to_string(),
            ),
        );
        let flipped = parsed(
            &helper.ask_line(
                &json!({
                    "op": "safety",
                    "left": right["ed25519"],
                    "right": left["ed25519"],
                })
                .to_string(),
            ),
        );
        assert_eq!(digits["digits"], flipped["digits"]);
        let other = parsed(
            &helper.ask_line(
                &json!({
                    "op": "safety",
                    "left": left["ed25519"],
                    "right": swapped["ed25519"],
                })
                .to_string(),
            ),
        );
        assert_ne!(digits["digits"], other["digits"]);
    }

    #[test]
    fn attest_and_split_round_trip() {
        let mut helper = Helper::new();
        let empty = parsed(
            &helper.ask_line(
                &json!({"op": "attest", "report": "", "tls_spki": "aa", "nonce": "bb", "catalog": ""})
                    .to_string(),
            ),
        );
        assert_eq!(empty["trust"], "dev_only");
        assert_eq!(empty["shares_allowed"], false);

        let secret = "00112233445566778899aabbccddeeff"; // gitleaks:allow
        let split = parsed(
            &helper.ask_line(
                &json!({
                    "op": "split",
                    "secret": secret,
                    "threshold": 2,
                    "count": 3,
                })
                .to_string(),
            ),
        );
        assert_eq!(split["ok"], true);
        let shares = split["shares"].as_array().expect("shares");
        let combined = parsed(
            &helper.ask_line(
                &json!({
                    "op": "combine",
                    "parts": [shares[0], shares[1]],
                    "threshold": 2,
                })
                .to_string(),
            ),
        );
        assert_eq!(combined["secret"], secret);
    }

    #[test]
    fn transfer_seal_shows_sas_before_open() {
        let mut helper = Helper::new();
        let left = parsed(&helper.ask_line(r#"{"op":"keygen"}"#));
        let right = parsed(&helper.ask_line(r#"{"op":"keygen"}"#));
        let account = parsed(&helper.ask_line(r#"{"op":"transfer","action":"new"}"#));
        let sealed = parsed(
            &helper.ask_line(
                &json!({
                    "op": "transfer",
                    "action": "seal",
                    "key_id": left["id"],
                    "account_key": account["account_key"],
                    "recipient_x": right["x25519"],
                })
                .to_string(),
            ),
        );
        assert_eq!(sealed["ok"], true);
        let sas = parsed(
            &helper.ask_line(
                &json!({
                    "op": "transfer",
                    "action": "sas",
                    "sender_x": sealed["sender_x"],
                    "recipient_x": right["x25519"],
                    "ephemeral": sealed["ephemeral"],
                })
                .to_string(),
            ),
        );
        assert_eq!(sas["sas"], sealed["sas"]);
        let opened = parsed(
            &helper.ask_line(
                &json!({
                    "op": "transfer",
                    "action": "open",
                    "key_id": right["id"],
                    "sender_ed": left["ed25519"],
                    "sender_x": sealed["sender_x"],
                    "ephemeral": sealed["ephemeral"],
                    "nonce": sealed["nonce"],
                    "ciphertext": sealed["ciphertext"],
                    "signature": sealed["signature"],
                })
                .to_string(),
            ),
        );
        assert_eq!(opened["ok"], true);
        assert_eq!(opened["account_key"], account["account_key"]);
        assert_eq!(opened["sas"], sealed["sas"]);
    }

    #[test]
    fn line_rejects_a_missing_field() {
        let mut helper = Helper::new();
        let rejected = parsed(&helper.line(r#"{"version":1}"#));
        assert_eq!(rejected["ok"], false);
        assert_eq!(rejected["error"], "op");
        assert_eq!(rejected["version"].as_u64(), Some(super::ENVELOPE_VERSION));
    }

    #[test]
    fn line_rejects_a_wrong_version() {
        let mut helper = Helper::new();
        let rejected = parsed(&helper.line(r#"{"version":2,"op":"keygen"}"#));
        assert_eq!(rejected["ok"], false);
        assert_eq!(rejected["error"], "version");
        assert_eq!(rejected["version"].as_u64(), Some(super::ENVELOPE_VERSION));
    }
}
