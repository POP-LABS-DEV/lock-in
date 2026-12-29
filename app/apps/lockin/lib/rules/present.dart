import 'package:flutter/material.dart' hide Flow;
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../platform/capabilities.dart';
import 'days.dart';
import 'pack_options.dart';
import 'save_flow.dart';
import 'save_profile.dart';

final _generatedRuleIdPattern = RegExp(r'^rule-\d+$');

/// True for auto-minted rule ids such as `rule-1796535660529`.
bool isGeneratedRuleId(String value) =>
    _generatedRuleIdPattern.hasMatch(value.trim());

/// Human-readable title for a rule, never falling back to a generated `rule-<digits>` id.
String flowDisplayTitle(Flow flow) {
  final title = flow.title.trim();
  final summary = flow.summary.trim();
  final hasCustomName = title.isNotEmpty && title != summary;
  final resolved = hasCustomName ? title : _autoRuleName(flow);
  if (resolved.isNotEmpty && !isGeneratedRuleId(resolved)) {
    return resolved;
  }
  return 'Rule';
}

RuleCardView ruleCardFromFlow(
  Flow flow,
  PolicyBundle bundle, {
  PermissionBits? permissions,
  bool pending = false,
  String? rearmLabel,
}) {
  final cardTitle = flowDisplayTitle(flow);
  final sentence = flow.summary.isNotEmpty ? flow.summary : flow.title;
  final description = sentence.isNotEmpty && sentence != cardTitle
      ? sentence
      : '';
  return RuleCardView(
    id: flow.id,
    title: cardTitle,
    summary: description,
    enabled: flow.enabled,
    tag: _tag(flow),
    tone: flow.enabled ? _tone(flow) : LockinTone.neutral,
    status: flow.enabled ? null : 'Off',
    night: _night(flow, bundle),
    profileId: flow.profileId,
    details: _details(flow),
    warning: permissions == null ? '' : ruleWarning(flow, permissions),
    pending: pending,
    rearmLabel: rearmLabel,
  );
}

String _autoRuleName(Flow flow) {
  final seen = <String>{};
  final labels = <String>[];
  for (final select in flow.selects) {
    if (isKeywordSelector(select)) continue;
    if (select.extensionId == 'lockin.builtin.detect' &&
        select.kind == 'category') {
      continue;
    }
    final rawLabel = select.label.trim();
    final key = hostTargetKey(select);
    final label =
        rawLabel.isNotEmpty && rawLabel.toLowerCase() != 'block site list'
        ? rawLabel
        : (siteListNames[siteListSlug(
                id: key,
                extensionId: select.extensionId,
              )] ??
              key);
    if (label.isNotEmpty && seen.add(label.toLowerCase())) {
      labels.add(label);
    }
  }
  if (labels.length == 1) return labels.first;
  if (labels.length == 2) return '${labels[0]} & ${labels[1]}';
  if (labels.length > 2) {
    return '${labels[0]}, ${labels[1]} +${labels.length - 2}';
  }
  if (flow.selectMode == SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED) {
    return 'Web Allowlist';
  }
  if (flow.screenWatch) return 'Screen Content';
  if (flow.selects.any(isKeywordSelector)) return 'Keyword Filter';
  if (flow.title.trim().isNotEmpty) return flow.title.trim();
  if (flow.summary.trim().isNotEmpty) return flow.summary.trim();
  if (flow.id.trim().isNotEmpty && !isGeneratedRuleId(flow.id)) {
    return flow.id.trim();
  }
  return 'Rule';
}

/// One missing permission for this rule. Empty when it can run.
///
/// A block can use accessibility or the overlay, so it warns only when both are off.
String ruleWarning(Flow flow, PermissionBits bits) {
  if (_blocks(flow) && !bits.accessibility && !bits.overlay) {
    if (PlatformCapabilities.isIOS) return 'Needs Screen Time.';
    if (PlatformCapabilities.isMacOS) return 'Needs Accessibility.';
    return 'Needs accessibility or draw over other apps.';
  }
  if (_limited(flow) && !bits.usageAccess) {
    if (PlatformCapabilities.isIOS) return 'Needs Screen Time.';
    return 'Needs usage access.';
  }
  if (_hosts(flow) && !bits.vpn) {
    return 'Needs the VPN.';
  }
  if (_hides(flow) && !bits.accessibility) {
    if (PlatformCapabilities.isIOS) return 'Needs Screen Time.';
    return 'Needs accessibility.';
  }
  if (_suspends(flow) && !bits.deviceAdmin) {
    return 'Needs device admin.';
  }
  if (flow.screenWatch && !bits.accessibility) {
    if (PlatformCapabilities.isIOS) return 'Needs Screen Time.';
    if (PlatformCapabilities.isMacOS) {
      return 'Needs Accessibility or Screen Recording.';
    }
    return 'Needs accessibility.';
  }
  return '';
}

