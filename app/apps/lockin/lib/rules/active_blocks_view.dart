import 'dart:typed_data';

import 'package:flutter/material.dart' hide Flow;
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'cross_device_apps.dart';
import 'present.dart';

/// Local clock line shared by the row and the protection sentence's time.
String untilLabel(int unixMs) {
  final local = DateTime.fromMillisecondsSinceEpoch(unixMs);
  const days = [
    'Monday',
    'Tuesday',
    'Wednesday',
    'Thursday',
    'Friday',
    'Saturday',
    'Sunday',
  ];
  final hour24 = local.hour;
  final hour = hour24 % 12 == 0 ? 12 : hour24 % 12;
  final mins = local.minute.toString().padLeft(2, '0');
  final suffix = hour24 < 12 ? 'AM' : 'PM';
  return 'Until ${days[local.weekday - 1]} $hour:$mins $suffix';
}

List<ActiveBlockGroupView> activeBlockGroups(
  ActiveBlocks blocks,
  Map<String, String> labels, {
  Map<String, Uint8List> icons = const {},
  Set<String> nsfwHosts = const {},
  Map<String, String> flowTitles = const {},
}) {
  final order = <String>[];
  final groups = <String, List<ActiveBlockEntry>>{};
  final titles = <String, String>{};
  final causes = <String, String>{};
  for (final block in blocks.blocks) {
    groups.putIfAbsent(block.flowId, () {
      order.add(block.flowId);
      return <ActiveBlockEntry>[];
    });
    titles.putIfAbsent(
      block.flowId,
      () => _resolveRuleTitle(block.reason, block.flowId, flowTitles),
    );
    if ((causes[block.flowId] ?? '').isEmpty && block.cause.isNotEmpty) {
      causes[block.flowId] = block.cause;
    }
    final named = block.targetKey.isNotEmpty;
    final title = activeBlockTitle(
      targetKey: block.targetKey,
      rawTitle: block.title,
      labels: labels,
    );
    final isNsfw = _isNsfwTarget(
      key: block.targetKey,
      kind: block.targetKind,
      nsfwHosts: nsfwHosts,
    );
    final icon = targetIconFor(
      kind: block.targetKind,
      id: block.targetKey,
      title: title,
      flowId: block.flowId,
      suspectedNsfw: isNsfw,
    );
    final tone = targetToneFor(
      kind: block.targetKind,
      id: block.targetKey,
      title: title,
      flowId: block.flowId,
      suspectedNsfw: isNsfw,
    );
    groups[block.flowId]!.add(
      ActiveBlockEntry(
        id: '${block.flowId}\u0000${block.targetKey}',
        flowId: block.flowId,
        targetKey: block.targetKey,
        title: title,
        untilLabel: untilLabel(block.untilUnixMs.toInt()),
        untilUnixMs: block.untilUnixMs.toInt(),
        icon: icon,
        tone: tone,
        image: named && !isNsfw ? lookupAppIcon(icons, block.targetKey) : null,
      ),
    );
  }
  return [
    for (final id in order)
      ActiveBlockGroupView(
        flowId: id,
        title: titles[id] ?? id,
        cause: causes[id] ?? '',
        entries: groups[id] ?? const <ActiveBlockEntry>[],
      ),
  ];
}

/// Collects website host keys from live blocks, quotas, upcoming blocks, and
/// dismissed release grants so safe favicons and NSFW gates can be resolved.
Set<String> collectActiveWebsiteHosts(
  ActiveBlocks? blocks,
  Iterable<List<int>> grantBytes,
) {
  final hosts = <String>{};
  void consider(String key, String kind) {
    if (key.isEmpty) return;
    final k = kind.toLowerCase();
    if (k == 'host' ||
        k == 'domain' ||
        k == 'url' ||
        (k.isEmpty && looksLikeWebsiteHost(key))) {
      hosts.add(key);
    }
  }

  if (blocks != null) {
    for (final b in blocks.blocks) {
      consider(b.targetKey, b.targetKind);
    }
    for (final q in blocks.quotas) {
      consider(q.targetKey, q.targetKind);
    }
    for (final u in blocks.upcoming) {
      consider(u.targetKey, u.targetKind);
    }
  }
  for (final bytes in grantBytes) {
    try {
      final grant = Grant.fromBuffer(bytes);
      if (grant.hasScope() &&
          grant.scope.whichKind() == GrantScope_Kind.blockRelease) {
        consider(grant.scope.blockRelease.targetKey, '');
      }
    } catch (_) {}
  }
  return hosts;
}

