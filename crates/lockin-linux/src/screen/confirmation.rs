use std::future::Future;
use std::time::Duration;

use tokio::time::{Instant, sleep, timeout_at};

/// One initial hit and up to two rechecks. Sample spacing separates neighboring
/// video frames without turning a single ambiguous hit into a block.
const RECHECKS: usize = 2;
const RECHECK_SPACING: Duration = Duration::from_millis(500);
const RECHECK_BUDGET: Duration = Duration::from_secs(7);

pub(super) enum Recheck<T> {
    Match(T),
    Miss,
    TargetChanged,
}

pub(super) async fn confirm<T, F: Future<Output = Recheck<T>>>(
    sample: impl FnMut() -> F,
) -> Option<T> {
    confirm_with(sample, RECHECK_SPACING, RECHECK_BUDGET).await
}

async fn confirm_with<T, F: Future<Output = Recheck<T>>>(
    mut sample: impl FnMut() -> F,
    spacing: Duration,
    budget: Duration,
) -> Option<T> {
    let deadline = Instant::now() + budget;
    for _ in 0..RECHECKS {
        let next = timeout_at(deadline, async {
            sleep(spacing).await;
            sample().await
        })
        .await
        .ok()?;
        match next {
            Recheck::Match(confirming) => return Some(confirming),
            Recheck::Miss => {}
            Recheck::TargetChanged => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::future::{pending, ready};

    use super::*;

    #[tokio::test]
    async fn a_clean_intervening_frame_does_not_cancel_video_confirmation() {
        let mut frames = [Recheck::Miss, Recheck::Match(3)].into_iter();
        let result = confirm_with(
            || ready(frames.next().unwrap()),
            Duration::ZERO,
            Duration::from_secs(1),
        )
        .await;
        assert_eq!(result, Some(3));
    }

    #[tokio::test]
    async fn a_single_hit_or_a_changed_target_cannot_block() {
        for (samples, expected_count) in [
            ([Recheck::Miss, Recheck::Miss], 2),
            ([Recheck::TargetChanged, Recheck::Match(3)], 1),
        ] {
            let mut frames = samples.into_iter();
            let result = confirm_with(
                || ready(frames.next().unwrap()),
                Duration::ZERO,
                Duration::from_secs(1),
            )
            .await;
            assert_eq!(result, None);
            assert_eq!(2 - frames.count(), expected_count);
        }
    }

    #[tokio::test]
    async fn a_hung_recheck_cannot_stall_the_screen_worker() {
        let result = confirm_with(
            pending::<Recheck<()>>,
            Duration::ZERO,
            Duration::from_millis(20),
        )
        .await;
        assert_eq!(result, None);
    }
}
