//! Which barrier stack a turn-off evaluates.
//!
//! Pure: the caller passes the relay clock. This does not read a file or a clock.

use lockin_proto::commitment::v1::{BarrierStack, unlock_path, window_path};

const MINUTE_MS: i64 = 60_000;

/// The stack to walk, or a hold until the relay returns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StackInForce<'a> {
    /// The stack the caller passed. Offline is ignored.
    Primary,
    /// The armed offline stack replaces the primary stack.
    Offline(&'a BarrierStack),
    /// The relay has been down long enough and no armed offline stack is set.
    WaitForRelay,
}

/// Selects the stack that is in force.
///
/// No buddy path stays on `stack`. An unlinked buddy stays on `stack` as well,
/// even when the relay is down. A linked buddy stays on `stack` while the relay
/// is up, `relay_lost_at_unix_ms` is 0, or `now` is still inside
/// `offline_after_minutes`. After that, an armed offline stack replaces it.
/// Armed means `offline_after_minutes > 0` and the offline stack contains a wait.
#[must_use]
pub fn stack_in_force(
    stack: &BarrierStack,
    buddy_linked: bool,
    relay_lost_at_unix_ms: i64,
    now_unix_ms: i64,
) -> StackInForce<'_> {
    if !has_buddy(stack) || !buddy_linked {
        return StackInForce::Primary;
    }
    if !down_long_enough(
        stack.offline_after_minutes,
        relay_lost_at_unix_ms,
        now_unix_ms,
    ) {
        return StackInForce::Primary;
    }
    armed_offline(stack).map_or(StackInForce::WaitForRelay, StackInForce::Offline)
}

fn has_buddy(stack: &BarrierStack) -> bool {
    stack.paths.iter().any(|path| match &path.kind {
        Some(unlock_path::Kind::Buddy(_)) => true,
        Some(unlock_path::Kind::Window(window)) => {
            matches!(window.method, Some(window_path::Method::Buddy(_)))
        }
        _ => false,
    })
}

fn down_long_enough(offline_after_minutes: i32, lost_at: i64, now: i64) -> bool {
    if lost_at <= 0 {
        return false;
    }
    let after_ms = i64::from(offline_after_minutes).saturating_mul(MINUTE_MS);
    now.saturating_sub(lost_at) >= after_ms
}

fn armed_offline(stack: &BarrierStack) -> Option<&BarrierStack> {
    if stack.offline_after_minutes <= 0 {
        return None;
    }
    let offline = stack.offline.as_deref()?;
    let has_wait = offline
        .paths
        .iter()
        .any(|path| matches!(path.kind, Some(unlock_path::Kind::Wait(_))));
    has_wait.then_some(offline)
}

#[cfg(test)]
mod tests {
    use lockin_proto::commitment::v1::{
        BuddyPath, PasswordPath, UnlockPath, WaitPath, unlock_path,
    };

    use super::{StackInForce, stack_in_force};

    const NOW: i64 = 1_700_000_000_000;
    const MINUTE_MS: i64 = 60_000;

    fn password() -> UnlockPath {
        UnlockPath {
            id: "passphrase".to_owned(),
            kind: Some(unlock_path::Kind::Password(PasswordPath::default())),
        }
    }

    fn buddy() -> UnlockPath {
        UnlockPath {
            id: "buddy".to_owned(),
            kind: Some(unlock_path::Kind::Buddy(BuddyPath {
                min_approvals: 1,
                ..BuddyPath::default()
            })),
        }
    }

    fn wait(minutes: i32) -> UnlockPath {
        UnlockPath {
            id: "offline-wait".to_owned(),
            kind: Some(unlock_path::Kind::Wait(WaitPath { minutes })),
        }
    }

    fn armed() -> lockin_proto::commitment::v1::BarrierStack {
        lockin_proto::commitment::v1::BarrierStack {
            paths: vec![password(), buddy()],
            offline_after_minutes: 15,
            offline: Some(Box::new(lockin_proto::commitment::v1::BarrierStack {
                paths: vec![password(), wait(60)],
                ..lockin_proto::commitment::v1::BarrierStack::default()
            })),
            ..lockin_proto::commitment::v1::BarrierStack::default()
        }
    }

    #[test]
    fn no_buddy_path_stays_primary_and_ignores_offline() {
        let mut stack = armed();
        stack
            .paths
            .retain(|path| !matches!(path.kind, Some(unlock_path::Kind::Buddy(_))));
        let lost = NOW - 60 * MINUTE_MS;
        assert!(matches!(
            stack_in_force(&stack, true, lost, NOW),
            StackInForce::Primary
        ));
    }

    #[test]
    fn an_unlinked_buddy_stays_primary() {
        let stack = armed();
        let lost = NOW - 60 * MINUTE_MS;
        assert!(matches!(
            stack_in_force(&stack, false, lost, NOW),
            StackInForce::Primary
        ));
    }

    #[test]
    fn inside_fifteen_minutes_stays_primary() {
        let stack = armed();
        let lost = NOW - 15 * MINUTE_MS + 1;
        assert!(matches!(
            stack_in_force(&stack, true, lost, NOW),
            StackInForce::Primary
        ));
    }

    #[test]
    fn after_fifteen_minutes_an_armed_offline_stack_is_selected() {
        let stack = armed();
        let lost = NOW - 15 * MINUTE_MS;
        match stack_in_force(&stack, true, lost, NOW) {
            StackInForce::Offline(offline) => {
                assert_eq!(offline.paths.len(), 2);
            }
            StackInForce::Primary | StackInForce::WaitForRelay => panic!("offline stack"),
        }
    }

    #[test]
    fn an_unset_offline_stack_waits_for_the_relay() {
        let mut stack = armed();
        stack.offline = None;
        let lost = NOW - 15 * MINUTE_MS;
        assert!(matches!(
            stack_in_force(&stack, true, lost, NOW),
            StackInForce::WaitForRelay
        ));
    }

    #[test]
    fn minutes_zero_or_a_passphrase_only_offline_stack_waits() {
        let lost = NOW - 60 * MINUTE_MS;
        let mut minutes_zero = armed();
        minutes_zero.offline_after_minutes = 0;
        assert!(matches!(
            stack_in_force(&minutes_zero, true, lost, NOW),
            StackInForce::WaitForRelay
        ));
        let mut passphrase_only = armed();
        if let Some(offline) = passphrase_only.offline.as_mut() {
            offline
                .paths
                .retain(|path| matches!(path.kind, Some(unlock_path::Kind::Password(_))));
        }
        assert!(matches!(
            stack_in_force(&passphrase_only, true, lost, NOW),
            StackInForce::WaitForRelay
        ));
    }

    #[test]
    fn a_lost_at_of_zero_stays_primary() {
        let stack = armed();
        assert!(matches!(
            stack_in_force(&stack, true, 0, NOW),
            StackInForce::Primary
        ));
    }
}
