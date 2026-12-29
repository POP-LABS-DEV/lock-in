import 'dart:async';
import 'dart:io' as io;
import 'dart:typed_data';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../buddy/buddy_provider.dart';
import '../buddy/session.dart';
import '../data/providers.dart';
import '../relay/devices.dart';
import 'app_lists_page.dart';
import 'cross_device_apps.dart';
import 'decode.dart';
import 'review_model.dart';
import 'site_favicon_cache.dart';
import 'v2_bridge.dart';

class ReviewPage extends ConsumerStatefulWidget {
  const ReviewPage({super.key});

  @override
  ConsumerState<ReviewPage> createState() => _ReviewPageState();
}

class _ReviewPageState extends ConsumerState<ReviewPage> {
  ReviewWeek? _week;
  ActivityLog _log = ActivityLog();
  LockinSettings _settings = LockinSettings();
  Map<String, Uint8List> _siteIcons = const {};
  Set<String> _nsfwHosts = const {};
  int _siteIconGen = 0;
  String? _notice;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final repo = ref.read(policyRepoProvider);

      final results = await Future.wait<Object?>([
        repo.readBundle(),
        repo.readActivity(),
        _usageAccess(),
        _safeAppProfiles(),
        loadAppFaces(ref),
        _syncedUsage(),
      ]);

      final bundle = decodeBundle(results[0]! as Uint8List);
      final log = ActivityLog.fromBuffer(results[1]! as Uint8List);
      final access = results[2]! as bool;
      final categories = appCategories(results[3]! as Uint8List);
      final faces =
          results[4]!
              as ({Map<String, Uint8List> icons, Map<String, String> labels});
      final synced =
          results[5]! as ({List<SyncedDayUsage> days, String selfDeviceId});