bool _isNsfwTarget({
  required String key,
  required String kind,
  required Set<String> nsfwHosts,
}) {
  if (key.isEmpty) return false;
  if (nsfwHosts.contains(key)) return true;
  final norm = normalizeWebsiteHost(key);
  if (norm != null && nsfwHosts.contains(norm)) return true;
  final k = kind.toLowerCase();
  if ((k == 'host' ||
          k == 'domain' ||
          k == 'url' ||
          (k.isEmpty && looksLikeWebsiteHost(key))) &&
      isSuspectedNsfwHostLocal(key)) {
    return true;
  }
  return false;
}

/// Open block-release grants, named the same way as the live rows.
List<DismissedBlock> dismissedBlocks(
  Iterable<List<int>> grantBytes,
  Map<String, String> labels,
  Map<String, String> flowTitles, {
  Map<String, Uint8List> icons = const {},
  Set<String> nsfwHosts = const {},
}) {
  final rows = <DismissedBlock>[];
  for (final bytes in grantBytes) {
    final Grant grant;
    try {
      grant = Grant.fromBuffer(bytes);
    } catch (_) {
      continue;
    }
    if (!grant.hasScope() ||
        grant.scope.whichKind() != GrantScope_Kind.blockRelease) {
      continue;
    }
    final release = grant.scope.blockRelease;
    final rule = flowTitles[release.flowId]?.trim() ?? '';
    final named = release.targetKey.isNotEmpty;
    final title = activeBlockTitle(
      targetKey: release.targetKey,
      rawTitle: grant.reason,
      labels: labels,
    );
    final isNsfw = _isNsfwTarget(
      key: release.targetKey,
      kind: '',
      nsfwHosts: nsfwHosts,
    );
    rows.add(
      DismissedBlock(
        grantId: grant.id,
        flowId: release.flowId,
        targetKey: release.targetKey,
        title: title,
        ruleTitle: _resolveRuleTitle(rule, release.flowId, flowTitles),
        untilLabel: untilLabel(grant.endsAtUnixMs.toInt()),
        untilUnixMs: grant.endsAtUnixMs.toInt(),
        icon: targetIconFor(
          id: release.targetKey,
          title: title,
          flowId: release.flowId,
          suspectedNsfw: isNsfw,
        ),
        tone: targetToneFor(
          id: release.targetKey,
          title: title,
          flowId: release.flowId,
          suspectedNsfw: isNsfw,
        ),
        image: named && !isNsfw
            ? lookupAppIcon(icons, release.targetKey)
            : null,
      ),
    );
  }
  return rows;
}

String _clockAmPm(int unixMs) {
  final local = DateTime.fromMillisecondsSinceEpoch(unixMs);
  final hour12 = local.hour % 12 == 0 ? 12 : local.hour % 12;
  final mins = local.minute.toString().padLeft(2, '0');
  final suffix = local.hour < 12 ? 'am' : 'pm';
  return '$hour12:$mins $suffix';
}

String _formatSpanMinutes(int totalMinutes) {
  if (totalMinutes <= 0) return '0m';
  final hours = totalMinutes ~/ 60;
  final mins = totalMinutes % 60;
  if (hours == 0) return '${mins}m';
  if (mins == 0) return '${hours}h';
  return '${hours}h ${mins}m';
}

List<ActiveQuotaRow> activeQuotaRows(
  ActiveBlocks blocks,
  Map<String, String> labels,
  int nowUnixMs, {
  Map<String, Uint8List> icons = const {},
  Set<String> nsfwHosts = const {},
  Map<String, String> flowTitles = const {},
  Map<String, Flow> flows = const {},
}) {
  return [
    for (final quota in blocks.quotas)
      _toQuotaRow(quota, labels, icons, nsfwHosts, flowTitles, flows),
  ];
}