/// Profiles whose rules stay off All and Night until the device is unlocked.
Set<String> concealedProfileIds(PolicyBundle bundle) {
  return {
    for (final profile in bundle.profiles)
      if (profile.hideFromAll) profile.id,
  };
}

bool profileConcealed(PolicyBundle bundle, String profileId) {
  if (profileId.isEmpty) return false;
  return bundle.profiles.any(
    (profile) => profile.id == profileId && profile.hideFromAll,
  );
}

/// Rules home filter chips: user-made profiles only, by id.
Map<String, String> profileFilters(PolicyBundle bundle) {
  return {
    for (final profile in bundle.profiles)
      if (profile.kind != ProfileKind.PROFILE_KIND_NIGHT)
        profile.id: profile.title.isEmpty ? profile.id : profile.title,
  };
}

ProfileView profileView(Profile profile, PolicyBundle bundle, {DateTime? now}) {
  final count = bundle.flows
      .where((flow) => flow.profileId == profile.id)
      .length;
  final night = profile.kind == ProfileKind.PROFILE_KIND_NIGHT;
  final windows = profile.active;
  final dayStarts = bundle.hasSettings() ? bundle.settings.dayStartsMinute : 0;
  final String schedule;
  if (profile.summary.isNotEmpty) {
    schedule = profile.summary;
  } else if (windows.isEmpty) {
    schedule = profile.enabled
        ? 'On whenever it is enabled'
        : 'Off until you turn it on';
  } else {
    final window = windows.first;
    final span = isAllDayWindow(window)
        ? (dayStarts == 0
              ? 'all day'
              : 'all day (resets ${minuteLabel(dayStarts)})')
        : '${minuteLabel(window.startMinute)} to ${minuteLabel(window.endMinute)}';
    schedule = '${daySpan(dayIndexes(window.days))}, $span';
  }
  final LockinTone tone;
  final String status;
  if (!profile.enabled) {
    tone = LockinTone.neutral;
    status = 'Off';
  } else if (windows.isEmpty) {
    tone = LockinTone.ok;
    status = 'On';
  } else if (windows.any(
    (window) =>
        _live(window, now ?? DateTime.now(), dayStartsMinute: dayStarts),
  )) {
    tone = LockinTone.ok;
    status = 'On now';
  } else {
    tone = LockinTone.info;
    status = 'Scheduled';
  }
  final IconData icon;
  if (profile.hideFromAll) {
    icon = Icons.lock_outline_rounded;
  } else if (night) {
    icon = Icons.nightlight_outlined;
  } else {
    icon = Icons.layers_outlined;
  }
  final firstWindow = windows.firstOrNull;
  return ProfileView(
    id: profile.id,
    name: profile.title.isEmpty ? profile.id : profile.title,
    status: status,
    tone: tone,
    schedule: schedule,
    rules: count,
    icon: icon,
    enabled: profile.enabled,
    night: night,
    days: firstWindow == null ? const {} : dayIndexes(firstWindow.days),
    startMinute: firstWindow?.startMinute,
    endMinute: firstWindow?.endMinute,
    hidden: profile.hideFromAll,
    deviceScope: codeFromDeviceScope(
      profile.hasDeviceScope() ? profile.deviceScope : null,
    ),
  );
}

bool _live(WeeklyWindow window, DateTime now, {int dayStartsMinute = 0}) {
  final days = dayIndexes(window.days);
  if (isAllDayWindow(window)) {
    final shifted = now.subtract(Duration(minutes: dayStartsMinute));
    final usageWeekday = shifted.weekday - 1;
    return days.isEmpty || days.contains(usageWeekday);
  }
  final today = now.weekday - 1;
  final minute = now.hour * 60 + now.minute;
  final start = window.startMinute;
  final end = window.endMinute;
  if (start < end) {
    return (days.isEmpty || days.contains(today)) &&
        minute >= start &&
        minute < end;
  }
  final yesterday = (today + 6) % 7;
  return ((days.isEmpty || days.contains(today)) && minute >= start) ||
      ((days.isEmpty || days.contains(yesterday)) && minute < end);
}

