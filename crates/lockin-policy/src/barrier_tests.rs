use lockin_proto::commitment::v1::{
    BarrierStack, BuddyPath, Grant, NfcKeyPath, PasswordPath, PhrasePath, QrKeyPath,
    TrustedPersonPath, TypedTextPath, UnlockPath, UnlockRoute, WaitPath, WindowPath, unlock_path,
    window_path,
};
use lockin_proto::common::v1::{DayOfWeek, WeeklyWindow};

use crate::barrier::{
    BarrierStatus, PathAttempt, SecretAttempt, UnlockProgress, evaluate_barrier, restart_wait,
};
use crate::barrier_buddy::BuddyApproval;

const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 24 * 60 * MINUTE_MS;
const NOW: i64 = 1_700_000_000_000;
const SECRET: &[u8] = b"open-sesame";

fn wait_path(id: &str, minutes: i32) -> UnlockPath {
    UnlockPath {
        id: id.to_owned(),
        kind: Some(unlock_path::Kind::Wait(WaitPath { minutes })),
    }
}

fn password_path(after: i32, minutes: i32) -> UnlockPath {
    UnlockPath {
        id: "password".to_owned(),
        kind: Some(unlock_path::Kind::Password(PasswordPath {
            hash: SECRET.to_vec(),
            lockout_after_failures: after,
            lockout_minutes: minutes,
            ..PasswordPath::default()
        })),
    }
}

fn phrase_path() -> UnlockPath {
    UnlockPath {
        id: "phrase".to_owned(),
        kind: Some(unlock_path::Kind::Phrase(PhrasePath {
            phrase: "stay".to_owned(),
        })),
    }
}

fn trusted_path(hash: &[u8]) -> UnlockPath {
    UnlockPath {
        id: "trusted-person".to_owned(),
        kind: Some(unlock_path::Kind::TrustedPerson(TrustedPersonPath {
            hash: hash.to_vec(),
            ..TrustedPersonPath::default()
        })),
    }
}

fn buddy_path() -> UnlockPath {
    UnlockPath {
        id: "buddy".to_owned(),
        kind: Some(unlock_path::Kind::Buddy(BuddyPath {
            min_approvals: 1,
            ..BuddyPath::default()
        })),
    }
}

fn trusted_attempt(digest: &[u8]) -> PathAttempt<'_> {
    PathAttempt::Secret(SecretAttempt {
        path_id: "trusted-person",
        digest,
    })
}

fn stack(paths: Vec<UnlockPath>, escalation_minutes: i32, window_days: i32) -> BarrierStack {
    BarrierStack {
        paths,
        escalation_minutes,
        escalation_window_days: window_days,
        ..BarrierStack::default()
    }
}

fn grant_at(at: i64) -> Grant {
    Grant {
        starts_at_unix_ms: at,
        ..Grant::default()
    }
}

fn attempt(digest: &[u8]) -> PathAttempt<'_> {
    PathAttempt::Secret(SecretAttempt {
        path_id: "password",
        digest,
    })
}

fn phrase_attempt(text: &str) -> PathAttempt<'_> {
    PathAttempt::Phrase {
        path_id: "phrase",
        text,
    }
}

fn eval(
    stack: &BarrierStack,
    grants: &[Grant],
    progress: &mut UnlockProgress,
    now: i64,
    attempt: Option<PathAttempt<'_>>,
) -> BarrierStatus {
    evaluate_barrier(stack, grants, progress, now, 0, attempt, &[])
}

#[test]
fn a_wait_holds_until_its_deadline_then_asks_for_the_password() {
    let barrier = stack(vec![wait_path("wait", 10), password_path(3, 15)], 0, 0);
    let mut progress = UnlockProgress::default();

    let holding = eval(&barrier, &[], &mut progress, NOW, None);
    assert_eq!(
        holding,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: NOW + 10 * MINUTE_MS,
        },
    );

    let still = eval(&barrier, &[], &mut progress, NOW + 10 * MINUTE_MS - 1, None);
    assert_eq!(
        still,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: NOW + 10 * MINUTE_MS,
        },
    );

    let ready = eval(&barrier, &[], &mut progress, NOW + 10 * MINUTE_MS, None);
    assert_eq!(
        ready,
        BarrierStatus::NeedSecret {
            path_id: "password".to_owned(),
        },
    );
}

#[test]
fn a_later_check_keeps_the_wait_that_was_already_stamped() {
    let barrier = stack(vec![wait_path("wait", 10)], 5, 7);
    let mut progress = UnlockProgress::default();
    let grants = [grant_at(NOW)];
    let first = eval(&barrier, &grants, &mut progress, NOW, None);
    let ready = NOW + 15 * MINUTE_MS;
    assert_eq!(
        first,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: ready,
        },
    );

    let again = eval(&barrier, &[], &mut progress, NOW + MINUTE_MS, None);
    assert_eq!(
        again,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: ready,
        },
    );
}

#[test]
fn grants_in_the_window_lengthen_only_the_first_wait() {
    let barrier = stack(vec![wait_path("first", 10), wait_path("second", 4)], 5, 7);
    let grants = [
        grant_at(NOW),
        grant_at(NOW - 2 * DAY_MS),
        grant_at(NOW - 8 * DAY_MS),
    ];
    let mut progress = UnlockProgress::default();

    let first = eval(&barrier, &grants, &mut progress, NOW, None);
    assert_eq!(
        first,
        BarrierStatus::Waiting {
            path_id: "first".to_owned(),
            ready_at_unix_ms: NOW + 20 * MINUTE_MS,
        },
    );

    let second = eval(&barrier, &grants, &mut progress, NOW + 20 * MINUTE_MS, None);
    assert_eq!(
        second,
        BarrierStatus::Waiting {
            path_id: "second".to_owned(),
            ready_at_unix_ms: NOW + 24 * MINUTE_MS,
        },
    );
}

#[test]
fn a_wrong_digest_counts_toward_the_lockout_and_a_right_one_does_not_pass_during_it() {
    let barrier = stack(vec![password_path(2, 15)], 0, 0);
    let mut progress = UnlockProgress::default();

    let first = eval(&barrier, &[], &mut progress, NOW, Some(attempt(b"nope")));
    assert_eq!(
        first,
        BarrierStatus::Rejected {
            path_id: "password".to_owned(),
        },
    );

    let second = eval(&barrier, &[], &mut progress, NOW, Some(attempt(b"nope")));
    let until = NOW + 15 * MINUTE_MS;
    assert_eq!(
        second,
        BarrierStatus::LockedOut {
            path_id: "password".to_owned(),
            until_unix_ms: until,
        },
    );

    let during = eval(
        &barrier,
        &[],
        &mut progress,
        until - 1,
        Some(attempt(SECRET)),
    );
    assert_eq!(
        during,
        BarrierStatus::LockedOut {
            path_id: "password".to_owned(),
            until_unix_ms: until,
        },
    );

    let after = eval(&barrier, &[], &mut progress, until, Some(attempt(SECRET)));
    assert_eq!(after, BarrierStatus::Passed);
}