      if (!mounted) return;
      final settings = bundle.hasSettings()
          ? bundle.settings.deepCopy()
          : LockinSettings();
      final week = buildReviewWeek(
        log: log,
        settings: settings,
        usageAccess: access,
        bundle: bundle,
        icons: faces.icons,
        labels: faces.labels,
        categories: categories,
        otherUsage: synced.days,
        selfDeviceId: synced.selfDeviceId,
      );
      final hosts = <String>{
        for (final site in week.sites) site.host,
        for (final day in week.daily)
          for (final site in day.sites) site.host,
      };
      final gen = ++_siteIconGen;
      setState(() {
        _log = log;
        _settings = settings;
        _week = week;
        _notice = null;
      });
      if (hosts.isNotEmpty) {
        unawaited(_loadSiteIcons(hosts, faces.icons, gen));
      }
    } catch (error) {
      if (!mounted) return;
      setState(() => _notice = 'The review was not loaded. $error');
    }
  }

  Future<void> _loadSiteIcons(
    Set<String> hosts,
    Map<String, Uint8List> appIcons,
    int gen,
  ) async {
    try {
      final resolved = await loadSafeWebsiteIcons(
        ref,
        hosts,
        appIcons: appIcons,
      );
      if (!mounted || gen != _siteIconGen) return;
      if (resolved.icons.isEmpty && resolved.nsfwHosts.isEmpty) return;
      setState(() {
        if (resolved.icons.isNotEmpty) {
          _siteIcons = {..._siteIcons, ...resolved.icons};
        }
        if (resolved.nsfwHosts.isNotEmpty) {
          _nsfwHosts = {..._nsfwHosts, ...resolved.nsfwHosts};
        }
      });
    } catch (_) {}
  }

  Future<bool> _usageAccess() async {
    try {
      final bytes = await ref.read(deviceRepoProvider).state();
      if (bytes.isEmpty) return false;
      return DeviceState.fromBuffer(bytes).permissions.usageAccess;
    } catch (_) {
      return false;
    }
  }

  Future<({List<SyncedDayUsage> days, String selfDeviceId})>
  _syncedUsage() async {
    if (isLinuxDesktop) {
      return loadDesktopSyncedUsage();
    }
    try {
      final session = ref.read(liveBuddySessionProvider);
      if (session is! BuddySession) {
        return (days: const <SyncedDayUsage>[], selfDeviceId: '');
      }
      final link = session.deviceLink;
      if (link == null) {
        return (days: const <SyncedDayUsage>[], selfDeviceId: '');
      }
      return (
        days: await link.loadCachedUsageDays(),
        selfDeviceId: link.deviceId,
      );
    } catch (_) {
      return (days: const <SyncedDayUsage>[], selfDeviceId: '');
    }
  }

  Future<Uint8List> _safeAppProfiles() async {
    try {
      return await ref.read(policyRepoProvider).readAppProfiles();
    } catch (_) {
      return Uint8List(0);
    }
  }

  Future<void> _weekly(bool value) async {
    final next = _settings.deepCopy();
    next.psychology.weeklyReview = value;
    if (value &&
        next.psychology.reviewDay == DayOfWeek.DAY_OF_WEEK_UNSPECIFIED) {
      next.psychology.reviewDay = DayOfWeek.DAY_OF_WEEK_SUNDAY;
      next.psychology.reviewMinute = 20 * 60;
    }
    final result = await ref
        .read(policyRepoProvider)
        .applySettings(next.writeToBuffer());
    if (!mounted) return;
    if (result.reason != null) {
      setState(() => _notice = result.reason);
      return;
    }
    await _load();
  }

  Future<void> _reflection(String text) async {
    try {
      await ref.read(policyRepoProvider).writeReflection(text);
    } catch (error) {
      if (!mounted) return;
      setState(() => _notice = 'The note was not saved. $error');
    }
  }

  Future<void> _suggestion(String id) async {
    Suggestion? match;
    if (_log.hasInsights()) {
      for (final suggestion in _log.insights.suggestions) {
        if (suggestion.id == id) match = suggestion;
      }
    }
    final proposed = match?.proposed;
    if (proposed == null || !mounted) return;
    if (hasMultipleKeywordLists(proposed)) {
      final graph = flowGraphFromProto(proposed).copyWith(enabled: false);
      await context.push('/edit', extra: graph);
      if (mounted) await _load();
      return;
    }
    final basic = basicModelFromFlow(proposed);
    final appName = _limitAppName(basic, id);
    final model = basic.copyWith(
      enabled: false,
      title: descriptiveLimitTitle(current: basic.title, appName: appName),
    );
    await context.push('/edit', extra: model);
    if (mounted) await _load();
  }

  String _limitAppName(BasicRuleModel model, String suggestionId) {
    for (final target in model.targets) {
      final label = target.label.trim();
      if (label.isNotEmpty) return label;
    }
    for (final suggestion in _week?.suggestions ?? const <SuggestionEntry>[]) {
      if (suggestion.id == suggestionId && suggestion.title.trim().isNotEmpty) {
        return suggestion.title.trim();
      }
    }
    return '';
  }

  Future<void> _createRuleForApp(AppUsageEntry app) async {
    final model = BasicRuleModel(
      title: 'Daily limit · ${app.name}',
      enabled: false,
      targets: [
        BasicTargetItem(
          id: app.appId,
          label: app.name,
          kind: 'app',
          iconBytes: app.image,
        ),
      ],
      whenKind: BasicWhenKind.limit,
      limitMinutes: suggestedDailyLimitMinutes(_appAverageMs(app)),
    );
    await context.push('/edit', extra: model);
    if (mounted) await _load();
  }

  Future<void> _createRuleForSite(SiteUsageEntry site) async {
    final model = BasicRuleModel(
      title: 'Daily limit · ${site.host}',
      enabled: false,
      targets: [
        BasicTargetItem(
          id: site.host,
          label: site.host,
          kind: 'host',
          subtitle: site.host,
        ),
      ],
      whenKind: BasicWhenKind.limit,
      limitMinutes: suggestedDailyLimitMinutes(_siteAverageMs(site)),
    );
    await context.push('/edit', extra: model);
    if (mounted) await _load();
  }

  int _appAverageMs(AppUsageEntry app) {
    final active = [
      for (final ms in app.dailyMs)
        if (ms > 0) ms,
    ];
    if (active.isEmpty) return app.foregroundMs;
    var sum = 0;
    for (final ms in active) {
      sum += ms;
    }
    return sum ~/ active.length;
  }

  int _siteAverageMs(SiteUsageEntry site) {
    final week = _week;
    if (week == null) return site.foregroundMs;
    final weekTotal = week.sites
        .where((entry) => entry.host == site.host)
        .fold<int>(0, (sum, entry) => sum + entry.foregroundMs);
    final days = week.daily
        .where(
          (day) => day.sites.any(
            (entry) => entry.host == site.host && entry.foregroundMs > 0,
          ),
        )
        .length;
    if (weekTotal > 0 && site.foregroundMs == weekTotal && days > 0) {
      return weekTotal ~/ days;
    }
    return site.foregroundMs;
  }

  @override
  Widget build(BuildContext context) {
    final week = _week;
    if (week == null) {
      return LockinScaffold(
        title: 'Review',
        onBack: () => context.pop(),
        body: _notice == null
            ? const LockinBusy(label: 'Loading the week.')
            : NoticeBanner(message: _notice!, tone: NoticeTone.warning),
      );
    }
    return ReviewScreen(
      week: week,
      siteIcons: _siteIcons,
      nsfwHosts: _nsfwHosts,
      onBack: () => context.pop(),
      onWeeklyReview: (value) => unawaited(_weekly(value)),
      onReflection: (text) => unawaited(_reflection(text)),
      onSuggestion: (id) => unawaited(_suggestion(id)),
      onUsageAccess: () => unawaited(_usageSettings()),
      onCreateRuleForApp: (app) => unawaited(_createRuleForApp(app)),
      onCreateRuleForSite: (site) => unawaited(_createRuleForSite(site)),
    );
  }

  /// Opens the phone's usage access settings, then reads the week again.
  Future<void> _usageSettings() async {
    await context.push('/settings/permissions');
    if (!mounted) return;
    await _load();
  }
}

