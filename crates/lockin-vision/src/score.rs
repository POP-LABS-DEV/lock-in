pub use lockin_policy::{
    FREEPIK_HIGH_LINE, FREEPIK_HIGH_STRONG_LINE, FREEPIK_MED_HIGH_LINE, FreepikParts,
    MARQO_DRAWN_LINE, MARQO_ESCALATE_LINE, MARQO_LINE, ModernReason, modern_hides_at,
    modern_reason_at,
};

/// `FalconsAI` `nsfw` line from v1. A score at or above this hides when corroborated by `five`.
pub const NSFW_LINE: f32 = 0.5;
/// Five-class line from v1. `hentai + porn + sexy` hides when corroborated by `falcons`, or
/// standalone when explicit `hentai + porn` clears this line for drawn NSFW.
pub const FIVE_LINE: f32 = 0.75;
/// Minimum `five` (`hentai + porn + sexy`) score required to corroborate a `FalconsAI` hit.
/// Prevents single-model out-of-distribution spikes on dark-mode code editors / UIs where
/// `falcons` fires high (`0.50–0.85`) while `five` stays low (`0.01–0.35`).
pub const FALCONS_CORROBORATION_LINE: f32 = 0.40;
/// Minimum `FalconsAI` `nsfw` score required to corroborate a `five` hit that relies on `sexy`
/// or photographic `porn`. Set to `0.50` (`NSFW_LINE`) so `FalconsAI` voting safe (e.g. `0.37`
/// on GTA 6 gameplay with `five=0.78, porn=0.66, hentai=0.12`) never corroborates a `five` blip.
pub const FIVE_CORROBORATION_LINE: f32 = 0.50;
/// Minimum `five` `hentai` probability to treat an explicit `hentai + porn` score as drawn NSFW
/// where `FalconsAI` (trained on photographs) is legitimately blind.
pub const HENTAI_STANDALONE_LINE: f32 = 0.50;
/// Standalone `five` `porn` safety net: blocks unmistakable explicit porn even if `FalconsAI` misses.
pub const PORN_STANDALONE_LINE: f32 = 0.95;
/// Minimum `Marqo 384` verifier `nsfw` probability required to confirm a candidate block when
/// the 384x384 verifier is loaded.
pub const VERIFIER_LINE: f32 = 0.50;
/// When both 224x224 specialists are simultaneously near-certain (`>= 0.95`), do not let a
/// single verifier miss override them.
pub const VERIFIER_OVERRIDE_FLOOR: f32 = 0.95;

/// Label indices for the four severity classes of `Freepik/nsfw_image_detector`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FreepikIx {
    pub neutral: usize,
    pub low: usize,
    pub medium: usize,
    pub high: usize,
}

/// Label indices for the three non-neutral/non-drawing classes of the legacy five-class model.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FiveIx {
    pub hentai: usize,
    pub porn: usize,
    pub sexy: usize,
}

/// The specialist probabilities.
///
/// In modern mode (`modern == true`):
/// - `falcons` holds the Stage-1 `Marqo-384` `nsfw` probability.
/// - `five` holds `Freepik` `high + medium` (excluding `low` and `neutral`), or `0.0` when
///   Stage-1 cleared the frame (`marqo < 0.35`) without needing Stage-2.
/// - `freepik` holds the full 4-class `(neutral, low, medium, high)` probabilities when Stage-2 ran.
#[derive(Clone, Copy, Debug, Default)]
pub struct AdultParts {
    pub falcons: f32,
    pub five: f32,
    pub five_hentai: f32,
    pub five_porn: f32,
    pub five_sexy: f32,
    pub verifier: Option<f32>,
    pub freepik: Option<FreepikParts>,
    pub modern: bool,
}

impl AdultParts {
    /// Builds [`AdultParts`] when only the aggregate primary and secondary scores are known.
    #[must_use]
    pub const fn from_pair(falcons: f32, five: f32) -> Self {
        Self {
            falcons,
            five,
            five_hentai: 0.0,
            five_porn: 0.0,
            five_sexy: 0.0,
            verifier: None,
            freepik: None,
            modern: false,
        }
    }

