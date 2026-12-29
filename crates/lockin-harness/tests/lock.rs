use lockin_harness::{LOCK_HELD_ENV, harness_lock_path, lock_held_assignment};

#[test]
fn lock_held_env_matches_ctl_script() {
    assert_eq!(LOCK_HELD_ENV, "LOCKIN_HARNESS_LOCK_HELD");
    assert_eq!(
        lock_held_assignment(true),
        Some(("LOCKIN_HARNESS_LOCK_HELD", "1"))
    );
    assert_eq!(lock_held_assignment(false), None);
    assert_eq!(
        harness_lock_path()
            .file_name()
            .and_then(|name| name.to_str()),
        Some("lockin-harness.lock")
    );
}