#[test]
fn failures_lengthen_the_next_wait_and_do_not_move_the_one_already_started() {
    let barrier = stack(vec![wait_path("wait", 10), password_path(2, 15)], 5, 7);
    let grants = [grant_at(NOW)];
    let mut progress = UnlockProgress::default();

    let started = eval(&barrier, &grants, &mut progress, NOW, None);
    assert_eq!(
        started,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: NOW + 15 * MINUTE_MS,
        },
    );

    let ready = NOW + 15 * MINUTE_MS;
    assert!(matches!(
        eval(
            &barrier,
            &grants,
            &mut progress,
            ready,
            Some(attempt(b"nope"))
        ),
        BarrierStatus::Rejected { .. },
    ));
    let locked = eval(
        &barrier,
        &grants,
        &mut progress,
        ready,
        Some(attempt(b"nope")),
    );
    assert_eq!(
        locked,
        BarrierStatus::LockedOut {
            path_id: "password".to_owned(),
            until_unix_ms: ready + 15 * MINUTE_MS,
        },
    );

    let unchanged = eval(&barrier, &grants, &mut progress, NOW + MINUTE_MS, None);
    assert_eq!(
        unchanged,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: NOW + 15 * MINUTE_MS,
        },
    );

    restart_wait(&mut progress);
    let next = eval(&barrier, &grants, &mut progress, ready, None);
    assert_eq!(
        next,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: ready + 25 * MINUTE_MS,
        },
    );
}

