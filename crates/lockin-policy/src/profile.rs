//! Profile auto-off. `0` means the profile never turns itself off.

use lockin_proto::policy::v1::Profile;

/// Stamps `auto_off_at_unix_ms` from the evaluation clock.
///
/// `off_after_ms` of 0 leaves the field alone. A positive span sets the deadline to
/// `now_unix_ms + off_after_ms`. This does not read the wall clock. An earlier deadline
/// is kept, so a later call does not leave the profile on longer. A span that cannot
/// land after `now_unix_ms` writes nothing.
pub fn schedule_auto_off(profile: &mut Profile, now_unix_ms: i64, off_after_ms: i64) {
    if now_unix_ms < 0 || off_after_ms <= 0 {
        return;
    }
    let off_at = now_unix_ms.saturating_add(off_after_ms);
    if off_at <= now_unix_ms {
        return;
    }
    if profile.auto_off_at_unix_ms == 0 || off_at < profile.auto_off_at_unix_ms {
        profile.auto_off_at_unix_ms = off_at;
    }
}