ActiveQuotaRow _toQuotaRow(
  ActiveQuota q,
  Map<String, String> labels,
  Map<String, Uint8List> icons,
  Set<String> nsfwHosts,
  Map<String, String> flowTitles,
  Map<String, Flow> flows,
) {
  final ruleTitle = _resolveRuleTitle(q.ruleTitle, q.flowId, flowTitles);
  final fallbackSel = q.targetKey.isEmpty
      ? _singleLogicalSelector(flows[q.flowId], icons)
      : null;
  final effectiveKey = q.targetKey.isNotEmpty
      ? q.targetKey
      : (fallbackSel?.key ?? '');
  final effectiveKind = q.targetKind.isNotEmpty && q.targetKind != 'rule'
      ? q.targetKind
      : (fallbackSel?.kind ?? q.targetKind);
  final rawTitle = q.title.trim();
  final resolvedRaw = rawTitle.isEmpty || isGeneratedRuleId(rawTitle)
      ? (effectiveKey.isNotEmpty ? (fallbackSel?.label ?? '') : ruleTitle)
      : rawTitle;
  final title = activeBlockTitle(
    targetKey: effectiveKey,
    rawTitle: resolvedRaw,
    labels: labels,
  );
  final isOpens = q.unit == QuotaUnit.QUOTA_UNIT_OPENS;
  late final String remainingLabel;
  late final String usedOfLimitLabel;
  late final double fraction;
  if (isOpens) {
    final rem = q.remainingOpens;
    final lim = q.limitOpens <= 0 ? 1 : q.limitOpens;
    remainingLabel = rem <= 0
        ? 'Limit reached'
        : '$rem ${rem == 1 ? 'open' : 'opens'} left';
    usedOfLimitLabel = '${q.usedOpens} of $lim opens';
    fraction = (rem / lim).clamp(0.0, 1.0);
  } else {
    final remMins = (q.remainingMs.toInt() / 60000).ceil().clamp(0, 100000);
    final usedMins = (q.usedMs.toInt() / 60000).floor().clamp(0, 100000);
    final limMins = (q.limitMs.toInt() / 60000).round().clamp(1, 100000);
    remainingLabel = remMins <= 0
        ? 'Limit reached'
        : '${_formatSpanMinutes(remMins)} left';
    usedOfLimitLabel =
        '${_formatSpanMinutes(usedMins)} of ${_formatSpanMinutes(limMins)}';
    fraction =
        (q.remainingMs.toInt() /
                (q.limitMs.toInt() <= 0 ? 1 : q.limitMs.toInt()))
            .clamp(0.0, 1.0);
  }
  final resetsAt = q.resetsAtUnixMs.toInt();
  final resetLabel = resetsAt > 0
      ? 'Resets at ${_clockAmPm(resetsAt)}'
      : (q.windowLabel.isEmpty ? 'Rolling' : q.windowLabel);
  final isNsfw = _isNsfwTarget(
    key: effectiveKey,
    kind: effectiveKind,
    nsfwHosts: nsfwHosts,
  );
  return ActiveQuotaRow(
    flowId: q.flowId,
    targetKey: effectiveKey,
    title: title,
    ruleTitle: ruleTitle,
    remainingLabel: remainingLabel,
    usedOfLimitLabel: usedOfLimitLabel,
    resetLabel: resetLabel,
    fractionRemaining: fraction,
    countsMedia: q.countsMedia,
    windowLabel: q.windowLabel.isEmpty ? 'Daily' : q.windowLabel,
    icon: effectiveKey.isNotEmpty || effectiveKind.isNotEmpty
        ? targetIconFor(
            kind: effectiveKind,
            id: effectiveKey,
            title: title,
            flowId: q.flowId,
            suspectedNsfw: isNsfw,
          )
        : Icons.timer_outlined,
    tone: targetToneFor(
      kind: effectiveKind,
      id: effectiveKey,
      title: title,
      flowId: q.flowId,
      suspectedNsfw: isNsfw,
    ),
    image: effectiveKey.isNotEmpty && !isNsfw
        ? lookupAppIcon(icons, effectiveKey)
        : null,
  );
}

List<UpcomingBlockRow> upcomingBlockRows(
  ActiveBlocks blocks,
  Map<String, String> labels,
  int nowUnixMs, {
  Map<String, Uint8List> icons = const {},
  Set<String> nsfwHosts = const {},
  Map<String, String> flowTitles = const {},
  Map<String, Flow> flows = const {},
}) {
  return [
    for (final item in blocks.upcoming)
      _toUpcomingRow(
        item,
        labels,
        nowUnixMs,
        icons,
        nsfwHosts,
        flowTitles,
        flows,
      ),
  ];
}