#[test]
fn an_empty_hash_does_not_match() {
    let open = stack(
        vec![UnlockPath {
            id: "password".to_owned(),
            kind: Some(unlock_path::Kind::Password(PasswordPath {
                lockout_after_failures: 3,
                lockout_minutes: 5,
                ..PasswordPath::default()
            })),
        }],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    let rejected = eval(&open, &[], &mut progress, NOW, Some(attempt(b"")));
    assert_eq!(
        rejected,
        BarrierStatus::Rejected {
            path_id: "password".to_owned(),
        },
    );
}

#[test]
fn a_phrase_with_no_attempt_needs_the_sentence() {
    let phrase = stack(vec![phrase_path()], 0, 0);
    let status = eval(&phrase, &[], &mut UnlockProgress::default(), NOW, None);
    assert_eq!(
        status,
        BarrierStatus::NeedPhrase {
            path_id: "phrase".to_owned(),
        },
    );
}

#[test]
fn a_phrase_matches_the_trimmed_sentence_and_a_miss_records_no_strike() {
    let barrier = stack(vec![phrase_path()], 0, 0);

    let mut stayed = UnlockProgress::default();
    assert_eq!(
        eval(
            &barrier,
            &[],
            &mut stayed,
            NOW,
            Some(phrase_attempt(" stay "))
        ),
        BarrierStatus::Passed,
    );

    for text in ["Stay", "st ay"] {
        let mut progress = UnlockProgress::default();
        assert_eq!(
            eval(
                &barrier,
                &[],
                &mut progress,
                NOW,
                Some(phrase_attempt(text))
            ),
            BarrierStatus::Rejected {
                path_id: "phrase".to_owned(),
            },
        );
        assert_eq!(progress.strikes(), []);
        assert_eq!(progress.password_failures(), 0);
    }

    let mut exact = UnlockProgress::default();
    assert_eq!(
        eval(&barrier, &[], &mut exact, NOW, Some(phrase_attempt("stay"))),
        BarrierStatus::Passed,
    );
}

#[test]
fn an_empty_stored_phrase_does_not_pass() {
    let barrier = stack(
        vec![UnlockPath {
            id: "phrase".to_owned(),
            kind: Some(unlock_path::Kind::Phrase(PhrasePath {
                phrase: "   ".to_owned(),
            })),
        }],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    assert_eq!(
        eval(
            &barrier,
            &[],
            &mut progress,
            NOW,
            Some(phrase_attempt("   "))
        ),
        BarrierStatus::Rejected {
            path_id: "phrase".to_owned(),
        },
    );
    assert_eq!(progress.strikes(), []);
}

#[test]
fn a_phrase_match_then_asks_for_the_password() {
    let barrier = stack(vec![phrase_path(), password_path(3, 15)], 0, 0);
    let mut progress = UnlockProgress::default();
    assert_eq!(
        eval(
            &barrier,
            &[],
            &mut progress,
            NOW,
            Some(phrase_attempt("stay"))
        ),
        BarrierStatus::NeedSecret {
            path_id: "password".to_owned(),
        },
    );
}

const RANDOM_LINE: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

fn random_text(length: i32) -> UnlockPath {
    UnlockPath {
        id: "typed-text".to_owned(),
        kind: Some(unlock_path::Kind::TypedText(TypedTextPath {
            length,
            random: true,
            custom: String::new(),
        })),
    }
}

fn text_attempt<'a>(expected: &'a str, typed: &'a str) -> PathAttempt<'a> {
    PathAttempt::Text {
        path_id: "typed-text",
        expected,
        typed,
    }
}

#[test]
fn a_missing_random_line_asks_for_that_length() {
    let barrier = stack(vec![random_text(64)], 0, 0);
    assert_eq!(
        eval(&barrier, &[], &mut UnlockProgress::default(), NOW, None),
        BarrierStatus::NeedText {
            path_id: "typed-text".to_owned(),
            length: 64,
        },
    );
}

#[test]
fn a_wrong_random_line_is_rejected_and_does_not_count_a_passphrase_miss() {
    let barrier = stack(vec![random_text(64)], 0, 0);
    let mut progress = UnlockProgress::default();
    let wrong = eval(
        &barrier,
        &[],
        &mut progress,
        NOW,
        Some(text_attempt(
            RANDOM_LINE,
            "ABCDEFGHJKLMNPQRSTUVWXYZ23456789ABCDEFGHJKLMNPQRSTUVWXYZ23456780",
        )),
    );
    assert_eq!(
        wrong,
        BarrierStatus::Rejected {
            path_id: "typed-text".to_owned(),
        },
    );
    assert_eq!(progress.password_failures(), 0);
    assert_eq!(progress.strikes(), []);
}

#[test]
fn the_exact_random_line_passes_and_a_lowercase_letter_does_not() {
    let barrier = stack(vec![random_text(64)], 0, 0);
    let passed = eval(
        &barrier,
        &[],
        &mut UnlockProgress::default(),
        NOW,
        Some(text_attempt(RANDOM_LINE, RANDOM_LINE)),
    );
    assert_eq!(passed, BarrierStatus::Passed);
    let lower = RANDOM_LINE.to_ascii_lowercase();
    let rejected = eval(
        &barrier,
        &[],
        &mut UnlockProgress::default(),
        NOW,
        Some(text_attempt(RANDOM_LINE, &lower)),
    );
    assert_eq!(
        rejected,
        BarrierStatus::Rejected {
            path_id: "typed-text".to_owned(),
        },
    );
}

#[test]
fn a_short_stored_line_does_not_pass() {
    let barrier = stack(vec![random_text(64)], 0, 0);
    let status = eval(
        &barrier,
        &[],
        &mut UnlockProgress::default(),
        NOW,
        Some(text_attempt("ABCDEFGH", "ABCDEFGH")),
    );
    assert_eq!(
        status,
        BarrierStatus::Unresolved {
            path_id: "typed-text".to_owned(),
        },
    );
}

#[test]
fn a_night_custom_line_stays_unresolved() {
    let barrier = stack(
        vec![UnlockPath {
            id: "typed-text".to_owned(),
            kind: Some(unlock_path::Kind::TypedText(TypedTextPath {
                length: 32,
                random: false,
                custom: "I still want this open.".to_owned(),
            })),
        }],
        0,
        0,
    );
    let status = eval(
        &barrier,
        &[],
        &mut UnlockProgress::default(),
        NOW,
        Some(text_attempt(
            "I still want this open.",
            "I still want this open.",
        )),
    );
    assert_eq!(
        status,
        BarrierStatus::Unresolved {
            path_id: "typed-text".to_owned(),
        },
    );
}

#[test]
fn a_password_attempt_stops_on_the_random_line() {
    let barrier = stack(vec![password_path(3, 15), random_text(64)], 0, 0);
    let mut progress = UnlockProgress::default();
    let status = eval(&barrier, &[], &mut progress, NOW, Some(attempt(SECRET)));
    assert_eq!(
        status,
        BarrierStatus::NeedText {
            path_id: "typed-text".to_owned(),
            length: 64,
        },
    );
    assert_eq!(progress.password_failures(), 0);
}

#[test]
fn a_zero_failure_threshold_does_not_start_a_timed_lockout() {
    let barrier = stack(vec![password_path(0, 15)], 0, 0);
    let mut progress = UnlockProgress::default();
    let rejected = eval(&barrier, &[], &mut progress, NOW, Some(attempt(b"nope")));
    assert_eq!(
        rejected,
        BarrierStatus::Rejected {
            path_id: "password".to_owned(),
        },
    );
}

#[test]
fn an_empty_stack_passes() {
    let barrier = stack(vec![], 5, 7);
    let status = eval(
        &barrier,
        &[grant_at(NOW)],
        &mut UnlockProgress::default(),
        NOW,
        None,
    );
    assert_eq!(status, BarrierStatus::Passed);
}

#[test]
fn a_matching_trusted_digest_passes_and_a_missing_one_asks() {
    let barrier = stack(vec![trusted_path(SECRET)], 0, 0);
    let mut progress = UnlockProgress::default();
    let waiting = eval(&barrier, &[], &mut progress, NOW, None);
    assert_eq!(
        waiting,
        BarrierStatus::NeedSecret {
            path_id: "trusted-person".to_owned(),
        },
    );
    let passed = eval(
        &barrier,
        &[],
        &mut progress,
        NOW,
        Some(trusted_attempt(SECRET)),
    );
    assert_eq!(passed, BarrierStatus::Passed);
    assert_eq!(progress.password_failures(), 0);
}

#[test]
fn a_wrong_trusted_digest_is_rejected_and_does_not_count_as_a_password_failure() {
    let barrier = stack(vec![trusted_path(SECRET)], 5, 7);
    let mut progress = UnlockProgress::default();
    let rejected = eval(
        &barrier,
        &[],
        &mut progress,
        NOW,
        Some(trusted_attempt(b"nope")),
    );
    assert_eq!(
        rejected,
        BarrierStatus::Rejected {
            path_id: "trusted-person".to_owned(),
        },
    );
    assert_eq!(progress.password_failures(), 0);
    assert_eq!(progress.strikes(), []);

    let waiting = stack(vec![wait_path("wait", 10)], 5, 7);
    let held = eval(&waiting, &[], &mut progress, NOW, None);
    assert_eq!(
        held,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: NOW + 10 * MINUTE_MS,
        },
    );
}

#[test]
fn an_empty_trusted_hash_does_not_match() {
    let barrier = stack(vec![trusted_path(b"")], 0, 0);
    let mut progress = UnlockProgress::default();
    let rejected = eval(
        &barrier,
        &[],
        &mut progress,
        NOW,
        Some(trusted_attempt(SECRET)),
    );
    assert_eq!(
        rejected,
        BarrierStatus::Rejected {
            path_id: "trusted-person".to_owned(),
        },
    );
    assert_eq!(progress.password_failures(), 0);
}

#[test]
fn a_wait_then_a_trusted_person_still_waits_first() {
    let barrier = stack(vec![wait_path("wait", 10), trusted_path(SECRET)], 0, 0);
    let mut progress = UnlockProgress::default();
    let holding = eval(
        &barrier,
        &[],
        &mut progress,
        NOW,
        Some(trusted_attempt(SECRET)),
    );
    assert_eq!(
        holding,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: NOW + 10 * MINUTE_MS,
        },
    );
    let ready = eval(&barrier, &[], &mut progress, NOW + 10 * MINUTE_MS, None);
    assert_eq!(
        ready,
        BarrierStatus::NeedSecret {
            path_id: "trusted-person".to_owned(),
        },
    );
    let passed = eval(
        &barrier,
        &[],
        &mut progress,
        NOW + 10 * MINUTE_MS,
        Some(trusted_attempt(SECRET)),
    );
    assert_eq!(passed, BarrierStatus::Passed);
}