BlockingView blockingView(PolicyBundle bundle) {
  final flow = bundle.flows
      .where((item) => item.id == blockingDefaultsFlowId)
      .firstOrNull;
  final template = flow == null ? null : draftFromFlow(flow);
  final allowHide = hideSurfaceKinds(bundle).isNotEmpty;
  final raw = template?.action ?? 'launch';
  final actionId = raw == 'hide' && !allowHide ? 'launch' : raw;
  final seconds = template?.pauseSeconds ?? 15;
  final settings = bundle.hasSettings() ? bundle.settings : LockinSettings();
  final warnings = settings.notifications.quotaWarningMinutes;
  return BlockingView(
    pause: template?.pause ?? false,
    buddy: template?.buddy ?? false,
    stopMedia: template?.stopMedia ?? false,
    holdInstalls: _freeze(bundle),
    action: ruleActionTitle(actionId),
    actionId: actionId,
    pauseSeconds: seconds,
    allowHide: allowHide,
    pauseLength: '$seconds seconds',
    reset: settings.dayStartsMinute == 0
        ? 'Midnight'
        : minuteLabel(settings.dayStartsMinute),
    warn: warnings.isEmpty ? 'Off' : '${warnings.first} min left',
    neverLimited: '',
    neverLimitedDetail: '',
    waiting: '',
    buddyTitle: 'Tell your buddy on a breach',
    buddySubtitle: 'Your buddy gets a notice',
    pauseSubtitle: 'A short wait before the app opens',
    holdSubtitle: 'Blocks Play Store, sideload, and adb installs for other apps. Lock-In updates still work. Off by default.',
    note: 'Rules you already made keep their own settings.',
    strikePolicy: bundle.hasApps() && bundle.apps.hasStrikePolicy()
        ? bundle.apps.strikePolicy.deepCopy()
        : null,
  );
}

bool _freeze(PolicyBundle bundle) {
  if (!bundle.hasCommitment() || bundle.commitment.levels.isEmpty) return false;
  final commitment = bundle.commitment;
  final id = commitment.activeLevelId;
  final level = commitment.levels.firstWhere(
    (item) => id.isEmpty || item.id == id,
    orElse: () => commitment.levels.first,
  );
  if (!level.hasProtections() || !level.protections.hasAndroid()) return false;
  return level.protections.android.freezeInstalls;
}

String _tag(Flow flow) {
  if (flow.punishments.isNotEmpty) return 'Flow';
  if (flow.hasRespond() && flow.respond.steps.any((s) => s.hasAlarm())) {
    return 'Alarm';
  }
  if (flow.tags.isNotEmpty) return flow.tags.first;
  if (!flow.hasGate()) return 'Always';
  return switch (flow.gate.whichKind()) {
    Gate_Kind.schedule => 'Scheduled',
    Gate_Kind.quota => 'Limited',
    Gate_Kind.cooldown => 'Cooldown',
    Gate_Kind.signal => 'Gated',
    Gate_Kind.profile => 'Profile',
    _ => 'Rule',
  };
}

LockinTone _tone(Flow flow) {
  if (flow.punishments.isNotEmpty) return LockinTone.info;
  if (flow.hasRespond() && flow.respond.steps.any((s) => s.hasAlarm())) {
    return LockinTone.danger;
  }
  if (!flow.hasGate()) return LockinTone.ok;
  return switch (flow.gate.whichKind()) {
    Gate_Kind.quota => LockinTone.info,
    Gate_Kind.signal => LockinTone.danger,
    _ => LockinTone.accent,
  };
}

bool _night(Flow flow, PolicyBundle bundle) {
  if (flow.tags.any((tag) => tag.toLowerCase() == 'night')) return true;
  final profile = _profile(bundle, flow.profileId);
  if (profile != null && profile.kind == ProfileKind.PROFILE_KIND_NIGHT) {
    return true;
  }
  return bundle.nightPlans.any(
    (plan) => plan.profileId.isNotEmpty && plan.profileId == flow.profileId,
  );
}

Profile? _profile(PolicyBundle bundle, String id) {
  if (id.isEmpty) return null;
  for (final profile in bundle.profiles) {
    if (profile.id == id) return profile;
  }
  return null;
}

bool _blocks(Flow flow) =>
    flow.respond.steps.any((step) => step.hasBlock() || step.hasStopMedia());

bool _hides(Flow flow) =>
    flow.respond.steps.any((step) => step.hasHideSurface());

bool _suspends(Flow flow) =>
    flow.respond.steps.any((step) => step.hasDisplayFilter());

