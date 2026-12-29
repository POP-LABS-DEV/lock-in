part of 'rule_assistant_edits.dart';

void _checkMeaning(
  AssistFlowEdit_Change kind,
  Flow before,
  Flow after,
  BasicTargetItem? target,
  bool adding,
) {
  if (target != null) {
    int count(Flow f) => f.selects
        .where((s) => _targetMatches(s.kind, hostTargetKey(s), target))
        .length;
    if (count(before) != (adding ? 0 : 1) || count(after) != (adding ? 1 : 0)) {
      _ambiguous();
    }
  } else if (kind == AssistFlowEdit_Change.schedule ||
      kind == AssistFlowEdit_Change.quotaMinutes) {
    if (before.gate == after.gate &&
        _same(before.punishments, after.punishments)) {
      _invalid('That condition is not used by the rule.');
    }
  } else if (kind == AssistFlowEdit_Change.action &&
      before.respond == after.respond &&
      _same(
        before.punishments.map((b) => b.respond).toList(),
        after.punishments.map((b) => b.respond).toList(),
      )) {
    _ambiguous();
  }
}

/// Patch fields that actually changed in the editor's compiler. The baseline
/// compiler may normalize absent defaults or omit fields its model cannot
/// represent; those compiler artifacts must not replace the canonical data.
void _mergeFlow(Flow out, Flow before, Flow after) {
  final branches = out.punishments;
  final hasBranches = branches.isNotEmpty;
  final mirrored = hasBranches && out.respond == branches.first.respond;
  final synthetic =
      !hasBranches &&
      before.punishments.length == 1 &&
      after.punishments.length == 1 &&
      (after.punishments.single.deepCopy()
            ..respond = before.punishments.single.respond
            ..title = before.punishments.single.title) ==
          before.punishments.single;
  if (before.title != after.title && out.title.isEmpty) out.title = after.title;
  if (before.summary != after.summary &&
      (out.summary.isEmpty || out.summary == before.summary)) {
    out.summary = after.summary;
  }
  _mergeMessage(
    out,
    before,
    after,
    skip: {
      'id',
      'flowLayoutJson',
      'summary',
      if (out.title == after.title) 'title',
      if (synthetic) 'punishments',
      if (hasBranches && !mirrored) 'respond',
    },
  );
  if (before.flowLayoutJson != after.flowLayoutJson) {
    final oldLayout = out.flowLayoutJson;
    out.flowLayoutJson = oldLayout.isEmpty || before.flowLayoutJson.isEmpty
        ? after.flowLayoutJson
        : _patchLayout(oldLayout, before.flowLayoutJson, after.flowLayoutJson);
  }
}

void _mergeMessage(
  GeneratedMessage out,
  GeneratedMessage before,
  GeneratedMessage after, {
  Set<String> skip = const {},
}) {
  if (out is QuotaGate &&
      before is QuotaGate &&
      after is QuotaGate &&
      before.limit != after.limit &&
      _quotaShape(out) != _quotaShape(before)) {
    _ambiguous();
  }
  if (out is WeeklyWindow &&
      before is WeeklyWindow &&
      (out.startMinute != before.startMinute ||
          out.endMinute != before.endMinute ||
          !_same(_weeklyDays(out.days), _weeklyDays(before.days)))) {
    _ambiguous();
  }
  if (out is BlockAction &&
      before is BlockAction &&
      after is BlockAction &&
      before.dismiss != after.dismiss &&
      out.suspendPackage != before.suspendPackage) {
    _ambiguous();
  }
  final oneofs = before.info_.oneofs;
  for (final group in oneofs.values.toSet()) {
    final tags = oneofs.keys.where((tag) => oneofs[tag] == group);
    final old = tags.where(before.hasField).firstOrNull;
    final next = tags.where(after.hasField).firstOrNull;
    if (old != next && tags.where(out.hasField).firstOrNull != old) {
      _ambiguous();
    }
  }
  final fields = before.info_.fieldInfo.values;
  // Remove an old oneof member before assigning its replacement.
  for (final field in [
    ...fields.where((f) => !after.hasField(f.tagNumber)),
    ...fields.where((f) => after.hasField(f.tagNumber)),
  ]) {
    if (skip.contains(field.name)) continue;
    final tag = field.tagNumber;
    final old = before.getField(tag) as Object?;
    final next = after.getField(tag) as Object?;
    final had = before.hasField(tag);
    final has = after.hasField(tag);
    if (had == has && _same(old, next)) continue;
    final current = out.getField(tag) as Object?;
    if (old is List && next is List && current is List) {
      _mergeList(current, old, next);
    } else if (had &&
        has &&
        current is GeneratedMessage &&
        old is GeneratedMessage &&
        next is GeneratedMessage &&
        out.hasField(tag)) {
      _mergeMessage(current, old, next);
    } else {
      if (!_same(current, old)) _ambiguous();
      if (has && next != null) {
        out.setField(tag, _copy(next));
      } else {
        out.clearField(tag);
      }
    }
  }
}

(bool, bool, int, int, bool, bool) _quotaShape(QuotaGate q) => (
  q.metric == QuotaMetric.QUOTA_METRIC_OPENS,
  q.direction == QuotaDirection.QUOTA_DIRECTION_NOT_REACHED,
  q.window == QuotaWindow.QUOTA_WINDOW_UNSPECIFIED
      ? QuotaWindow.QUOTA_WINDOW_DAY.value
      : q.window.value,
  q.window == QuotaWindow.QUOTA_WINDOW_ROLLING ? q.rollingMinutes : 0,
  q.countMedia,
  q.pool == QuotaPool.QUOTA_POOL_PER_TARGET,
);