UpcomingBlockRow _toUpcomingRow(
  UpcomingBlock item,
  Map<String, String> labels,
  int nowUnixMs,
  Map<String, Uint8List> icons,
  Set<String> nsfwHosts,
  Map<String, String> flowTitles,
  Map<String, Flow> flows,
) {
  final startsAt = item.startsAtUnixMs.toInt();
  final endsAt = item.endsAtUnixMs.toInt();
  final deltaMins = ((startsAt - nowUnixMs) / 60000).ceil().clamp(1, 720);
  final startsIn = 'In ${_formatSpanMinutes(deltaMins)}';
  final isNight = item.kind == 'night';
  final ruleTitle = isNight
      ? (item.ruleTitle.trim().isEmpty ? 'Night Contract' : item.ruleTitle)
      : _resolveRuleTitle(item.ruleTitle, item.flowId, flowTitles);
  final fallbackSel = !isNight && item.targetKey.isEmpty
      ? _singleLogicalSelector(flows[item.flowId], icons)
      : null;
  final effectiveKey = item.targetKey.isNotEmpty
      ? item.targetKey
      : (fallbackSel?.key ?? '');
  final effectiveKind = item.targetKind.isNotEmpty && item.targetKind != 'rule'
      ? item.targetKind
      : (fallbackSel?.kind ?? item.targetKind);
  final rawTitle = item.title.trim();
  final resolvedRaw = rawTitle.isEmpty || isGeneratedRuleId(rawTitle)
      ? (effectiveKey.isNotEmpty ? (fallbackSel?.label ?? '') : ruleTitle)
      : rawTitle;
  final title = isNight
      ? ruleTitle
      : activeBlockTitle(
          targetKey: effectiveKey,
          rawTitle: resolvedRaw,
          labels: labels,
        );
  final window = endsAt > startsAt
      ? '${_clockAmPm(startsAt)} – ${_clockAmPm(endsAt)}'
      : 'Starts ${_clockAmPm(startsAt)}';
  final isNsfw = _isNsfwTarget(
    key: effectiveKey,
    kind: effectiveKind,
    nsfwHosts: nsfwHosts,
  );
  return UpcomingBlockRow(
    flowId: item.flowId,
    targetKey: effectiveKey,
    title: title,
    ruleTitle: ruleTitle,
    startsAtUnixMs: startsAt,
    endsAtUnixMs: endsAt,
    startsInLabel: startsIn,
    windowLabel: window,
    isNight: isNight,
    icon: isNight
        ? Icons.nightlight_outlined
        : effectiveKey.isNotEmpty || effectiveKind.isNotEmpty
        ? targetIconFor(
            kind: effectiveKind,
            id: effectiveKey,
            title: title,
            flowId: item.flowId,
            suspectedNsfw: isNsfw,
          )
        : Icons.schedule_rounded,
    tone: isNight
        ? LockinTone.info
        : targetToneFor(
            kind: effectiveKind,
            id: effectiveKey,
            title: title,
            flowId: item.flowId,
            suspectedNsfw: isNsfw,
          ),
    image: !isNight && effectiveKey.isNotEmpty && !isNsfw
        ? lookupAppIcon(icons, effectiveKey)
        : null,
    approachProgress: (1.0 - deltaMins / 720.0).clamp(0.08, 1.0),
  );
}

String _resolveRuleTitle(
  String raw,
  String flowId,
  Map<String, String> flowTitles,
) {
  final trimmed = raw.trim();
  if (trimmed.isNotEmpty && !isGeneratedRuleId(trimmed)) return trimmed;
  final fromFlow = flowTitles[flowId]?.trim() ?? '';
  if (fromFlow.isNotEmpty && !isGeneratedRuleId(fromFlow)) return fromFlow;
  final id = flowId.trim();
  if (id.isNotEmpty && !isGeneratedRuleId(id)) return id;
  return 'Rule';
}

const _concreteKinds = {'app', 'host', 'domain', 'url', 'list', 'app_list'};

SelectorRef? _singleLogicalSelector(Flow? flow, Map<String, Uint8List> icons) {
  if (flow == null) return null;
  if (flow.selects.any((s) => s.kind == 'surface' || s.kind == 'category')) {
    return null;
  }
  final concrete = [
    for (final s in flow.selects)
      if (_concreteKinds.contains(s.kind) && s.key.trim().isNotEmpty) s,
  ];
  if (concrete.isEmpty) return null;
  if (concrete.length == 1) return concrete.first;
  final firstLabel = concrete.first.label.trim();
  if (firstLabel.isEmpty || firstLabel.toLowerCase() == 'block site list') {
    return null;
  }
  if (!concrete.every(
    (s) => s.label.trim().toLowerCase() == firstLabel.toLowerCase(),
  )) {
    return null;
  }
  for (final s in concrete) {
    if (s.kind == 'app' && icons.containsKey(s.key)) return s;
  }
  for (final s in concrete) {
    if (s.kind == 'app' && lookupAppIcon(icons, s.key) != null) return s;
  }
  for (final s in concrete) {
    if (s.kind == 'app') return s;
  }
  return concrete.first;
}
