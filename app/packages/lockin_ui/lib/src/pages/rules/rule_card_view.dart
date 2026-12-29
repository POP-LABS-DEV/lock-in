import '../../colors.dart';
import '../../rule_card.dart';

/// One rule card. Usage stays empty when the bundle has no usage.
class RuleCardView {
  const RuleCardView({
    required this.id,
    required this.title,
    this.summary = '',
    this.enabled = true,
    this.tag = '',
    this.tone = LockinTone.accent,
    this.status,
    this.details = const [],
    this.night = false,
    this.meter,
    this.meterLabel,
    this.meterTrailing,
    this.profileId = '',
    this.warning = '',
    this.pending = false,
    this.rearmLabel,
  });

  final String id;

  /// Profile the rule belongs to. Rules home filters by it.
  final String profileId;
  final String title;
  final String summary;
  final bool enabled;
  final String tag;
  final LockinTone tone;
  final String? status;
  final List<RuleDetail> details;
  final bool night;
  final double? meter;
  final String? meterLabel;
  final String? meterTrailing;

  /// One missing permission. Empty when the rule can run.
  final String warning;

  /// A protected change for this rule is still waiting.
  final bool pending;

  /// Scheduled auto-rearm badge when paused, e.g. "Rearms in 45m".
  final String? rearmLabel;
}