/// Convenience wrapper for tests and callers building a [ReviewWeek].
ReviewWeek reviewWeek({
  required ActivityLog log,
  required LockinSettings settings,
  required bool usageAccess,
  PolicyBundle? bundle,
  Map<String, Uint8List> icons = const {},
  Map<String, String> labels = const {},
  Map<String, List<String>> categories = const {},
  DateTime? now,
  int? tzOffsetMinutes,
}) => buildReviewWeek(
  log: log,
  settings: settings,
  usageAccess: usageAccess,
  bundle: bundle,
  icons: icons,
  labels: labels,
  categories: categories,
  now: now,
  tzOffsetMinutes: tzOffsetMinutes,
);

/// Resolves the Linux daemon state directory holding `synced-day-usage.pb`.
String resolveLinuxStateDir({Map<String, String>? environment}) {
  final env = environment ?? io.Platform.environment;
  final override = env['LOCKIN_STATE_DIR'];
  if (override != null && override.isNotEmpty) return override;
  const prod = '/var/lib/lockin';
  if (io.FileSystemEntity.typeSync(prod) != io.FileSystemEntityType.notFound) {
    return prod;
  }
  final runtimeDir = env['XDG_RUNTIME_DIR'];
  if (runtimeDir != null && runtimeDir.isNotEmpty) {
    final dev = '$runtimeDir/lockin-dev/state';
    if (io.FileSystemEntity.typeSync(dev) != io.FileSystemEntityType.notFound) {
      return dev;
    }
  }
  return prod;
}

final _usageDayFilePattern = RegExp(r'^usage-(\d{4}-\d{2}-\d{2})\.pb$');

/// Loads `synced-day-usage.pb` (and any `usage-YYYY-MM-DD.pb`) from [dirPath],
/// merging duplicate days and returning up to the 7 newest days oldest-first.
Future<List<SyncedDayUsage>> loadSyncedUsageFilesFromDir(String dirPath) async {
  try {
    final folder = io.Directory(dirPath);
    if (!await folder.exists()) return const [];
    final byDay = <String, SyncedDayUsage>{};
    void record(SyncedDayUsage usage) {
      final day = usage.usageDay;
      if (day.isEmpty) return;
      final existing = byDay[day];
      byDay[day] = existing == null ? usage : mergeDayUsages(existing, usage);
    }

    final currentFile = io.File('$dirPath/synced-day-usage.pb');
    if (await currentFile.exists()) {
      try {
        record(SyncedDayUsage.fromBuffer(await currentFile.readAsBytes()));
      } catch (_) {}
    }
    await for (final entity in folder.list()) {
      if (entity is! io.File) continue;
      final base = entity.path.split(io.Platform.pathSeparator).last;
      if (!_usageDayFilePattern.hasMatch(base)) continue;
      try {
        record(SyncedDayUsage.fromBuffer(await entity.readAsBytes()));
      } catch (_) {}
    }
    final out = byDay.values.toList()
      ..sort((a, b) => a.usageDay.compareTo(b.usageDay));
    if (out.length <= 7) return out;
    return out.sublist(out.length - 7);
  } catch (_) {
    return const [];
  }
}

/// Reads synced day usage stored by `lockind` along with this desktop's id.
Future<({List<SyncedDayUsage> days, String selfDeviceId})>
loadDesktopSyncedUsage({
  String? stateDir,
  Future<String> Function()? selfDeviceIdLoader,
}) async {
  try {
    final loader =
        selfDeviceIdLoader ??
        () async => (await LinuxDaemonClient.instance.getSyncStatus()).deviceId;
    final dir = stateDir ?? resolveLinuxStateDir();
    final results = await Future.wait<Object>([
      loadSyncedUsageFilesFromDir(dir),
      loader(),
    ]);
    return (
      days: results[0] as List<SyncedDayUsage>,
      selfDeviceId: results[1] as String,
    );
  } catch (_) {
    return (days: const <SyncedDayUsage>[], selfDeviceId: '');
  }
}

/// `Daily limit · App` when [current] does not already name the limit and app.
String descriptiveLimitTitle({
  required String current,
  required String appName,
}) {
  final title = current.trim();
  final name = appName.trim();
  if (name.isEmpty) return title.isEmpty ? 'Daily limit' : title;
  final expected = 'Daily limit · $name';
  if (title == expected) return title;
  final lower = title.toLowerCase();
  final bare =
      title.isEmpty ||
      !lower.contains('limit') ||
      !lower.contains(name.toLowerCase());
  return bare ? expected : title;
}

/// About 75% of average daily use, rounded to 15 minutes and clamped to 15–180.
///
/// Returns 30 when there is no usage to base a limit on.
int suggestedDailyLimitMinutes(int foregroundMs, {int spanDays = 1}) {
  if (foregroundMs <= 0) return 30;
  final days = spanDays < 1 ? 1 : spanDays;
  final averageMinutes = (foregroundMs / days) / 60000;
  final stepped = ((averageMinutes * 0.75) / 15).round() * 15;
  if (stepped <= 0) return 15;
  return stepped.clamp(15, 180);
}