Set<int> _weeklyDays(Iterable<DayOfWeek> days) =>
    days.isEmpty ? _allDays : dayIndexes(days);

Object _copy(Object x) => x is GeneratedMessage ? x.deepCopy() : x;

Object? _key(Object? value) => switch (value) {
  final SelectorRef s => (
    s.extensionId.isEmpty && s.kind == 'app'
        ? _apps
        : s.extensionId.isEmpty && s.kind == 'host'
        ? _web
        : s.extensionId,
    s.kind,
    s.kind == 'host' ? hostTargetKey(s).toLowerCase() : s.key,
  ),
  final PunishmentBranch b when b.id.isNotEmpty => b.id,
  _ => null,
};

void _mergeList(List<dynamic> out, List<dynamic> before, List<dynamic> after) {
  if (_same(before, after)) return;
  if ([...before, ...after].every((item) => _key(item) != null)) {
    final oldKeys = before.map(_key).toList();
    final newKeys = after.map(_key).toList();
    if (oldKeys.toSet().length != oldKeys.length ||
        newKeys.toSet().length != newKeys.length) {
      _ambiguous();
    }
    final common = oldKeys.where(newKeys.contains).toList();
    if (!_same(common, newKeys.where(oldKeys.contains).toList())) _ambiguous();
    for (var i = 0; i < before.length; i++) {
      final key = oldKeys[i];
      final j = newKeys.indexOf(key);
      if (j >= 0 && _same(before[i], after[j])) continue;
      final indexes = [
        for (var k = 0; k < out.length; k++)
          if (_key(out[k]) == key) k,
      ];
      if (indexes.length != 1) _ambiguous();
      final k = indexes.single;
      if (j < 0) {
        out.removeAt(k);
      } else {
        _mergeMessage(
          out[k] as GeneratedMessage,
          before[i] as GeneratedMessage,
          after[j] as GeneratedMessage,
        );
      }
    }
    for (var i = 0; i < after.length; i++) {
      final key = newKeys[i];
      if (oldKeys.contains(key)) continue;
      if (out.any((item) => _key(item) == key)) _ambiguous();
      final next = newKeys.skip(i + 1).firstOrNull;
      final index = next == null
          ? -1
          : out.indexWhere((item) => _key(item) == next);
      out.insert(index < 0 ? out.length : index, _copy(after[i] as Object));
    }
  } else if (before.length == after.length &&
      after.length == out.length &&
      before.every((item) => item is GeneratedMessage) &&
      after.every((item) => item is GeneratedMessage)) {
    for (var i = 0; i < before.length; i++) {
      if (_same(before[i], after[i])) continue;
      _mergeMessage(
        out[i] as GeneratedMessage,
        before[i] as GeneratedMessage,
        after[i] as GeneratedMessage,
      );
    }
  } else {
    final compatibleDays =
        before.isNotEmpty &&
        before.every((d) => d is DayOfWeek) &&
        out.every((d) => d is DayOfWeek) &&
        _same(
          _weeklyDays(out.cast<DayOfWeek>()),
          _weeklyDays(before.cast<DayOfWeek>()),
        );
    if (!_same(out, before) && !compatibleDays) _ambiguous();
    out.clear();
    for (final item in after) {
      out.add(_copy(item as Object));
    }
  }
}

bool _same(Object? a, Object? b) {
  if (a is List && b is List) {
    return a.length == b.length &&
        Iterable<int>.generate(a.length).every((i) => _same(a[i], b[i]));
  }
  if (a is Map && b is Map) {
    return a.length == b.length &&
        a.keys.every((key) => b.containsKey(key) && _same(a[key], b[key]));
  }
  if (a is Set && b is Set) return a.length == b.length && a.containsAll(b);
  return a == b;
}

String _patchLayout(String raw, String before, String after) {
  Object? patch(Object? out, Object? old, Object? next) {
    if (_same(old, next)) return out;
    if (out is Map && old is Map && next is Map) {
      final result = Map<Object?, Object?>.of(out);
      for (final key in {...old.keys, ...next.keys}) {
        if (_same(old[key], next[key])) continue;
        if (!next.containsKey(key)) {
          result.remove(key);
        } else {
          result[key] = patch(out[key], old[key], next[key]);
        }
      }
      return result;
    }
    if (out is List &&
        old is List &&
        next is List &&
        [...old, ...next].isNotEmpty &&
        [
          ...old,
          ...next,
        ].every((item) => item is Map && item['id'] is String)) {
      return [
        for (final item in next.whereType<Map<Object?, Object?>>())
          patch(
            out
                .whereType<Map<Object?, Object?>>()
                .where((m) => m['id'] == item['id'])
                .firstOrNull,
            old
                .whereType<Map<Object?, Object?>>()
                .where((m) => m['id'] == item['id'])
                .firstOrNull,
            item,
          ),
        ...out.where(
          (item) =>
              item is! Map ||
              !old.whereType<Map<Object?, Object?>>().any(
                (m) => m['id'] == item['id'],
              ),
        ),
      ];
    }
    return next;
  }

  final layout = jsonDecode(raw);
  if (layout is! Map || layout['v'] != 2) _ambiguous();
  return jsonEncode(patch(layout, jsonDecode(before), jsonDecode(after)));
}
