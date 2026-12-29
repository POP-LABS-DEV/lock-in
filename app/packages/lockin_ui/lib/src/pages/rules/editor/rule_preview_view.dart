/// Pure UI view model and request contract for rule preview, what-if, and replay.
enum PreviewVerdict { blocks, allows, held, incomplete, unknownUsage }

/// Tabs inside the interactive preview sheet.
enum PreviewTab { now, whatIf, replay }

/// Request issued by the preview sheet to evaluate the current draft.
sealed class PreviewRequest {
  const PreviewRequest();
}

/// Evaluates whether the rule would fire right now for [appId].
final class PreviewNowRequest extends PreviewRequest {
  const PreviewNowRequest(this.appId);

  final String appId;
}

/// Evaluates hypothetical usage of [appId] for [minutes].
final class PreviewWhatIfRequest extends PreviewRequest {
  const PreviewWhatIfRequest({
    required this.appId,
    required this.minutes,
    this.alreadyUsedMinutes,
  });

  final String appId;
  final int minutes;
  final int? alreadyUsedMinutes;
}

/// Replays real recorded activity for [day].
final class PreviewReplayRequest extends PreviewRequest {
  const PreviewReplayRequest(this.day);

  final DateTime day;
}

/// Timestamped rule evaluation event in a simulation or replay trace.
class PreviewEvent {
  const PreviewEvent({
    required this.at,
    required this.appLabel,
    required this.effect,
    required this.verdict,
  });

  final DateTime at;
  final String appLabel;
  final String effect;
  final PreviewVerdict verdict;
}

/// Foreground usage span plotted along the 24-hour preview timeline.
class PreviewUsageSpan {
  const PreviewUsageSpan({
    required this.start,
    required this.length,
    required this.appLabel,
    this.blocked = false,
  });

  final DateTime start;
  final Duration length;
  final String appLabel;
  final bool blocked;
}

/// Comparison between the edited draft and the currently saved rule.
class PreviewDiff {
  const PreviewDiff({
    required this.draftBlocks,
    required this.draftBlockedMinutes,
    required this.savedBlocks,
    required this.savedBlockedMinutes,
  });

  final int draftBlocks;
  final int draftBlockedMinutes;
  final int savedBlocks;
  final int savedBlockedMinutes;

  bool get hasDifference =>
      draftBlocks != savedBlocks || draftBlockedMinutes != savedBlockedMinutes;
}

/// Pure view model rendered by the preview strip and preview sheet.
class RulePreviewView {
  const RulePreviewView({
    required this.verdict,
    required this.headline,
    this.nextBoundary,
    this.effects = const [],
    this.diagnostics = const [],
    this.events = const [],
    this.spans = const [],
    this.provenance,
    this.diff,
    this.quotaLimitMinutes,
    this.scheduleWindows = const [],
  });

  final PreviewVerdict verdict;
  final String headline;
  final String? nextBoundary;
  final List<String> effects;
  final List<String> diagnostics;
  final List<PreviewEvent> events;
  final List<PreviewUsageSpan> spans;
  final String? provenance;
  final PreviewDiff? diff;
  final int? quotaLimitMinutes;
  final List<(int startMinute, int endMinute)> scheduleWindows;
}
