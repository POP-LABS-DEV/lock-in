use super::*;
use lockin_proto::activity::v1::TamperKind;

fn scratch(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lockin-tamper-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("dir");
    dir
}

fn record(id: &str, at: i64) -> TamperRecord {
    TamperRecord {
        id: id.to_owned(),
        at_unix_ms: at,
        kind: i32::from(TamperKind::AccessibilityDisabled),
        detail: "Accessibility service is off".to_owned(),
        ..TamperRecord::default()
    }
}

fn path_of(dir: &Path) -> String {
    dir.to_str().expect("utf8").to_owned()
}

#[test]
fn a_record_round_trips_through_tamper_log() {
    let _seed = SeedGuard::isolate();
    let dir = scratch("round");
    let path = path_of(&dir);
    let written = record("accessibility-off:10", 10);
    append_tamper(path.clone(), written.encode_to_vec()).expect("append");
    let raw = fs::read(dir.join(LOG_NAME)).expect("file");
    let entry = LogEntry::decode_length_delimited(raw.as_slice()).expect("entry");
    assert_eq!(entry.seq, 1);
    assert_eq!(entry.prev_sha256, vec![0u8; 32]);
    assert_eq!(entry.signature.len(), 64);
    let log = TamperLog::decode(tamper_log(path, 0).expect("log").as_slice()).expect("decode");
    assert_eq!(log.records, vec![written]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn since_drops_an_older_record() {
    let _seed = SeedGuard::isolate();
    let dir = scratch("since");
    let path = path_of(&dir);
    append_tamper(path.clone(), record("a", 1_000).encode_to_vec()).expect("old");
    append_tamper(path.clone(), record("b", 5_000).encode_to_vec()).expect("new");
    let log = TamperLog::decode(tamper_log(path, 2_000).expect("log").as_slice()).expect("decode");
    assert_eq!(log.records.len(), 1);
    assert_eq!(log.records[0].id, "b");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_flipped_signature_is_tamper_chain_not_an_empty_log() {
    let _seed = SeedGuard::isolate();
    let dir = scratch("flip");
    let path = path_of(&dir);
    append_tamper(path.clone(), record("a", 10).encode_to_vec()).expect("append");
    let file = dir.join(LOG_NAME);
    let mut raw = fs::read(&file).expect("file");
    let last = raw.len() - 1;
    raw[last] ^= 0xff;
    fs::write(&file, &raw).expect("flip");
    let error = tamper_log(path, 0).expect_err("chain");
    match error {
        CoreError::Store { reason } => assert_eq!(reason, "tamper_chain"),
        other => panic!("expected tamper_chain, got {other}"),
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_same_id_appends_once() {
    let _seed = SeedGuard::isolate();
    let dir = scratch("once");
    let path = path_of(&dir);
    let bytes = record("same", 10).encode_to_vec();
    append_tamper(path.clone(), bytes.clone()).expect("first");
    append_tamper(path.clone(), bytes).expect("second");
    let log = TamperLog::decode(tamper_log(path, 0).expect("log").as_slice()).expect("decode");
    assert_eq!(log.records.len(), 1);
    let raw = fs::read(dir.join(LOG_NAME)).expect("file");
    let mut rest = raw.as_slice();
    let first = LogEntry::decode_length_delimited(&mut rest).expect("one");
    assert_eq!(rest.len(), 0);
    assert_eq!(first.signature.len(), 64);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ensure_device_seed_keeps_an_existing_32_byte_file() {
    let _seed = SeedGuard::isolate();
    let dir = scratch("seed");
    let path = path_of(&dir);
    let existing = [7u8; 32];
    fs::write(dir.join(SEED_NAME), existing).expect("seed");
    let loaded = ensure_device_seed(path).expect("load");
    assert_eq!(loaded, existing);
    assert_eq!(fs::read(dir.join(SEED_NAME)).expect("file"), existing);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sealed_seed_file_is_not_replaced_and_uses_the_memory_seed() {
    let _seed = SeedGuard::isolate();
    let dir = scratch("sealed");
    let path = path_of(&dir);
    let sealed = b"LKS1-not-a-raw-seed".to_vec();
    fs::write(dir.join(SEED_NAME), &sealed).expect("sealed");
    let missing = ensure_device_seed(path.clone()).expect_err("sealed");
    match missing {
        CoreError::Store { reason } => assert_eq!(reason, "device_seed"),
        other => panic!("expected device_seed, got {other}"),
    }
    assert_eq!(fs::read(dir.join(SEED_NAME)).expect("file"), sealed);
    let memory = [9u8; 32];
    set_device_seed(memory.to_vec()).expect("memory");
    let loaded = ensure_device_seed(path.clone()).expect("load");
    assert_eq!(loaded, memory);
    assert_eq!(fs::read(dir.join(SEED_NAME)).expect("file"), sealed);
    append_tamper(path.clone(), record("sealed", 10).encode_to_vec()).expect("append");
    let log = TamperLog::decode(tamper_log(path, 0).expect("log").as_slice()).expect("decode");
    assert_eq!(log.records.len(), 1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn repeated_reads_and_appends_reuse_verified_cache_without_re_verifying() {
    let _seed = SeedGuard::isolate();
    let dir = scratch("cache");
    let path = path_of(&dir);

    append_tamper(path.clone(), record("first", 1_000).encode_to_vec()).expect("first");
    append_tamper(path.clone(), record("second", 2_000).encode_to_vec()).expect("second");

    // Cold read after clearing the cache verifies once; subsequent reads and appends hit cache.
    let runs_for = |target: &Path| {
        gate()
            .verify_runs
            .iter()
            .find(|(cached_dir, _)| cached_dir == target)
            .map_or(0, |(_, count)| *count)
    };
    {
        let mut state = gate();
        evict_cache(&mut state.cache, &dir);
        state
            .verify_runs
            .retain(|(cached_dir, _)| cached_dir != &dir);
    }
    let first_read = TamperLog::decode(tamper_log(path.clone(), 0).expect("cold read").as_slice())
        .expect("decode");
    assert_eq!(first_read.records.len(), 2);
    let after_cold = runs_for(&dir);
    assert_eq!(after_cold, 1);

    let second_read = TamperLog::decode(
        tamper_log(path.clone(), 1_500)
            .expect("hot read")
            .as_slice(),
    )
    .expect("decode");
    assert_eq!(second_read.records.len(), 1);
    assert_eq!(second_read.records[0].id, "second");
    assert_eq!(runs_for(&dir), after_cold);

    append_tamper(path.clone(), record("third", 3_000).encode_to_vec()).expect("third");
    let third_read =
        TamperLog::decode(tamper_log(path.clone(), 0).expect("post-append").as_slice())
            .expect("decode");
    assert_eq!(third_read.records.len(), 3);
    assert_eq!(runs_for(&dir), after_cold);

    // Flipping a byte on disk invalidates the cache and fails chain verification.
    let file = dir.join(LOG_NAME);
    let mut raw = fs::read(&file).expect("raw");
    let last = raw.len() - 1;
    raw[last] ^= 0xff;
    fs::write(&file, &raw).expect("corrupt");
    let err = tamper_log(path, 0).expect_err("corrupted file must fail");
    assert!(matches!(err, CoreError::Store { reason } if reason == "tamper_chain"));
    let _ = fs::remove_dir_all(&dir);
}
