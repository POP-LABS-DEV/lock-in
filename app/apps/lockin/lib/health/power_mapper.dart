import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/device_repo.dart';

int windowHoursFor(PowerWindowOption option) {
  return switch (option) {
    PowerWindowOption.hour1 => 1,
    PowerWindowOption.hours24 => 24,
    PowerWindowOption.days7 => 168,
  };
}

PowerWindowOption windowOptionFromProto(PowerWindow window) {
  return switch (window) {
    PowerWindow.POWER_WINDOW_HOUR_1 => PowerWindowOption.hour1,
    PowerWindow.POWER_WINDOW_DAYS_7 => PowerWindowOption.days7,
    _ => PowerWindowOption.hours24,
  };
}

BatterySummaryView batterySummaryFromSnapshot(PowerSnapshot snapshot) {
  final overall = snapshot.overall;
  final share = formatSharePct(overall.batterySharePct);
  final cpu = formatCpuDuration(overall.cpuMs.toInt());
  final mah = formatMah(overall.estimatedMah);
  final openOpts = snapshot.optimizations.where((o) => !o.applied).length;
  return BatterySummaryView(
    shareLabel: share,
    detailLabel: '$mah · $cpu CPU (24h)',
    impactLabel: impactLabel(overall.impactLevel),
    tone: impactTone(overall.impactLevel),
    suggestionCount: openOpts,
  );
}

BatteryScreenView batteryViewFromSnapshot(
  PowerSnapshot snapshot, {
  required PowerWindowOption requestedWindow,
  bool? isDesktop,
}) {
  final desktop =
      isDesktop ??
      (defaultTargetPlatform == TargetPlatform.linux ||
          defaultTargetPlatform == TargetPlatform.macOS ||
          defaultTargetPlatform == TargetPlatform.windows);
  final overall = snapshot.overall;
  final buckets = snapshot.buckets;
  final timeline = _buildTimeline(buckets, requestedWindow);
  final slices = _buildFeatureSlices(snapshot.features);

  final extensions = snapshot.extensions
      .map((r) => _mapResource(r, buckets, requestedWindow))
      .toList();
  final features = snapshot.features
      .map((r) => _mapResource(r, buckets, requestedWindow))
      .toList();
  final rules = snapshot.rules
      .map((r) => _mapResource(r, buckets, requestedWindow))
      .toList();

  final topDriver = features.isNotEmpty
      ? features.first.title
      : (extensions.isNotEmpty ? extensions.first.title : 'Idle');

  final openOpts = snapshot.optimizations.where((o) => !o.applied).toList();
  final savingsPct = openOpts
      .fold<int>(0, (sum, o) => sum + o.estimatedSavingsPct)
      .clamp(0, 75);

  final warmingUp =
      overall.cpuMs.toInt() == 0 &&
      extensions.isEmpty &&
      features.isEmpty &&
      rules.isEmpty;

  final spanLabel = _formatSampleSpan(
    overall.sampleSpanMs.toInt(),
    windowHoursFor(requestedWindow),
  );

  return BatteryScreenView(
    window: requestedWindow,
    batteryShareLabel: formatSharePct(overall.batterySharePct),
    estimatedMahLabel: formatMah(overall.estimatedMah),
    impactLabel: warmingUp ? 'Warming Up' : impactLabel(overall.impactLevel),
    impactTone: warmingUp ? LockinTone.info : impactTone(overall.impactLevel),
    cpuTimeLabel: formatCpuDuration(overall.cpuMs.toInt()),
    middleStatLabel: desktop ? 'Power' : 'GPS / Wake',
    wakeGpsLabel: desktop
        ? _formatDesktopPower(overall.deviceBatteryPct, overall.charging)
        : _formatWakeGps(overall.gpsMs.toInt(), overall.wakelockMs.toInt()),
    topDriverLabel: topDriver,
    sampledSpanLabel: spanLabel,
    isDesktop: desktop,
    optimizationCount: openOpts.length,
    potentialSavingsLabel: savingsPct > 0 ? 'Save ~$savingsPct%' : 'Review',
    timeline: timeline,
    slices: slices,
    extensions: extensions,
    features: features,
    rules: rules,
    warmingUp: warmingUp,
    batteryUnrestricted: desktop || overall.sampleSpanMs.toInt() == 0
        ? true
        : overall.batteryUnrestricted,
    energyMeasured: overall.energyFromUidProfile,
  );
}