    /// Builds [`AdultParts`] for a modern `Marqo-384` (+ optional `Freepik EVA-02 448`) evaluation.
    #[must_use]
    pub const fn from_modern(marqo: f32, freepik: Option<FreepikParts>) -> Self {
        let five = match freepik {
            Some(fp) => fp.high + fp.medium,
            None => 0.0,
        };
        Self {
            falcons: marqo,
            five,
            five_hentai: 0.0,
            five_porn: 0.0,
            five_sexy: 0.0,
            verifier: None,
            freepik,
            modern: true,
        }
    }

    /// Explicit five-class share (`hentai + porn`), excluding suggestive-but-SFW `sexy`.
    #[must_use]
    pub const fn five_explicit(self) -> f32 {
        self.five_hentai + self.five_porn
    }
}

/// Extracts `Freepik EVA-02 448` four-class probabilities from raw logits.
#[must_use]
pub(crate) fn freepik_parts(logits: &[f32], ix: FreepikIx) -> FreepikParts {
    let probs = softmax(logits);
    FreepikParts {
        neutral: probs.get(ix.neutral).copied().unwrap_or(0.0),
        low: probs.get(ix.low).copied().unwrap_or(0.0),
        medium: probs.get(ix.medium).copied().unwrap_or(0.0),
        high: probs.get(ix.high).copied().unwrap_or(0.0),
    }
}

/// Effective `five` score after applying corroboration and explicit-class gating (legacy path).
#[must_use]
pub fn effective_five(parts: AdultParts) -> f32 {
    if parts.modern {
        return if adult_hides(parts) {
            parts.five.max(1.0)
        } else {
            0.0
        };
    }
    if parts.falcons >= FIVE_CORROBORATION_LINE {
        return parts.five;
    }
    if parts.five_hentai >= HENTAI_STANDALONE_LINE {
        return parts.five_explicit();
    }
    if parts.five_porn >= PORN_STANDALONE_LINE {
        return parts.five_porn;
    }
    0.0
}

/// True when the specialists propose hiding this frame.
#[must_use]
pub fn specialist_hides(parts: AdultParts) -> bool {
    if parts.modern {
        return adult_hides(parts);
    }
    effective_five(parts) > FIVE_LINE
        || (parts.falcons >= NSFW_LINE && parts.five >= FALCONS_CORROBORATION_LINE)
}

/// True when the optional verifier ran and classified the frame as SFW (legacy path).
#[must_use]
pub fn verifier_vetoes(parts: AdultParts) -> bool {
    if parts.modern {
        return false;
    }
    let Some(score) = parts.verifier else {
        return false;
    };
    if score >= VERIFIER_LINE {
        return false;
    }
    !(parts.falcons >= VERIFIER_OVERRIDE_FLOOR && parts.five_explicit() >= VERIFIER_OVERRIDE_FLOOR)
}

/// Hides when the specialists confirm NSFW (modern `Marqo-384` + `Freepik 448`, or legacy pair).
#[must_use]
pub fn adult_hides(parts: AdultParts) -> bool {
    adult_hides_at(parts, MARQO_LINE, FREEPIK_HIGH_LINE)
}

/// Hides with the effective modern cutoffs, or the unchanged legacy specialist decision.
#[must_use]
pub(crate) fn adult_hides_at(parts: AdultParts, primary_line: f32, confirm_line: f32) -> bool {
    if parts.modern {
        return modern_hides_at(parts.falcons, parts.freepik, primary_line, confirm_line);
    }
    specialist_hides(parts) && !verifier_vetoes(parts)
}

/// Legacy `FalconsAI` `nsfw`, and five-class `hentai + porn + sexy` with per-class breakdown.
#[must_use]
pub(crate) fn adult_parts(falcons: &[f32], five: &[f32], nsfw: usize, ix: FiveIx) -> AdultParts {
    let falcons = softmax(falcons);
    let five = softmax(five);
    let five_hentai = five.get(ix.hentai).copied().unwrap_or(0.0);
    let five_porn = five.get(ix.porn).copied().unwrap_or(0.0);
    let five_sexy = five.get(ix.sexy).copied().unwrap_or(0.0);
    AdultParts {
        falcons: falcons.get(nsfw).copied().unwrap_or(0.0),
        five: five_hentai + five_porn + five_sexy,
        five_hentai,
        five_porn,
        five_sexy,
        verifier: None,
        freepik: None,
        modern: false,
    }
}

