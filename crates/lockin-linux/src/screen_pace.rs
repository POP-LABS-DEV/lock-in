//! How long to wait before capturing a window again.
//!
//! Every app is still watched. A window that keeps showing the same pixels is captured less and
//! less often. Anything that actually changes, a focus switch, or a title change snaps it back to
//! a fast cadence. Editors, readers, and notes start on the slower cadence because their pixels
//! sit still, but a real change pulls them back too.

/// Apps whose pixels usually sit still: editors, IDEs, documents, and notes. Everything else,
/// including browsers, video, galleries, chat, and apps never seen before, stays on the fast
/// cadence. This only changes the wait, never whether a window is watched.
const RELAXED_APPS: &[&str] = &[
    "code",
    "codium",
    "zed",
    "sublime",
    "emacs",
    "gvim",
    "neovim",
    "gedit",
    "kate",
    "gnome-text-editor",
    "mousepad",
    "lapce",
    "goland",
    "intellij",
    "pycharm",
    "webstorm",
    "phpstorm",
    "clion",
    "rustrover",
    "rubymine",
    "datagrip",
    "android-studio",
    "eclipse",
    "netbeans",
    "qtcreator",
    "libreoffice",
    "soffice",
    "onlyoffice",
    "evince",
    "okular",
    "zathura",
    "atril",
    "papers",
    "mupdf",
    "xreader",
    "foliate",
    "obsidian",
    "logseq",
    "joplin",
    "standardnotes",
    "gnote",
    "trilium",
    "notable",
    "simplenote",
];

const FAST_CAP_MS: i64 = 24_000;
const RELAXED_STEPS_MS: [i64; 3] = [10_000, 20_000, 30_000];
const UNFOCUSED_CAP_AC_MS: i64 = 45_000;
const UNFOCUSED_CAP_BATTERY_MS: i64 = 60_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tier {
    Fast,
    Relaxed,
}

#[must_use]
pub fn tier_for(app_id: &str) -> Tier {
    let norm = app_id.trim().to_ascii_lowercase();
    if RELAXED_APPS.iter().any(|id| norm.contains(id)) {
        Tier::Relaxed
    } else {
        Tier::Fast
    }
}

/// What the latest capture showed, relative to the last one that was scored.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// The same pixels as last time.
    Unchanged,
    /// A few tiles moved. A relaxed window treats this as idle.
    SmallChange,
    /// Enough changed that the window should be watched closely again.
    BigChange,
}

/// More than 5% of the tiles moved. Four of the 64 tiles is the first step past 5%.
#[must_use]
pub fn is_big_change(changed_tiles: usize) -> bool {
    changed_tiles.saturating_mul(100) / 64 > 5
}

pub struct PaceState {
    pub tier: Tier,
    streak: u32,
    pub next_due_ms: i64,
    pub title: String,
    pub thumb: Option<Vec<u8>>,
}

impl PaceState {
    #[must_use]
    pub fn new(tier: Tier) -> Self {
        Self {
            tier,
            streak: 0,
            next_due_ms: 0,
            title: String::new(),
            thumb: None,
        }
    }

    pub fn note(&mut self, step: Step) {
        self.streak = match step {
            Step::Unchanged => self.streak.saturating_add(1),
            Step::SmallChange => self.streak,
            Step::BigChange => 0,
        };
    }

    /// Wait before the next capture. A fresh or just-changed window waits only the settle time.
    #[must_use]
    pub fn wait_ms(
        &self,
        focused: bool,
        focused_base_ms: i64,
        unfocused_base_ms: i64,
        settle_ms: i64,
        on_ac: bool,
    ) -> i64 {
        if self.streak == 0 {
            return settle_ms;
        }
        let steps = self.streak - 1;
        if !focused {
            let cap = if on_ac {
                UNFOCUSED_CAP_AC_MS
            } else {
                UNFOCUSED_CAP_BATTERY_MS
            };
            return scaled(unfocused_base_ms, steps, cap);
        }
        match self.tier {
            Tier::Fast => scaled(focused_base_ms, steps, FAST_CAP_MS.max(focused_base_ms)),
            Tier::Relaxed => RELAXED_STEPS_MS[usize::try_from(steps).unwrap_or(0).min(2)],
        }
    }
}

fn scaled(base: i64, steps: u32, cap: i64) -> i64 {
    let mut value = base;
    for _ in 0..steps.min(8) {
        value = value.saturating_mul(2);
    }
    value.clamp(base, cap)
}

#[cfg(test)]
mod tests {
    use super::{PaceState, Step, Tier, is_big_change, tier_for};

    fn waits(tier: Tier, focused: bool, on_ac: bool) -> Vec<i64> {
        let mut pace = PaceState::new(tier);
        let mut out = Vec::new();
        for _ in 0..5 {
            pace.note(Step::Unchanged);
            out.push(pace.wait_ms(focused, 3_000, 10_000, 700, on_ac));
        }
        out
    }

    #[test]
    fn a_fast_window_backs_off_then_caps() {
        assert_eq!(
            waits(Tier::Fast, true, true),
            vec![3_000, 6_000, 12_000, 24_000, 24_000]
        );
    }

    #[test]
    fn a_relaxed_window_uses_the_slow_steps() {
        assert_eq!(
            waits(Tier::Relaxed, true, true),
            vec![10_000, 20_000, 30_000, 30_000, 30_000]
        );
    }

    #[test]
    fn an_unfocused_window_waits_longer_on_battery() {
        assert_eq!(
            waits(Tier::Fast, false, true),
            vec![10_000, 20_000, 40_000, 45_000, 45_000]
        );
        assert_eq!(
            waits(Tier::Fast, false, false),
            vec![10_000, 20_000, 40_000, 60_000, 60_000]
        );
    }

    #[test]
    fn a_real_change_returns_to_the_settle_wait() {
        let mut pace = PaceState::new(Tier::Fast);
        pace.note(Step::Unchanged);
        pace.note(Step::Unchanged);
        pace.note(Step::BigChange);
        assert_eq!(pace.wait_ms(true, 3_000, 10_000, 700, true), 700);
    }

    #[test]
    fn a_small_change_does_not_speed_a_relaxed_window_back_up() {
        let mut pace = PaceState::new(Tier::Relaxed);
        pace.note(Step::Unchanged);
        pace.note(Step::Unchanged);
        pace.note(Step::SmallChange);
        assert_eq!(pace.wait_ms(true, 3_000, 10_000, 700, true), 20_000);
    }

    #[test]
    fn browsers_and_unknown_apps_stay_fast() {
        assert_eq!(tier_for("firefox"), Tier::Fast);
        assert_eq!(tier_for("com.unknown.App"), Tier::Fast);
        assert_eq!(tier_for("code"), Tier::Relaxed);
        assert_eq!(tier_for("obsidian"), Tier::Relaxed);
        assert_eq!(tier_for("libreoffice-writer"), Tier::Relaxed);
    }

    #[test]
    fn four_tiles_is_the_first_big_change() {
        assert!(!is_big_change(3));
        assert!(is_big_change(4));
    }
}