List<OptimizationItemView> optimizationViewsFromSnapshot(
  PowerSnapshot snapshot,
) {
  return snapshot.optimizations.map((opt) {
    final kind = switch (opt.tier) {
      OptimizationTier.OPTIMIZATION_TIER_SAFE_LOCAL =>
        OptimizationCardKind.safeToggle,
      OptimizationTier.OPTIMIZATION_TIER_SYSTEM_SETTING =>
        OptimizationCardKind.systemAction,
      _ => OptimizationCardKind.policyLink,
    };
    return OptimizationItemView(
      id: opt.id,
      title: opt.title,
      summary: opt.summary,
      impactLabel: opt.impactLabel,
      estimatedSavingsPct: opt.estimatedSavingsPct,
      icon: _iconForOptimization(opt.id, opt.deepLinkRoute),
      kind: kind,
      prefKey: opt.prefKey,
      applied: opt.applied,
      actionLabel: kind == OptimizationCardKind.systemAction
          ? 'Open Battery Settings'
          : null,
      deepLinkRoute: opt.deepLinkRoute,
      deepLinkArg: opt.deepLinkArg,
    );
  }).toList();
}

LocalPowerPrefs withLocalPref(
  LocalPowerPrefs current,
  String prefKey,
  bool value,
) {
  final next = current.deepCopy();
  switch (prefKey) {
    case 'pause_idle_watchers':
      next.pauseIdleWatchers = value;
    case 'coalesce_hud_updates':
      next.coalesceHudUpdates = value;
    case 'faster_tor_dormancy':
      next.fasterTorDormancy = value;
    case 'skip_unchanged_frames':
      next.skipUnchangedFrames = value;
  }
  return next;
}

Future<void> openPowerDeepLink(
  BuildContext context,
  DeviceRepo deviceRepo,
  String route,
  String arg,
) async {
  if (route.isEmpty) return;
  if (route.startsWith('permission:')) {
    final step = route.substring('permission:'.length);
    await deviceRepo.openPermission(step);
    return;
  }
  if (route == '/edit' && arg.isNotEmpty) {
    final encoded = Uri.encodeQueryComponent(arg);
    await context.push('/edit?id=$encoded');
    return;
  }
  await context.push(route);
}

ResourceItemView _mapResource(
  ResourceAttribution r,
  List<PowerBucket> buckets,
  PowerWindowOption window,
) {
  final scopeLabel = switch (r.scope) {
    ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION => 'Extension',
    ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE => 'Feature',
    ResourceScopeKind.RESOURCE_SCOPE_KIND_RULE => 'Rule',
    _ => 'Resource',
  };
  final linkedHeading = switch (r.scope) {
    ResourceScopeKind.RESOURCE_SCOPE_KIND_RULE => 'Uses Watchers',
    _ => 'Driven By Rules',
  };
  final actionLabel = switch (r.scope) {
    ResourceScopeKind.RESOURCE_SCOPE_KIND_RULE => 'Edit Rule',
    ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION => 'Open Extension',
    _ => 'Open Settings',
  };

  final trend = <SparkPoint>[];
  for (final b in buckets) {
    double mah = 0;
    for (final e in b.entries) {
      if (e.scope == r.scope && e.id == r.id) {
        mah += e.estimatedMah;
      }
    }
    trend.add(
      SparkPoint(
        label: _bucketLabel(b.bucketStartUnixMs.toInt(), window),
        value: mah,
        detail: formatMah(mah),
      ),
    );
  }

  return ResourceItemView(
    id: r.id,
    title: r.label.isNotEmpty ? r.label : r.id,
    subtitle: r.subtitle.isNotEmpty
        ? r.subtitle
        : '${formatCpuDuration(r.cpuMs.toInt())} CPU · ${formatMah(r.estimatedMah)}',
    scopeLabel: scopeLabel,
    icon: _iconForResource(r.scope, r.id),
    cpuMs: r.cpuMs.toInt(),
    cpuLabel: formatCpuDuration(r.cpuMs.toInt()),
    estimatedMah: r.estimatedMah,
    batteryLabel: formatMah(r.estimatedMah),
    sharePct: r.sharePct,
    runsLabel: '${r.invocations.toInt()}',
    tone: impactTone(r.impactLevel),
    linkedHeading: linkedHeading,
    linkedLabels: List<String>.of(r.linkedLabels),
    trend: trend,
    actionLabel: actionLabel,
    deepLinkRoute: r.deepLinkRoute,
    deepLinkArg: r.deepLinkArg,
  );
}