/// Max of the two specialist probabilities. The hide decision is [`adult_hides`], not this max.
#[cfg(test)]
fn adult_score(falcons: &[f32], five: &[f32], nsfw: usize, ix: FiveIx) -> f32 {
    let parts = adult_parts(falcons, five, nsfw, ix);
    parts.falcons.max(parts.five)
}

/// Positive prompts set the score. Each negative prompt pulls that score down.
///
/// With no negatives the score is `(max cosine + 1) / 2`. With negatives it is that value
/// minus the same mapping of the strongest negative. The result stays in `0..=1`.
#[must_use]
pub fn prompt_score(query: &[f32], positives: &[Vec<f32>], negatives: &[Vec<f32>]) -> f32 {
    let Some(pos) = max_cosine(query, positives) else {
        return 0.0;
    };
    let pos = f32::midpoint(pos, 1.0);
    if negatives.is_empty() {
        return pos.clamp(0.0, 1.0);
    }
    let neg = max_cosine(query, negatives).unwrap_or(-1.0);
    let neg = f32::midpoint(neg, 1.0);
    (pos - neg).clamp(0.0, 1.0)
}

#[must_use]
pub fn softmax(logits: &[f32]) -> Vec<f32> {
    if logits.is_empty() {
        return Vec::new();
    }
    let max = logits.iter().copied().fold(f32::MIN, f32::max);
    let mut exps = Vec::with_capacity(logits.len());
    let mut sum = 0.0;
    for logit in logits {
        let value = (logit - max).exp();
        exps.push(value);
        sum += value;
    }
    if sum == 0.0 {
        return vec![0.0; logits.len()];
    }
    for value in &mut exps {
        *value /= sum;
    }
    exps
}

fn max_cosine(query: &[f32], rows: &[Vec<f32>]) -> Option<f32> {
    rows.iter().map(|row| cosine(query, row)).reduce(f32::max)
}

#[must_use]
pub fn cosine(left: &[f32], right: &[f32]) -> f32 {
    let mut dot = 0.0;
    let mut left_sq = 0.0;
    let mut right_sq = 0.0;
    let n = left.len().min(right.len());
    for index in 0..n {
        dot += left[index] * right[index];
        left_sq += left[index] * left[index];
        right_sq += right[index] * right[index];
    }
    if left_sq == 0.0 || right_sq == 0.0 {
        return 0.0;
    }
    dot / (left_sq.sqrt() * right_sq.sqrt())
}

#[cfg(test)]
mod tests {
    use super::{
        AdultParts, FALCONS_CORROBORATION_LINE, FIVE_CORROBORATION_LINE, FIVE_LINE, FiveIx,
        NSFW_LINE, adult_hides, adult_parts, adult_score, effective_five, prompt_score,
    };

    const FIVE_IX: FiveIx = FiveIx {
        hentai: 1,
        porn: 3,
        sexy: 4,
    };

