import 'minute_label.dart';
import 'rule_target.dart';

/// When the clause applies. A ring waits. A quiet hold keeps the alarm from ringing.
enum AlarmRole { ringWhen, quietWhile }

/// What the clause checks. A window on [AlarmRole.ringWhen] is the active window.
enum AlarmClauseKind { window, signalDone, quotaReached, appOpen, profile }

enum AlarmQuotaMetric { minutes, opens }

/// One bool signal the alarm editor can offer.
class AlarmSignalChoice {
  const AlarmSignalChoice({
    required this.extensionId,
    required this.id,
    required this.label,
  });

  final String extensionId;
  final String id;
  final String label;
}

/// One condition on an alarm. Profile lines keep [profileId] and show [profileLabel].
class AlarmClauseDraft {
  const AlarmClauseDraft({
    required this.role,
    required this.kind,
    this.days = const {0, 1, 2, 3, 4, 5, 6},
    this.minutes = 30,
    this.startMinute = 8 * 60,
    this.endMinute = 22 * 60,
    this.metric = AlarmQuotaMetric.minutes,
    this.signalExtensionId = '',
    this.signalId = '',
    this.signalLabel = '',
    this.profileId = '',
    this.profileLabel = '',
    this.targets = const [],
  });

  final AlarmRole role;
  final AlarmClauseKind kind;
  final Set<int> days;
  final int minutes;
  final int startMinute;
  final int endMinute;
  final AlarmQuotaMetric metric;
  final String signalExtensionId;
  final String signalId;
  final String signalLabel;
  final String profileId;
  final String profileLabel;
  final List<RuleTarget> targets;

  AlarmClauseDraft copyWith({
    Set<int>? days,
    int? minutes,
    int? startMinute,
    int? endMinute,
    AlarmQuotaMetric? metric,
    String? signalExtensionId,
    String? signalId,
    String? signalLabel,
    String? profileId,
    String? profileLabel,
    List<RuleTarget>? targets,
  }) {
    return AlarmClauseDraft(
      role: role,
      kind: kind,
      days: days ?? this.days,
      minutes: minutes ?? this.minutes,
      startMinute: startMinute ?? this.startMinute,
      endMinute: endMinute ?? this.endMinute,
      metric: metric ?? this.metric,
      signalExtensionId: signalExtensionId ?? this.signalExtensionId,
      signalId: signalId ?? this.signalId,
      signalLabel: signalLabel ?? this.signalLabel,
      profileId: profileId ?? this.profileId,
      profileLabel: profileLabel ?? this.profileLabel,
      targets: targets ?? this.targets,
    );
  }
}

/// One sound in the user's library. The copy lives in the app's private store,
/// so deleting the picked file cannot bypass the alarm. The alarm stores the
/// [uuid], never a path or a content URI.
class AlarmSoundChoice {
  const AlarmSoundChoice({required this.uuid, required this.name});

  final String uuid;
  final String name;
}

/// One alarm the editor can change.
class AlarmDraft {
  const AlarmDraft({
    required this.id,
    this.title = '',
    this.body = '',
    this.intervalMinutes = 5,
    this.window = false,
    this.days = const {0, 1, 2, 3, 4},
    this.startMinute = 8 * 60,
    this.endMinute = 22 * 60,
    this.soundId = '',
    this.volumePercent = 100,
    this.clauses = const [],
    this.enabled = true,
  });

  final String id;
  final String title;
  final String body;
  final int intervalMinutes;
  final bool window;
  final Set<int> days;
  final int startMinute;
  final int endMinute;
  final String soundId;

  /// 10 to 100. The ring plays at this percent of full alarm volume.
  final int volumePercent;
  final List<AlarmClauseDraft> clauses;

  /// Unset on a saved plan is on. The editor keeps this and does not show a switch.
  final bool enabled;
}

/// One task per alarm. The first stop gate wins and quiet clauses keep one of
/// each kind, so a plan saved before this rule cannot carry a second task.
List<AlarmClauseDraft> alarmClausesForSave(List<AlarmClauseDraft> clauses) {
  final stops = clauses.where((clause) => clause.role == AlarmRole.ringWhen);
  final quiets = <AlarmClauseKind, AlarmClauseDraft>{};
  for (final clause in clauses) {
    if (clause.role == AlarmRole.quietWhile) {
      quiets.putIfAbsent(clause.kind, () => clause);
    }
  }
  return [?stops.isEmpty ? null : stops.first, ...quiets.values];
}

String alarmClauseSentence(AlarmClauseDraft clause, {bool usageAccess = true}) {
  switch (clause.kind) {
    case AlarmClauseKind.window:
      if (clause.role == AlarmRole.ringWhen) return '';
      return 'Stops ${minuteLabel(clause.startMinute)} to ${minuteLabel(clause.endMinute)}.';
    case AlarmClauseKind.signalDone:
      final label = clause.signalLabel.isEmpty
          ? 'that signal'
          : clause.signalLabel;
      return 'Rings until $label is done.';
    case AlarmClauseKind.quotaReached:
      if (!usageAccess) return 'Usage access is off.';
      final app = _appNames(clause.targets);
      final name = app.isEmpty ? 'an app' : app;
      if (clause.metric == AlarmQuotaMetric.opens) {
        final unit = clause.minutes == 1 ? 'open' : 'opens';
        return 'Rings until ${clause.minutes} $unit of $name today.';
      }
      final unit = clause.minutes == 1 ? 'minute' : 'minutes';
      return 'Rings until ${clause.minutes} $unit of $name today.';
    case AlarmClauseKind.appOpen:
      final app = _appNames(clause.targets);
      final name = app.isEmpty ? 'an app' : app;
      final verb = clause.targets.length == 1 ? 'is' : 'are';
      return 'Stays quiet while $name $verb open.';
    case AlarmClauseKind.profile:
      final title = clause.profileLabel.isEmpty
          ? 'Untitled profile'
          : clause.profileLabel;
      return 'Stops while $title is on.';
  }
}

String alarmClauseLine(AlarmDraft draft, {bool usageAccess = true}) {
  final lines = [
    for (final clause in draft.clauses)
      alarmClauseSentence(clause, usageAccess: usageAccess),
  ].where((line) => line.isNotEmpty);
  if (lines.isEmpty) return 'Keeps ringing until you remove it.';
  return lines.join(' ');
}

String _appNames(List<RuleTarget> targets) {
  final names = [
    for (final target in targets)
      if (target.name.isNotEmpty)
        target.name
      else if (target.package.isNotEmpty)
        target.package,
  ];
  if (names.isEmpty) return '';
  if (names.length == 1) return names.first;
  if (names.length == 2) return '${names[0]} and ${names[1]}';
  return '${names.take(names.length - 1).join(', ')}, and ${names.last}';
}