List<SparkPoint> _buildTimeline(
  List<PowerBucket> buckets,
  PowerWindowOption window,
) {
  if (buckets.isEmpty) return const [];
  return [
    for (final b in buckets)
      SparkPoint(
        label: _bucketLabel(b.bucketStartUnixMs.toInt(), window),
        value: b.estimatedMah,
        detail:
            '${formatMah(b.estimatedMah)} · ${formatCpuDuration(b.cpuMs.toInt())}',
      ),
  ];
}

List<BreakdownSlice> _buildFeatureSlices(List<ResourceAttribution> features) {
  if (features.isEmpty) return const [];
  const paletteOrder = <LockinTone>[
    LockinTone.accent,
    LockinTone.info,
    LockinTone.ok,
    LockinTone.danger,
    LockinTone.neutral,
  ];
  final slices = <BreakdownSlice>[];
  var otherShare = 0.0;
  for (var i = 0; i < features.length; i++) {
    final item = features[i];
    if (i < 4) {
      slices.add(
        BreakdownSlice(
          label: item.label.isNotEmpty ? item.label : item.id,
          sharePct: item.sharePct,
          tone: paletteOrder[i % paletteOrder.length],
        ),
      );
    } else {
      otherShare += item.sharePct;
    }
  }
  if (otherShare >= 1.0) {
    slices.add(
      BreakdownSlice(
        label: 'Other',
        sharePct: otherShare,
        tone: LockinTone.neutral,
      ),
    );
  }
  return slices;
}

String _bucketLabel(int unixMs, PowerWindowOption window) {
  if (unixMs <= 0) return '';
  final dt = DateTime.fromMillisecondsSinceEpoch(unixMs);
  if (window == PowerWindowOption.days7) {
    const days = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
    return days[(dt.weekday - 1).clamp(0, 6)];
  }
  final hour = dt.hour % 12 == 0 ? 12 : dt.hour % 12;
  final suffix = dt.hour < 12 ? 'a' : 'p';
  return '$hour$suffix';
}

String formatSharePct(double pct) {
  if (pct <= 0) return '0.0%';
  if (pct < 0.1) return '<0.1%';
  if (pct >= 10) return '${pct.toStringAsFixed(0)}%';
  return '${pct.toStringAsFixed(1)}%';
}

String formatMah(double mah) {
  if (mah <= 0) return '0 mAh';
  if (mah < 10) return '${mah.toStringAsFixed(1)} mAh';
  return '${mah.round()} mAh';
}

String formatCpuDuration(int ms) {
  if (ms <= 0) return '0s';
  if (ms < 1000) return '${ms}ms';
  final secs = ms ~/ 1000;
  if (secs < 60) return '${secs}s';
  final mins = secs ~/ 60;
  if (mins < 60) return '${mins}m ${secs % 60}s';
  final hours = mins ~/ 60;
  return '${hours}h ${mins % 60}m';
}