bool _hosts(Flow flow) => flow.selects.any(
  (select) => select.kind == 'host' || select.kind == 'list',
);

bool _limited(Flow flow) {
  if (!flow.hasGate()) return false;
  return _gateHas(flow.gate, Gate_Kind.quota) ||
      _gateHas(flow.gate, Gate_Kind.cooldown);
}

bool _gateHas(Gate gate, Gate_Kind kind) {
  if (gate.whichKind() == kind) return true;
  final children = switch (gate.whichKind()) {
    Gate_Kind.all => gate.all.gates,
    Gate_Kind.any => gate.any.gates,
    _ => const <Gate>[],
  };
  return children.any((child) => _gateHas(child, kind));
}

List<RuleDetail> _details(Flow flow) {
  final base = _gateDetails(flow);
  final extra = <RuleDetail>[];
  final socialEx = flow.exceptions.where(isSocialException).toList();
  if (socialEx.isNotEmpty) {
    final names = socialEx
        .take(2)
        .map((e) => e.label.isNotEmpty ? e.label : e.key)
        .join(', ');
    final more = socialEx.length > 2 ? ' +${socialEx.length - 2}' : '';
    extra.add(
      RuleDetail(
        icon: Icons.verified_user_outlined,
        text: 'Except $names$more',
      ),
    );
  }
  if (_hides(flow)) {
    extra.add(
      const RuleDetail(
        icon: Icons.visibility_off_outlined,
        text: 'Hides elements',
      ),
    );
  } else {
    final redir = flow.respond.steps.where((s) => s.hasRedirect()).firstOrNull;
    if (redir != null && redir.redirect.target.key.isNotEmpty) {
      final dest = redir.redirect.target.label.isNotEmpty
          ? redir.redirect.target.label
          : redir.redirect.target.key;
      extra.add(
        RuleDetail(icon: Icons.alt_route_rounded, text: 'Redirects to $dest'),
      );
    }
  }
  return [...base, ...extra];
}

List<RuleDetail> _gateDetails(Flow flow) {
  if (!flow.hasGate()) {
    return const [RuleDetail(icon: Icons.layers_outlined, text: 'Always on')];
  }
  switch (flow.gate.whichKind()) {
    case Gate_Kind.schedule:
      final windows = flow.gate.schedule.windows;
      if (windows.isEmpty) {
        return const [RuleDetail(icon: Icons.schedule, text: 'On a schedule')];
      }
      final window = windows.first;
      return [
        RuleDetail(
          icon: Icons.nightlight_outlined,
          text:
              '${daySpan(dayIndexes(window.days))}, ${minuteLabel(window.startMinute)} to ${minuteLabel(window.endMinute)}',
        ),
      ];
    case Gate_Kind.quota:
      final q = flow.gate.quota;
      final limit = q.limit.toInt();
      final opens = q.metric == QuotaMetric.QUOTA_METRIC_OPENS;
      final goal = q.direction == QuotaDirection.QUOTA_DIRECTION_NOT_REACHED;
      final unit = opens ? (limit == 1 ? 'open' : 'opens') : 'minutes';
      final span = switch (q.window) {
        QuotaWindow.QUOTA_WINDOW_HOUR => 'an hour',
        QuotaWindow.QUOTA_WINDOW_ROLLING =>
          'per ${q.rollingMinutes > 0 ? q.rollingMinutes : 60}m rolling',
        _ => 'a day',
      };
      return [
        RuleDetail(
          icon: Icons.timelapse,
          text: goal ? 'Goal: $limit $unit $span' : '$limit $unit $span',
        ),
      ];
    case Gate_Kind.cooldown:
      final c = flow.gate.cooldown;
      return [
        RuleDetail(
          icon: Icons.hourglass_bottom_rounded,
          text: '${c.useMinutes}m use, ${c.waitMinutes}m rest',
        ),
      ];
    case Gate_Kind.signal:
      final key = flow.gate.signal.key;
      final name = key.isEmpty ? flow.gate.signal.signalId : key;
      return [
        RuleDetail(
          icon: Icons.lock_outline,
          text: name.isEmpty ? 'Waits for a signal' : 'Waits for $name',
        ),
      ];
    case Gate_Kind.profile:
      final id = flow.gate.profile.profileId;
      return [
        RuleDetail(
          icon: Icons.layers_outlined,
          text: id.isEmpty ? 'While a profile is on' : 'While $id is on',
        ),
      ];
    default:
      return const [
        RuleDetail(icon: Icons.tune, text: 'Has its own condition'),
      ];
  }
}
