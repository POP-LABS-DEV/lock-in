//! Screen-off Dormancy State Machine for Android battery budgeting.

use std::time::{Duration, Instant};

pub const DEFAULT_DORMANCY_GRACE_PERIOD: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DormancyState {
    /// Normal operation: circuits pre-warmed, consensus checks running.
    Active,
    /// Screen is off; waiting for the 60s inactivity grace period.
    ScreenOffIdle { screen_off_at: Instant },
    /// Dormant mode: background updates suspended, auxiliary circuits closed, memory minimized.
    Dormant,
}

/// Manages mobile battery budgeting and dormant transitions.
#[derive(Debug, Clone)]
pub struct TorDormancyManager {
    state: DormancyState,
    grace_period: Duration,
}

impl Default for TorDormancyManager {
    fn default() -> Self {
        Self::new(DEFAULT_DORMANCY_GRACE_PERIOD)
    }
}

impl TorDormancyManager {
    pub fn new(grace_period: Duration) -> Self {
        Self {
            state: DormancyState::Active,
            grace_period,
        }
    }

    pub fn state(&self) -> DormancyState {
        self.state
    }

    pub fn is_dormant(&self) -> bool {
        matches!(self.state, DormancyState::Dormant)
    }

    /// Screen-off grace already elapsed on the Android side.
    pub fn enter_dormant(&mut self) {
        self.state = DormancyState::Dormant;
    }

    /// Triggered when Android emits `Intent.ACTION_SCREEN_OFF`.
    pub fn on_screen_off(&mut self, active_streams: usize, now: Instant) {
        if active_streams == 0 {
            self.state = DormancyState::ScreenOffIdle { screen_off_at: now };
        }
    }

    /// Periodic tick from the event loop: enters Dormant if 60s idle expires.
    ///
    /// Returns `true` if transitioning into Dormant mode.
    pub fn on_tick(&mut self, active_streams: usize, now: Instant) -> bool {
        if active_streams > 0 {
            if matches!(self.state, DormancyState::ScreenOffIdle { .. }) {
                self.state = DormancyState::Active;
            }
            return false;
        }

        if let DormancyState::ScreenOffIdle { screen_off_at } = self.state
            && now.duration_since(screen_off_at) >= self.grace_period
        {
            self.state = DormancyState::Dormant;
            return true;
        }

        false
    }

    /// Instantaneous wakeup triggered by `Intent.ACTION_SCREEN_ON` or an inbound TCP SYN from an app.
    ///
    /// Returns `true` if waking from Dormancy.
    pub fn on_wakeup(&mut self) -> bool {
        let was_dormant = self.is_dormant();
        self.state = DormancyState::Active;
        was_dormant
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dormancy_lifecycle() {
        let now = Instant::now();
        let mut mgr = TorDormancyManager::new(Duration::from_secs(60));
        assert_eq!(mgr.state(), DormancyState::Active);

        // Screen turns off with 0 active streams
        mgr.on_screen_off(0, now);
        assert!(matches!(mgr.state(), DormancyState::ScreenOffIdle { .. }));

        // Tick at 30s: still in grace period
        let entered = mgr.on_tick(0, now + Duration::from_secs(30));
        assert!(!entered);
        assert!(!mgr.is_dormant());

        // Tick at 61s: transitions to Dormant
        let entered = mgr.on_tick(0, now + Duration::from_secs(61));
        assert!(entered);
        assert!(mgr.is_dormant());

        // Inbound TCP SYN or screen on wakes instantly
        let woke = mgr.on_wakeup();
        assert!(woke);
        assert_eq!(mgr.state(), DormancyState::Active);
    }

    #[test]
    fn test_active_stream_prevents_dormancy() {
        let now = Instant::now();
        let mut mgr = TorDormancyManager::new(Duration::from_secs(60));
        mgr.on_screen_off(0, now);

        // An app starts a stream at 40s
        mgr.on_tick(1, now + Duration::from_secs(40));
        assert_eq!(mgr.state(), DormancyState::Active);

        // At 70s, still active because stream is open
        let entered = mgr.on_tick(1, now + Duration::from_secs(70));
        assert!(!entered);
        assert_eq!(mgr.state(), DormancyState::Active);
    }
}