String _formatWakeGps(int gpsMs, int wakeMs) {
  if (gpsMs > 0) return '${formatCpuDuration(gpsMs)} GPS';
  if (wakeMs > 0) return '${formatCpuDuration(wakeMs)} wake';
  return 'Minimal';
}

String _formatDesktopPower(int batteryPct, bool charging) {
  if (batteryPct >= 0) {
    return charging ? 'AC · $batteryPct%' : 'Battery $batteryPct%';
  }
  return charging ? 'AC Power' : 'Battery';
}

String? _formatSampleSpan(int spanMs, int windowHours) {
  if (spanMs <= 0 || windowHours <= 1) return null;
  final spanHours = (spanMs / 3600000).round();
  if (spanHours <= 0 || spanHours >= windowHours) return null;
  return '${spanHours}h sampled';
}

String impactLabel(PowerImpactLevel level) {
  return switch (level) {
    PowerImpactLevel.POWER_IMPACT_LEVEL_HIGH => 'High Impact',
    PowerImpactLevel.POWER_IMPACT_LEVEL_MODERATE => 'Moderate',
    _ => 'Low Impact',
  };
}

LockinTone impactTone(PowerImpactLevel level) {
  return switch (level) {
    PowerImpactLevel.POWER_IMPACT_LEVEL_HIGH => LockinTone.danger,
    PowerImpactLevel.POWER_IMPACT_LEVEL_MODERATE => LockinTone.accent,
    _ => LockinTone.ok,
  };
}

IconData _iconForResource(ResourceScopeKind scope, String id) {
  if (scope == ResourceScopeKind.RESOURCE_SCOPE_KIND_RULE) {
    return Icons.gavel_outlined;
  }
  return switch (id) {
    'feature.screen_watch' ||
    'lock-in.extension.vision.adult' => Icons.visibility_outlined,
    'feature.vpn_tunnel' => Icons.vpn_lock_outlined,
    'feature.accessibility_enforcer' => Icons.shield_outlined,
    'feature.browser_host' ||
    'lockin.user.browser.firefox' => Icons.language_rounded,
    'feature.notifications_alarms' => Icons.notifications_outlined,
    'feature.usage_activity' => Icons.query_stats_outlined,
    'feature.sensor_tamper' => Icons.monitor_heart_outlined,
    'feature.core_runtime' => Icons.memory_rounded,
    'lock-in.extension.driving' => Icons.directions_car_outlined,
    'lock-in.extension.download_protection' =>
      Icons.download_for_offline_outlined,
    'lock-in.extension.com.msob7y.namida' => Icons.music_note_outlined,
    'lock-in.extension.calendar' => Icons.calendar_today_outlined,
    'lock-in.extension.health_connect' => Icons.favorite_border_rounded,
    'lock-in.extension.wearable' => Icons.watch_outlined,
    'lock-in.extension.chrisalexanderpop.lychnikon' => Icons.auto_awesome,
    'lockin.builtin.context' => Icons.place_outlined,
    _ => Icons.extension_outlined,
  };
}

IconData _iconForOptimization(String id, String route) {
  if (id.contains('battery_unrestricted')) {
    return Icons.battery_alert_rounded;
  }
  if (id.contains('screen') || id.contains('adult') || id.contains('frame')) {
    return Icons.visibility_outlined;
  }
  if (id.contains('tor') || route.startsWith('/network')) {
    return Icons.vpn_lock_outlined;
  }
  if (id.contains('driving')) return Icons.directions_car_outlined;
  if (id.contains('places')) return Icons.place_outlined;
  if (id.contains('download')) return Icons.download_for_offline_outlined;
  if (id.contains('hud')) return Icons.notifications_paused_outlined;
  if (id.contains('idle_watchers')) return Icons.bedtime_outlined;
  return Icons.bolt_rounded;
}
