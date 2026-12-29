//! Shared decision for the modern two-stage screen classifier. No model or runtime dependency.

/// Stage-1 `Marqo-384` floor for invoking `Freepik EVA-02 448`.
pub const MARQO_ESCALATE_LINE: f32 = 0.35;
/// Default `Marqo-384` NSFW cutoff for ordinary confirmation.
pub const MARQO_LINE: f32 = 0.50;
/// Default `Freepik` confirmation cutoff for the explicit `high` class.
pub const FREEPIK_HIGH_LINE: f32 = 0.50;
/// Previous default for `medium + high`. Kept so older call sites still compile.
/// Ordinary confirmation now uses [`FREEPIK_HIGH_LINE`].
pub const FREEPIK_MED_HIGH_LINE: f32 = 0.75;
/// Strong explicit cutoff independent of the tunable pair.
pub const FREEPIK_HIGH_STRONG_LINE: f32 = 0.85;
/// High-confidence Marqo cutoff for drawn content when Freepik is not neutral.
pub const MARQO_DRAWN_LINE: f32 = 0.90;

/// Four severity probabilities from `Freepik/nsfw_image_detector` (EVA-02 448).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FreepikParts {
    pub neutral: f32,
    pub low: f32,
    pub medium: f32,
    pub high: f32,
}

/// First applicable branch of the modern classifier for the chosen crop or full frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModernReason {
    BelowEscalation,
    MissingFreepik,
    ConfirmedHigh,
    ConfirmedMediumHigh,
    StrongExplicit,
    Drawn,
    NoMatch,
}

impl ModernReason {
    /// Stable label for local diagnostics.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::BelowEscalation => "below-escalation",
            Self::MissingFreepik => "missing-freepik",
            Self::ConfirmedHigh => "confirmed-high",
            Self::ConfirmedMediumHigh => "confirmed-medium-high",
            Self::StrongExplicit => "strong-explicit",
            Self::Drawn => "drawn",
            Self::NoMatch => "no-match",
        }
    }

    #[must_use]
    pub const fn hides(self) -> bool {
        matches!(
            self,
            Self::ConfirmedHigh | Self::ConfirmedMediumHigh | Self::StrongExplicit | Self::Drawn
        )
    }
}

/// Applies the modern `Marqo-384` + `Freepik EVA-02 448` decision in preference order:
/// ordinary confirmation on Freepik `high`, strong explicit, then drawn fallback.
/// The escalation floor and the latter two branches are independent of the tunable pair.
/// Freepik `medium` is suggestive content and does not hide a frame.
#[must_use]
pub fn modern_reason_at(
    marqo: f32,
    freepik: Option<FreepikParts>,
    primary_line: f32,
    confirm_line: f32,
) -> ModernReason {
    if marqo < MARQO_ESCALATE_LINE {
        return ModernReason::BelowEscalation;
    }
    let Some(fp) = freepik else {
        return ModernReason::MissingFreepik;
    };
    if marqo >= primary_line && fp.high >= confirm_line {
        return ModernReason::ConfirmedHigh;
    }
    if fp.high >= FREEPIK_HIGH_STRONG_LINE && marqo >= MARQO_ESCALATE_LINE {
        return ModernReason::StrongExplicit;
    }
    if marqo >= MARQO_DRAWN_LINE && fp.neutral < 0.50 {
        return ModernReason::Drawn;
    }
    ModernReason::NoMatch
}

/// Whether the modern specialist decision matches adult content.
#[must_use]
pub fn modern_hides_at(
    marqo: f32,
    freepik: Option<FreepikParts>,
    primary_line: f32,
    confirm_line: f32,
) -> bool {
    modern_reason_at(marqo, freepik, primary_line, confirm_line).hides()
}
