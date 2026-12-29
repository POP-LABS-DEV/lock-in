import 'package:lockin_proto/lockin_proto.dart';

import 'minute_label.dart';
import 'rule_draft.dart';
import 'rule_target.dart';

/// One line of what a drafted rule actually does.
class DraftFact {
  const DraftFact(this.label, this.value);

  final String label;
  final String value;
}

/// Apps, the limit or window, and the action. The title alone does not say this.
List<DraftFact> draftFacts(RuleDraft draft) {
  final facts = <DraftFact>[
    if (draft.targets.isNotEmpty)
      DraftFact('Apps', draft.targets.map(_targetLine).join('\n')),
    DraftFact('When', _whenLine(draft)),
    DraftFact('Action', _actionLine(draft)),
  ];
  return facts;
}

String _targetLine(RuleTarget target) {
  final id = target.package.trim();
  final name = target.name.trim().isEmpty ? id : target.name.trim();
  if (id.isNotEmpty && id != name) return '$name · $id';
  return '$name · ${_kindLabel(target.kind)}';
}

String _kindLabel(String kind) {
  return switch (kind) {
    'host' => 'Website',
    'app_list' => 'App list',
    'list' => 'Site list',
    _ => 'App',
  };
}

String _whenLine(RuleDraft draft) {
  return switch (draft.when) {
    1 => '${minuteLabel(draft.startMinute)} – ${minuteLabel(draft.endMinute)}',
    2 =>
      draft.quotaMetric == QuotaMetric.QUOTA_METRIC_OPENS
          ? 'After ${draft.limitMinutes} opens today'
          : 'After ${draft.limitMinutes} minutes today',
    3 =>
      '${draft.useMinutes} minutes on, then ${draft.restMinutes} minutes off',
    _ => 'Always',
  };
}

String _actionLine(RuleDraft draft) {
  final verb = switch (draft.action) {
    'close' => 'Close the app',
    'suspend' => 'Suspend the app',
    'redirect' =>
      draft.redirectName.trim().isEmpty
          ? 'Open another app'
          : 'Open ${draft.redirectName.trim()}',
    'notify' => 'Warn',
    'hide' => 'Hide it',
    _ => 'Block the screen',
  };
  if (draft.lockoutRestOfDay) return '$verb. Stays for the rest of the day.';
  if (draft.lockoutMinutes > 0) {
    return '$verb. Stays for ${draft.lockoutMinutes} minutes.';
  }
  return verb;
}