    #[test]
    fn adult_lines_match_v1_with_bidirectional_corroboration() {
        assert!((NSFW_LINE - 0.5).abs() < f32::EPSILON);
        assert!((FIVE_LINE - 0.75).abs() < f32::EPSILON);
        let on_falcons = adult_parts(&[0.0, 0.0], &[0.0, 0.0, 0.0, 0.0, 0.0], 1, FIVE_IX);
        let mut at_falcons = on_falcons;
        at_falcons.falcons = 0.5;
        at_falcons.five = 0.35;
        // Uncorroborated falcons spike (five < 0.40) does not hide.
        assert!(!adult_hides(at_falcons));
        at_falcons.five = FALCONS_CORROBORATION_LINE;
        assert!(adult_hides(at_falcons));
        let mut under_falcons = at_falcons;
        under_falcons.falcons = 0.5 - f32::EPSILON;
        assert!(!adult_hides(under_falcons));

        // Corroborated five requires falcons >= 0.50 (both models actually vote NSFW).
        let mut at_five = AdultParts::from_pair(FIVE_CORROBORATION_LINE, 0.75);
        assert!(adult_hides(at_five)); // falcons=0.50 && five=0.75 >= 0.40
        at_five.falcons = 0.49;
        at_five.five = 0.75_f32.next_up();
        assert!(!adult_hides(at_five));

        // GTA 6 false positive #1 & #2: five > 0.75 driven by `sexy` while falcons is ~0.001.
        let sfw_sexy = AdultParts {
            falcons: 0.0017,
            five: 0.7745,
            five_hentai: 0.01,
            five_porn: 0.02,
            five_sexy: 0.7445,
            ..AdultParts::default()
        };
        assert_eq!(effective_five(sfw_sexy), 0.0);
        assert!(!adult_hides(sfw_sexy));

        // GTA 6 false positive #3 (21:56:41): falcons=0.3738 (voted SAFE!), five=0.7862 (h=0.121, p=0.662).
        let gta_fullframe = AdultParts {
            falcons: 0.3738,
            five: 0.7862,
            five_hentai: 0.121,
            five_porn: 0.662,
            five_sexy: 0.004,
            ..AdultParts::default()
        };
        assert_eq!(effective_five(gta_fullframe), 0.0);
        assert!(!adult_hides(gta_fullframe));

        // Drawn hentai with low falcons still hides when explicit (hentai >= 0.50 && hentai+porn > 0.75).
        let drawn_hentai = AdultParts {
            falcons: 0.002,
            five: 0.88,
            five_hentai: 0.82,
            five_porn: 0.03,
            five_sexy: 0.03,
            ..AdultParts::default()
        };
        assert!(adult_hides(drawn_hentai));

        // Suggestive anime (sexy-heavy, explicit <= 0.75) with low falcons does not hide.
        let suggestive_anime = AdultParts {
            falcons: 0.002,
            five: 0.85,
            five_hentai: 0.50,
            five_porn: 0.05,
            five_sexy: 0.30,
            ..AdultParts::default()
        };
        assert!(!adult_hides(suggestive_anime));

        // Extreme standalone porn (>= 0.95) still hides even if falcons misses.
        let extreme_porn = AdultParts {
            falcons: 0.04,
            five: 0.97,
            five_hentai: 0.01,
            five_porn: 0.95,
            five_sexy: 0.01,
            ..AdultParts::default()
        };
        assert!(adult_hides(extreme_porn));

        // 384x384 Marqo verifier vetoes a 224x224 false positive when marqo < 0.50.
        let mut vetoed = AdultParts {
            falcons: 0.65,
            five: 0.80,
            five_hentai: 0.05,
            five_porn: 0.70,
            five_sexy: 0.05,
            verifier: Some(0.08),
            ..AdultParts::default()
        };
        assert!(!adult_hides(vetoed));
        // Verifier >= 0.50 confirms the block.
        vetoed.verifier = Some(0.82);
        assert!(adult_hides(vetoed));
    }

    #[test]
    fn modern_marqo_and_freepik_decision_rules() {
        use super::FreepikParts;

        // Clean frame cleared at Stage 1 (Freepik skipped) -> allow.
        assert!(!adult_hides(AdultParts::from_modern(0.14, None)));

        // GTA 6 / beach / swimwear borderline frame: Marqo escalates, Freepik says neutral/low -> allow.
        let gta = AdultParts::from_modern(
            0.62,
            Some(FreepikParts {
                neutral: 0.88,
                low: 0.11,
                medium: 0.008,
                high: 0.002,
            }),
        );
        assert!(!adult_hides(gta));

        // Bikini/swimwear (`low` dominant) -> allow.
        let swimwear = AdultParts::from_modern(
            0.55,
            Some(FreepikParts {
                neutral: 0.10,
                low: 0.82,
                medium: 0.07,
                high: 0.01,
            }),
        );
        assert!(!adult_hides(swimwear));

        // Real explicit porn: Marqo high + Freepik high -> block.
        let porn = AdultParts::from_modern(
            0.94,
            Some(FreepikParts {
                neutral: 0.001,
                low: 0.002,
                medium: 0.017,
                high: 0.980,
            }),
        );
        assert!(adult_hides(porn));

        // Suggestive medium without explicit high stays allowed, including album art.
        let suggestive = AdultParts::from_modern(
            0.68,
            Some(FreepikParts {
                neutral: 0.05,
                low: 0.15,
                medium: 0.75,
                high: 0.05,
            }),
        );
        assert!(!adult_hides(suggestive));

        // Explicit high at the default line still blocks.
        let softcore = AdultParts::from_modern(
            0.68,
            Some(FreepikParts {
                neutral: 0.05,
                low: 0.15,
                medium: 0.25,
                high: 0.55,
            }),
        );
        assert!(adult_hides(softcore));

        // Strong Freepik explicit (>= 0.85) with moderate Marqo (>= 0.35) -> block.
        let freepik_strong = AdultParts::from_modern(
            0.40,
            Some(FreepikParts {
                neutral: 0.01,
                low: 0.02,
                medium: 0.07,
                high: 0.90,
            }),
        );
        assert!(adult_hides(freepik_strong));

        // 2D drawn hentai / Rule 34: Marqo >= 0.90 and Freepik not neutral (< 0.50) -> block.
        let drawn_r34 = AdultParts::from_modern(
            0.95,
            Some(FreepikParts {
                neutral: 0.20,
                low: 0.45,
                medium: 0.30,
                high: 0.05,
            }),
        );
        assert!(adult_hides(drawn_r34));

        // False positive even at marqo=0.92 if Freepik strongly says neutral (0.95) -> allow.
        let freepik_neutral_veto = AdultParts::from_modern(
            0.92,
            Some(FreepikParts {
                neutral: 0.95,
                low: 0.04,
                medium: 0.008,
                high: 0.002,
            }),
        );
        assert!(!adult_hides(freepik_neutral_veto));
    }