#[test]
fn a_buddy_path_does_not_pass_the_stack() {
    let barrier = stack(vec![buddy_path()], 0, 0);
    let waiting = eval(&barrier, &[], &mut UnlockProgress::default(), NOW, None);
    assert_eq!(
        waiting,
        BarrierStatus::NeedBuddy {
            path_id: "buddy".to_owned(),
        },
    );
}

fn buddy_approval<'a>(
    path_id: &'a str,
    partnership_id: &'a str,
    start: i64,
    end: i64,
) -> BuddyApproval<'a> {
    BuddyApproval {
        path_id,
        partnership_id,
        starts_at_unix_ms: start,
        ends_at_unix_ms: end,
    }
}

fn eval_buddy(barrier: &BarrierStack, approvals: &[BuddyApproval<'_>], now: i64) -> BarrierStatus {
    evaluate_barrier(
        barrier,
        &[],
        &mut UnlockProgress::default(),
        now,
        0,
        None,
        approvals,
    )
}

#[test]
fn distinct_approvals_pass_a_buddy_path_inside_the_half_open_window() {
    let barrier = stack(vec![buddy_path()], 0, 0);
    let open = buddy_approval("buddy", "alpha", NOW, NOW + MINUTE_MS);
    let passed = eval_buddy(&barrier, &[open], NOW);
    assert_eq!(passed, BarrierStatus::Passed);
    let at_end = eval_buddy(&barrier, &[open], NOW + MINUTE_MS);
    assert_eq!(
        at_end,
        BarrierStatus::NeedBuddy {
            path_id: "buddy".to_owned(),
        },
    );
    let other_path = buddy_approval("other", "alpha", NOW, NOW + MINUTE_MS);
    assert!(matches!(
        eval_buddy(&barrier, &[other_path], NOW),
        BarrierStatus::NeedBuddy { .. }
    ));
}

#[test]
fn min_approvals_of_zero_still_requires_one_distinct_partner() {
    let barrier = stack(
        vec![UnlockPath {
            id: "buddy".to_owned(),
            kind: Some(unlock_path::Kind::Buddy(BuddyPath {
                min_approvals: 0,
                partnership_ids: vec!["alpha".to_owned(), "beta".to_owned()],
            })),
        }],
        0,
        0,
    );
    assert!(matches!(
        eval_buddy(&barrier, &[], NOW),
        BarrierStatus::NeedBuddy { .. }
    ));
    let once = buddy_approval("buddy", "alpha", NOW, NOW + MINUTE_MS);
    assert_eq!(eval_buddy(&barrier, &[once], NOW), BarrierStatus::Passed);
    let again = buddy_approval("buddy", "alpha", NOW, NOW + MINUTE_MS);
    let needs_two = stack(
        vec![UnlockPath {
            id: "buddy".to_owned(),
            kind: Some(unlock_path::Kind::Buddy(BuddyPath {
                min_approvals: 2,
                ..BuddyPath::default()
            })),
        }],
        0,
        0,
    );
    assert!(matches!(
        eval_buddy(&needs_two, &[once, again], NOW),
        BarrierStatus::NeedBuddy { .. }
    ));
    let beta = buddy_approval("buddy", "beta", NOW, NOW + MINUTE_MS);
    assert_eq!(
        eval_buddy(&needs_two, &[once, beta], NOW),
        BarrierStatus::Passed
    );
    let outsider = buddy_approval("buddy", "gamma", NOW, NOW + MINUTE_MS);
    assert!(matches!(
        eval_buddy(&barrier, &[outsider], NOW),
        BarrierStatus::NeedBuddy { .. }
    ));
}

const MONDAY: i64 = 1_704_067_200_000;

fn local_at(day: i64, minute: i64) -> i64 {
    MONDAY + (day * 24 * 60 + minute) * MINUTE_MS
}

fn weekly(days: Vec<i32>, start: i32, end: i32) -> WeeklyWindow {
    WeeklyWindow {
        days,
        start_minute: start,
        end_minute: end,
        all_day: false,
    }
}

fn wrapped(
    id: &str,
    windows: Vec<WeeklyWindow>,
    method: Option<window_path::Method>,
) -> UnlockPath {
    UnlockPath {
        id: id.to_owned(),
        kind: Some(unlock_path::Kind::Window(WindowPath { windows, method })),
    }
}

fn password_method(after: i32, minutes: i32) -> window_path::Method {
    window_path::Method::Password(PasswordPath {
        hash: SECRET.to_vec(),
        lockout_after_failures: after,
        lockout_minutes: minutes,
        ..PasswordPath::default()
    })
}

fn monday() -> i32 {
    DayOfWeek::Monday.into()
}

fn night() -> WeeklyWindow {
    weekly(vec![monday()], 23 * 60, 7 * 60)
}

fn eval_in(
    barrier: &BarrierStack,
    progress: &mut UnlockProgress,
    now: i64,
    offset: i32,
    attempt: Option<PathAttempt<'_>>,
) -> BarrierStatus {
    evaluate_barrier(barrier, &[], progress, now, offset, attempt, &[])
}

#[test]
fn a_password_inside_an_overnight_window_still_checks_the_digest() {
    let barrier = stack(
        vec![wrapped(
            "password",
            vec![night()],
            Some(password_method(2, 15)),
        )],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    let asking = eval_in(&barrier, &mut progress, local_at(0, 23 * 60 + 30), 0, None);
    assert_eq!(
        asking,
        BarrierStatus::NeedSecret {
            path_id: "password".to_owned(),
        },
    );
    let opened = eval_in(
        &barrier,
        &mut progress,
        local_at(0, 23 * 60 + 30),
        0,
        Some(attempt(SECRET)),
    );
    assert_eq!(opened, BarrierStatus::Passed);

    let mut misses = UnlockProgress::default();
    let rejected = eval_in(
        &barrier,
        &mut misses,
        local_at(0, 23 * 60 + 30),
        0,
        Some(attempt(b"nope")),
    );
    assert_eq!(
        rejected,
        BarrierStatus::Rejected {
            path_id: "password".to_owned(),
        },
    );
    assert_eq!(misses.password_failures(), 1);
    let locked = eval_in(
        &barrier,
        &mut misses,
        local_at(1, 6 * 60),
        0,
        Some(attempt(b"nope")),
    );
    assert!(matches!(locked, BarrierStatus::LockedOut { .. }));
}

#[test]
fn tuesday_morning_is_still_inside_the_monday_overnight_window() {
    let barrier = stack(
        vec![wrapped(
            "password",
            vec![night()],
            Some(password_method(3, 15)),
        )],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    assert!(matches!(
        eval_in(&barrier, &mut progress, local_at(1, 6 * 60), 0, None),
        BarrierStatus::NeedSecret { .. },
    ));
    assert!(matches!(
        eval_in(&barrier, &mut progress, local_at(1, 23 * 60 + 30), 0, None),
        BarrierStatus::Unavailable { .. },
    ));
}

#[test]
fn the_offset_moves_the_same_window_across_monday_evening() {
    let barrier = stack(
        vec![wrapped(
            "password",
            vec![night()],
            Some(password_method(3, 15)),
        )],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    // Tuesday 01:00 UTC is Monday 20:00 where the offset is -300.
    let early = eval_in(&barrier, &mut progress, local_at(1, 60), -300, None);
    assert!(matches!(early, BarrierStatus::Unavailable { .. }));
    // Tuesday 04:30 UTC is Monday 23:30 at that offset.
    let late = eval_in(
        &barrier,
        &mut progress,
        local_at(1, 4 * 60 + 30),
        -300,
        None,
    );
    assert!(matches!(late, BarrierStatus::NeedSecret { .. }));
}

#[test]
fn the_start_minute_is_inside_and_the_end_minute_is_outside() {
    let barrier = stack(
        vec![wrapped(
            "password",
            vec![night()],
            Some(password_method(3, 15)),
        )],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    assert!(matches!(
        eval_in(&barrier, &mut progress, local_at(0, 23 * 60), 0, None),
        BarrierStatus::NeedSecret { .. },
    ));
    assert!(matches!(
        eval_in(&barrier, &mut progress, local_at(1, 7 * 60), 0, None),
        BarrierStatus::Unavailable { .. },
    ));
}

#[test]
fn an_empty_window_list_is_unavailable_and_does_not_count_the_digest() {
    let barrier = stack(
        vec![wrapped("password", vec![], Some(password_method(3, 15)))],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    let closed = eval_in(
        &barrier,
        &mut progress,
        local_at(0, 23 * 60 + 30),
        0,
        Some(attempt(SECRET)),
    );
    assert_eq!(
        closed,
        BarrierStatus::Unavailable {
            path_id: "password".to_owned(),
            next_open_unix_ms: 0,
        },
    );
    assert_eq!(progress.password_failures(), 0);
}

#[test]
fn a_window_with_no_method_never_passes() {
    let barrier = stack(vec![wrapped("window", vec![night()], None)], 0, 0);
    let mut progress = UnlockProgress::default();
    let first = eval_in(
        &barrier,
        &mut progress,
        local_at(0, 23 * 60 + 30),
        0,
        Some(attempt(SECRET)),
    );
    assert_eq!(
        first,
        BarrierStatus::Unresolved {
            path_id: "window".to_owned(),
        },
    );
    let again = eval_in(&barrier, &mut progress, local_at(0, 23 * 60 + 30), 0, None);
    assert!(matches!(again, BarrierStatus::Unresolved { .. }));
}

#[test]
fn a_closed_window_in_front_of_a_wait_does_not_stamp_it() {
    let barrier = stack(
        vec![
            wrapped(
                "password",
                vec![weekly(vec![monday()], 9 * 60, 17 * 60)],
                Some(password_method(3, 15)),
            ),
            wait_path("wait", 10),
        ],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    let closed = eval_in(&barrier, &mut progress, local_at(0, 8 * 60), 0, None);
    assert!(matches!(closed, BarrierStatus::Unavailable { .. }));
    let open = local_at(0, 9 * 60);
    let waiting = eval_in(&barrier, &mut progress, open, 0, Some(attempt(SECRET)));
    assert_eq!(
        waiting,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: open + 10 * MINUTE_MS,
        },
    );
}

#[test]
fn a_wait_stamped_inside_the_window_is_kept_while_the_window_is_closed() {
    let barrier = stack(
        vec![wrapped(
            "wait",
            vec![weekly(vec![monday()], 9 * 60, 17 * 60)],
            Some(window_path::Method::Wait(WaitPath { minutes: 10 })),
        )],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    let started = local_at(0, 10 * 60);
    let holding = eval_in(&barrier, &mut progress, started, 0, None);
    assert_eq!(
        holding,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: started + 10 * MINUTE_MS,
        },
    );
    let closed = eval_in(&barrier, &mut progress, local_at(0, 18 * 60), 0, None);
    assert!(matches!(closed, BarrierStatus::Unavailable { .. }));
    let later = eval_in(&barrier, &mut progress, local_at(7, 10 * 60), 0, None);
    assert_eq!(later, BarrierStatus::Passed);
}

#[test]
fn either_of_two_windows_being_open_is_enough() {
    let barrier = stack(
        vec![wrapped(
            "password",
            vec![
                weekly(vec![monday()], 9 * 60, 12 * 60),
                weekly(vec![monday()], 18 * 60, 21 * 60),
            ],
            Some(password_method(3, 15)),
        )],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    assert!(matches!(
        eval_in(&barrier, &mut progress, local_at(0, 10 * 60), 0, None),
        BarrierStatus::NeedSecret { .. },
    ));
    assert!(matches!(
        eval_in(&barrier, &mut progress, local_at(0, 19 * 60), 0, None),
        BarrierStatus::NeedSecret { .. },
    ));
    assert!(matches!(
        eval_in(&barrier, &mut progress, local_at(0, 15 * 60), 0, None),
        BarrierStatus::Unavailable { .. },
    ));
}

#[test]
fn next_open_is_the_next_monday_morning_or_zero_when_nothing_matches() {
    let office = stack(
        vec![wrapped(
            "password",
            vec![weekly(vec![monday()], 9 * 60, 17 * 60)],
            Some(password_method(3, 15)),
        )],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    let closed = eval_in(&office, &mut progress, local_at(0, 17 * 60), 0, None);
    assert_eq!(
        closed,
        BarrierStatus::Unavailable {
            path_id: "password".to_owned(),
            next_open_unix_ms: local_at(7, 9 * 60),
        },
    );

    let never = stack(
        vec![wrapped(
            "password",
            vec![weekly(vec![0], 9 * 60, 17 * 60)],
            Some(password_method(3, 15)),
        )],
        0,
        0,
    );
    let missed = eval_in(&never, &mut progress, local_at(0, 12 * 60), 0, None);
    assert_eq!(
        missed,
        BarrierStatus::Unavailable {
            path_id: "password".to_owned(),
            next_open_unix_ms: 0,
        },
    );
}

#[test]
fn a_phrase_window_follows_the_same_inside_and_outside_rules() {
    let barrier = stack(
        vec![wrapped(
            "phrase",
            vec![night()],
            Some(window_path::Method::Phrase(PhrasePath {
                phrase: "stay".to_owned(),
            })),
        )],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    let asking = eval_in(&barrier, &mut progress, local_at(0, 23 * 60 + 30), 0, None);
    assert_eq!(
        asking,
        BarrierStatus::NeedPhrase {
            path_id: "phrase".to_owned(),
        },
    );
    let opened = eval_in(
        &barrier,
        &mut progress,
        local_at(0, 23 * 60 + 30),
        0,
        Some(phrase_attempt(" stay ")),
    );
    assert_eq!(opened, BarrierStatus::Passed);
    let closed = eval_in(
        &barrier,
        &mut UnlockProgress::default(),
        local_at(1, 23 * 60 + 30),
        0,
        Some(phrase_attempt("stay")),
    );
    assert!(matches!(closed, BarrierStatus::Unavailable { .. }));
}

#[test]
fn a_trusted_person_inside_a_window_does_not_count_a_password_miss() {
    let barrier = stack(
        vec![wrapped(
            "trusted-person",
            vec![night()],
            Some(window_path::Method::TrustedPerson(TrustedPersonPath {
                hash: SECRET.to_vec(),
                ..TrustedPersonPath::default()
            })),
        )],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    let rejected = eval_in(
        &barrier,
        &mut progress,
        local_at(0, 23 * 60 + 30),
        0,
        Some(trusted_attempt(b"nope")),
    );
    assert_eq!(
        rejected,
        BarrierStatus::Rejected {
            path_id: "trusted-person".to_owned(),
        },
    );
    assert_eq!(progress.password_failures(), 0);
    let closed = eval_in(
        &barrier,
        &mut progress,
        local_at(1, 23 * 60 + 30),
        0,
        Some(trusted_attempt(SECRET)),
    );
    assert!(matches!(closed, BarrierStatus::Unavailable { .. }));
    assert_eq!(progress.password_failures(), 0);
}

fn nfc_path(hash: &[u8]) -> UnlockPath {
    UnlockPath {
        id: "nfc".to_owned(),
        kind: Some(unlock_path::Kind::NfcKey(NfcKeyPath {
            tag_hash: hash.to_vec(),
        })),
    }
}

fn nfc_attempt(digest: &[u8]) -> PathAttempt<'_> {
    PathAttempt::Secret(SecretAttempt {
        path_id: "nfc",
        digest,
    })
}

#[test]
fn a_matching_nfc_digest_passes_and_a_miss_does_not_strike() {
    let hash = [9u8; 32];
    let barrier = stack(vec![nfc_path(&hash)], 0, 0);
    let mut progress = UnlockProgress::default();

    let waiting = eval(&barrier, &[], &mut progress, NOW, None);
    assert_eq!(
        waiting,
        BarrierStatus::NeedSecret {
            path_id: "nfc".to_owned(),
        },
    );
    assert_eq!(progress.password_failures(), 0);

    let wrong = eval(
        &barrier,
        &[],
        &mut progress,
        NOW,
        Some(nfc_attempt(&[1u8; 32])),
    );
    assert_eq!(
        wrong,
        BarrierStatus::Rejected {
            path_id: "nfc".to_owned(),
        },
    );
    assert_eq!(progress.strikes(), []);
    assert_eq!(progress.password_failures(), 0);

    let empty = stack(vec![nfc_path(&[])], 0, 0);
    let rejected = eval(
        &empty,
        &[],
        &mut UnlockProgress::default(),
        NOW,
        Some(nfc_attempt(&hash)),
    );
    assert_eq!(
        rejected,
        BarrierStatus::Rejected {
            path_id: "nfc".to_owned(),
        },
    );

    let passed = eval(&barrier, &[], &mut progress, NOW, Some(nfc_attempt(&hash)));
    assert_eq!(passed, BarrierStatus::Passed);
    assert_eq!(progress.password_failures(), 0);
    assert_eq!(progress.strikes(), []);
}

fn route(id: &str, steps: Vec<UnlockPath>) -> UnlockRoute {
    UnlockRoute {
        id: id.to_owned(),
        steps,
    }
}

fn routes(items: Vec<UnlockRoute>, escalation_minutes: i32, window_days: i32) -> BarrierStack {
    BarrierStack {
        routes: items,
        escalation_minutes,
        escalation_window_days: window_days,
        ..BarrierStack::default()
    }
}

#[test]
fn a_wait_only_route_stamps_immediately_and_holds_until_the_deadline() {
    let barrier = routes(vec![route("wait", vec![wait_path("wait", 15)])], 0, 0);
    let mut progress = UnlockProgress::default();
    let holding = eval(&barrier, &[], &mut progress, NOW, None);
    let ready = NOW + 15 * MINUTE_MS;
    assert_eq!(
        holding,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: ready,
        },
    );
    let early = eval(&barrier, &[], &mut progress, ready - 1, None);
    assert_eq!(
        early,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: ready,
        },
    );
    assert_eq!(
        eval(&barrier, &[], &mut progress, ready, None),
        BarrierStatus::Passed
    );
}

#[test]
fn a_password_before_a_route_wait_does_not_stamp_until_the_digest_matches() {
    let barrier = routes(
        vec![route(
            "path",
            vec![password_path(3, 15), wait_path("wait", 15)],
        )],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    let blocked = eval(&barrier, &[], &mut progress, NOW, None);
    assert_eq!(
        blocked,
        BarrierStatus::NeedSecret {
            path_id: "password".to_owned(),
        },
    );
    let later = NOW + 5 * MINUTE_MS;
    let started = eval(&barrier, &[], &mut progress, later, Some(attempt(SECRET)));
    assert_eq!(
        started,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: later + 15 * MINUTE_MS,
        },
    );
}

#[test]
fn a_phrase_before_a_route_wait_does_not_stamp_until_the_sentence_matches() {
    let barrier = routes(
        vec![route("path", vec![phrase_path(), wait_path("wait", 15)])],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    let blocked = eval(&barrier, &[], &mut progress, NOW, None);
    assert_eq!(
        blocked,
        BarrierStatus::NeedPhrase {
            path_id: "phrase".to_owned(),
        },
    );
    let later = NOW + 5 * MINUTE_MS;
    let started = eval(
        &barrier,
        &[],
        &mut progress,
        later,
        Some(phrase_attempt("stay")),
    );
    assert_eq!(
        started,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: later + 15 * MINUTE_MS,
        },
    );
}

#[test]
fn a_closed_window_stops_the_route_before_the_wait() {
    let barrier = routes(
        vec![route(
            "path",
            vec![
                wrapped("window", vec![night()], Some(password_method(3, 15))),
                wait_path("wait", 15),
            ],
        )],
        0,
        0,
    );
    let status = eval_in(
        &barrier,
        &mut UnlockProgress::default(),
        local_at(1, 12 * 60),
        0,
        Some(attempt(SECRET)),
    );
    assert!(matches!(
        status,
        BarrierStatus::Unavailable { path_id, .. } if path_id == "window"
    ));
}

#[test]
fn an_unresolved_window_blocks_the_wait_behind_it() {
    let barrier = routes(
        vec![route(
            "path",
            vec![
                wrapped("window", vec![night()], None),
                wait_path("wait", 15),
            ],
        )],
        0,
        0,
    );
    let status = eval(&barrier, &[], &mut UnlockProgress::default(), NOW, None);
    assert_eq!(
        status,
        BarrierStatus::Unresolved {
            path_id: "window".to_owned(),
        },
    );
}

#[test]
fn a_wait_on_another_route_does_not_lengthen_this_one() {
    let barrier = routes(
        vec![
            route("a", vec![wait_path("a-wait", 10), wait_path("a-later", 4)]),
            route("b", vec![wait_path("b-wait", 50)]),
        ],
        5,
        7,
    );
    let mut progress = UnlockProgress::default();
    progress.choose_route("a");
    let first = eval(&barrier, &[grant_at(NOW)], &mut progress, NOW, None);
    assert_eq!(
        first,
        BarrierStatus::Waiting {
            path_id: "a-wait".to_owned(),
            ready_at_unix_ms: NOW + 15 * MINUTE_MS,
        },
    );
    let second = eval(
        &barrier,
        &[grant_at(NOW)],
        &mut progress,
        NOW + 15 * MINUTE_MS,
        None,
    );
    assert_eq!(
        second,
        BarrierStatus::Waiting {
            path_id: "a-later".to_owned(),
            ready_at_unix_ms: NOW + 19 * MINUTE_MS,
        },
    );
}

#[test]
fn a_route_ignores_legacy_paths() {
    let mut barrier = routes(vec![route("wait", vec![wait_path("wait", 15)])], 0, 0);
    barrier.paths = vec![password_path(3, 15)];
    let status = eval(&barrier, &[], &mut UnlockProgress::default(), NOW, None);
    assert_eq!(
        status,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: NOW + 15 * MINUTE_MS,
        },
    );
}

fn qr_path(hash: &[u8]) -> UnlockPath {
    UnlockPath {
        id: "qr".to_owned(),
        kind: Some(unlock_path::Kind::QrKey(QrKeyPath {
            key_hash: hash.to_vec(),
        })),
    }
}

fn qr_attempt(digest: &[u8]) -> PathAttempt<'_> {
    PathAttempt::Secret(SecretAttempt {
        path_id: "qr",
        digest,
    })
}

#[test]
fn a_matching_qr_digest_passes() {
    let hash = [4u8; 32];
    let barrier = stack(vec![qr_path(&hash)], 0, 0);
    let status = eval(
        &barrier,
        &[],
        &mut UnlockProgress::default(),
        NOW,
        Some(qr_attempt(&hash)),
    );
    assert_eq!(status, BarrierStatus::Passed);
}

#[test]
fn a_missing_qr_attempt_needs_the_secret() {
    let barrier = stack(vec![qr_path(&[4u8; 32])], 0, 0);
    let status = eval(&barrier, &[], &mut UnlockProgress::default(), NOW, None);
    assert_eq!(
        status,
        BarrierStatus::NeedSecret {
            path_id: "qr".to_owned(),
        },
    );
}

#[test]
fn a_qr_mismatch_is_rejected_and_password_strikes_stay() {
    let hash = [4u8; 32];
    let barrier = stack(vec![qr_path(&hash)], 5, 7);
    let mut progress = UnlockProgress::default();
    let status = eval(
        &barrier,
        &[],
        &mut progress,
        NOW,
        Some(qr_attempt(&[9u8; 32])),
    );
    assert_eq!(
        status,
        BarrierStatus::Rejected {
            path_id: "qr".to_owned(),
        },
    );
    assert_eq!(progress.strikes(), []);
    assert_eq!(progress.password_failures(), 0);

    let short = eval(
        &barrier,
        &[],
        &mut progress,
        NOW,
        Some(qr_attempt(&[1u8; 16])),
    );
    assert_eq!(
        short,
        BarrierStatus::Rejected {
            path_id: "qr".to_owned(),
        },
    );
    assert_eq!(progress.password_failures(), 0);
    assert_eq!(progress.strikes(), []);
}

#[test]
fn an_empty_qr_hash_is_rejected() {
    let barrier = stack(vec![qr_path(&[])], 0, 0);
    let mut progress = UnlockProgress::default();
    let status = eval(
        &barrier,
        &[],
        &mut progress,
        NOW,
        Some(qr_attempt(&[4u8; 32])),
    );
    assert_eq!(
        status,
        BarrierStatus::Rejected {
            path_id: "qr".to_owned(),
        },
    );
    assert_eq!(progress.strikes(), []);
    assert_eq!(progress.password_failures(), 0);
}

#[test]
fn an_nfc_path_does_not_pass_on_a_qr_digest() {
    let barrier = stack(
        vec![UnlockPath {
            id: "nfc".to_owned(),
            kind: Some(unlock_path::Kind::NfcKey(NfcKeyPath {
                tag_hash: vec![9u8; 32],
            })),
        }],
        0,
        0,
    );
    let status = eval(
        &barrier,
        &[],
        &mut UnlockProgress::default(),
        NOW,
        Some(qr_attempt(&[4u8; 32])),
    );
    assert_eq!(
        status,
        BarrierStatus::NeedSecret {
            path_id: "nfc".to_owned(),
        },
    );
    let mut progress = UnlockProgress::default();
    let named = eval(
        &barrier,
        &[],
        &mut progress,
        NOW,
        Some(PathAttempt::Secret(SecretAttempt {
            path_id: "nfc",
            digest: &[4u8; 32],
        })),
    );
    assert_eq!(
        named,
        BarrierStatus::Rejected {
            path_id: "nfc".to_owned(),
        },
    );
    assert_eq!(progress.strikes(), []);
    assert_eq!(progress.password_failures(), 0);
}

#[test]
fn a_qr_only_route_beside_another_route_passes() {
    let hash = [4u8; 32];
    let barrier = routes(
        vec![
            route("words", vec![phrase_path()]),
            route("qr", vec![qr_path(&hash)]),
        ],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    progress.choose_route("qr");
    let status = eval(&barrier, &[], &mut progress, NOW, Some(qr_attempt(&hash)));
    assert_eq!(status, BarrierStatus::Passed);
    assert_eq!(progress.password_failures(), 0);
    assert_eq!(progress.strikes(), []);
}

#[test]
fn a_wrong_qr_on_a_route_does_not_pass_or_strike() {
    let hash = [4u8; 32];
    let barrier = routes(
        vec![
            route("qr", vec![qr_path(&hash)]),
            route("words", vec![phrase_path()]),
        ],
        5,
        7,
    );
    let mut progress = UnlockProgress::default();
    progress.choose_route("qr");
    let status = eval(
        &barrier,
        &[],
        &mut progress,
        NOW,
        Some(qr_attempt(&[9u8; 32])),
    );
    assert_ne!(status, BarrierStatus::Passed);
    assert_eq!(progress.password_failures(), 0);
    assert_eq!(progress.strikes(), []);
}

#[test]
fn a_route_that_mixes_qr_with_another_step_is_refused() {
    let hash = [4u8; 32];
    let barrier = routes(
        vec![route("mixed", vec![qr_path(&hash), phrase_path()])],
        5,
        7,
    );
    let mut progress = UnlockProgress::default();
    let status = eval(&barrier, &[], &mut progress, NOW, Some(qr_attempt(&hash)));
    assert_eq!(
        status,
        BarrierStatus::Unresolved {
            path_id: "qr".to_owned(),
        },
    );
    assert_eq!(progress.password_failures(), 0);
    assert_eq!(progress.strikes(), []);
}

#[test]
fn two_routes_with_no_choice_ask_and_do_not_stamp_a_wait() {
    let barrier = routes(
        vec![
            route("way-1", vec![wait_path("way-1-wait", 15)]),
            route("way-2", vec![password_path(3, 15)]),
        ],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    let status = eval(&barrier, &[], &mut progress, NOW, None);
    assert_eq!(
        status,
        BarrierStatus::Choose {
            route_ids: vec!["way-1".to_owned(), "way-2".to_owned()],
        },
    );
    progress.choose_route("way-1");
    let later = NOW + 5 * MINUTE_MS;
    let holding = eval(&barrier, &[], &mut progress, later, None);
    assert_eq!(
        holding,
        BarrierStatus::Waiting {
            path_id: "way-1-wait".to_owned(),
            ready_at_unix_ms: later + 15 * MINUTE_MS,
        },
    );
}

#[test]
fn the_chosen_password_route_passes_without_the_other_wait() {
    let barrier = routes(
        vec![
            route("way-1", vec![wait_path("way-1-wait", 15)]),
            route(
                "way-2",
                vec![UnlockPath {
                    id: "way-2.passphrase".to_owned(),
                    kind: Some(unlock_path::Kind::Password(PasswordPath {
                        hash: SECRET.to_vec(),
                        lockout_after_failures: 3,
                        lockout_minutes: 15,
                        ..PasswordPath::default()
                    })),
                }],
            ),
        ],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    progress.choose_route("way-2");
    let status = eval(
        &barrier,
        &[],
        &mut progress,
        NOW,
        Some(PathAttempt::Secret(SecretAttempt {
            path_id: "way-2.passphrase",
            digest: SECRET,
        })),
    );
    assert_eq!(status, BarrierStatus::Passed);
}

#[test]
fn a_chosen_wait_then_password_still_waits() {
    let barrier = routes(
        vec![route(
            "way-1",
            vec![wait_path("wait", 15), password_path(3, 15)],
        )],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    progress.choose_route("way-1");
    let holding = eval(&barrier, &[], &mut progress, NOW, None);
    assert_eq!(
        holding,
        BarrierStatus::Waiting {
            path_id: "wait".to_owned(),
            ready_at_unix_ms: NOW + 15 * MINUTE_MS,
        },
    );
    let asking = eval(&barrier, &[], &mut progress, NOW + 15 * MINUTE_MS, None);
    assert_eq!(
        asking,
        BarrierStatus::NeedSecret {
            path_id: "password".to_owned(),
        },
    );
}

#[test]
fn an_unresolved_step_does_not_fall_through_to_the_other_route() {
    let barrier = routes(
        vec![
            route(
                "way-1",
                vec![UnlockPath {
                    id: "signal".to_owned(),
                    kind: Some(unlock_path::Kind::Signal(
                        lockin_proto::commitment::v1::SignalPath::default(),
                    )),
                }],
            ),
            route("way-2", vec![password_path(3, 15)]),
        ],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    progress.choose_route("way-1");
    let status = eval(&barrier, &[], &mut progress, NOW, Some(attempt(SECRET)));
    assert_eq!(
        status,
        BarrierStatus::Unresolved {
            path_id: "signal".to_owned(),
        },
    );
}

#[test]
fn a_failing_phrase_on_the_chosen_route_does_not_fall_through() {
    let barrier = routes(
        vec![
            route("way-1", vec![phrase_path()]),
            route("way-2", vec![password_path(3, 15)]),
        ],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    progress.choose_route("way-1");
    let status = eval(
        &barrier,
        &[],
        &mut progress,
        NOW,
        Some(phrase_attempt("nope")),
    );
    assert_eq!(
        status,
        BarrierStatus::Rejected {
            path_id: "phrase".to_owned(),
        },
    );
}

#[test]
fn an_empty_route_is_unresolved() {
    let barrier = routes(vec![route("way-1", vec![])], 0, 0);
    let status = eval(&barrier, &[], &mut UnlockProgress::default(), NOW, None);
    assert_eq!(
        status,
        BarrierStatus::Unresolved {
            path_id: "way-1".to_owned(),
        },
    );
}

#[test]
fn one_route_with_an_empty_choice_is_an_and() {
    let barrier = routes(
        vec![route("way-1", vec![password_path(3, 15), phrase_path()])],
        0,
        0,
    );
    let mut progress = UnlockProgress::default();
    let asking = eval(&barrier, &[], &mut progress, NOW, None);
    assert_eq!(
        asking,
        BarrierStatus::NeedSecret {
            path_id: "password".to_owned(),
        },
    );
    let phrase = eval(&barrier, &[], &mut progress, NOW, Some(attempt(SECRET)));
    assert_eq!(
        phrase,
        BarrierStatus::NeedPhrase {
            path_id: "phrase".to_owned(),
        },
    );
}