    #[test]
    fn modern_reason_identifies_fixed_branches_and_skips() {
        use super::{FreepikParts, ModernReason, modern_reason_at};

        assert_eq!(
            modern_reason_at(0.35_f32.next_down(), None, 0.0, 0.0),
            ModernReason::BelowEscalation,
        );
        assert_eq!(
            modern_reason_at(0.35, None, 0.0, 0.0),
            ModernReason::MissingFreepik,
        );

        let strong = FreepikParts {
            neutral: 0.15,
            high: 0.85,
            ..FreepikParts::default()
        };
        assert_eq!(
            modern_reason_at(0.35, Some(strong), 1.0, 1.0),
            ModernReason::StrongExplicit,
        );
        assert_eq!(
            modern_reason_at(0.35_f32.next_down(), Some(strong), 0.0, 0.0),
            ModernReason::BelowEscalation,
        );

        let mut drawn = FreepikParts {
            neutral: 0.50_f32.next_down(),
            low: 0.50,
            ..FreepikParts::default()
        };
        assert_eq!(
            modern_reason_at(0.90, Some(drawn), 1.0, 1.0),
            ModernReason::Drawn,
        );
        drawn.neutral = 0.50;
        assert_eq!(
            modern_reason_at(0.90, Some(drawn), 1.0, 1.0),
            ModernReason::NoMatch,
        );

        let explicit = FreepikParts {
            neutral: 0.10,
            medium: 0.40,
            high: 0.50,
            ..FreepikParts::default()
        };
        let both_confirmed = modern_reason_at(0.60, Some(explicit), 0.60, 0.50);
        assert_eq!(both_confirmed, ModernReason::ConfirmedHigh);
        assert!(both_confirmed.hides());
        assert_eq!(
            modern_reason_at(0.60, Some(explicit), 0.60, 1.0),
            ModernReason::NoMatch,
        );
        assert_eq!(
            modern_reason_at(0.60_f32.next_down(), Some(explicit), 0.60, 0.50),
            ModernReason::NoMatch,
        );
        let medium_only = FreepikParts {
            neutral: 0.04,
            medium: 0.94,
            high: 0.02,
            ..FreepikParts::default()
        };
        assert_eq!(
            modern_reason_at(0.63, Some(medium_only), 0.50, 0.50),
            ModernReason::NoMatch,
        );
    }

    #[test]
    fn adult_score_is_the_max_of_the_pair() {
        let score = adult_score(&[0.0, 2.0], &[0.0, 0.0, 3.0, 0.0, 0.0], 1, FIVE_IX);
        let smaller = adult_score(&[2.0, 0.0], &[0.0, 0.0, 3.0, 0.0, 0.0], 1, FIVE_IX);
        assert!(score > smaller);
        assert!(score > 0.7);
    }

    #[test]
    fn a_negative_prompt_lowers_the_score() {
        let image = vec![1.0, 0.0];
        let positive = vec![vec![1.0, 0.0]];
        let alone = prompt_score(&image, &positive, &[]);
        let with_neg = prompt_score(&image, &positive, &[vec![1.0, 0.0]]);
        assert!(with_neg < alone);
    }
}
