import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart' show isDesktopHost;
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../buddy/buddy_provider.dart';
import '../data/providers.dart';
import '../enforcer_provider.dart';
import 'decode.dart';
import 'cross_device_apps.dart';
import 'edit_outcome.dart';
import 'night_device_controls.dart';
import 'night_recovery.dart';
import 'save_night.dart';

class NightPage extends ConsumerStatefulWidget {
  const NightPage({super.key});

  @override
  ConsumerState<NightPage> createState() => _NightPageState();
}

class _NightPageState extends ConsumerState<NightPage> {
  NightDraft? _draft;
  NightPlan? _base;
  String? _error;
  String? _notice;
  NightStatus? _status;
  bool? _websiteFilteringAvailable;
  int _loadVersion = 0;
  String? _rearmLabel;
  NightDeviceDraft Function()? _readDeviceDraft;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<bool> _load() async {
    try {
      final bundle = decodeBundle(
        await ref.read(policyRepoProvider).readBundle(),
      );
      NightStatus? status;
      try {
        status = await ref.read(enforcerProvider).nightStatus();
      } on Exception {
        // The schedule is still editable when the platform service is unavailable.
      }
      bool? websiteFilteringAvailable;
      try {
        final device = ref.read(deviceRepoProvider);
        final browsers = await device.getBrowserRegistrations();
        final connected = browsers.browsers.where(
          (browser) => browser.status == BrowserStatus.BROWSER_STATUS_CONNECTED,
        );
        if (isDesktopHost) {
          final capabilities = await Future.wait(
            connected.map(
              (browser) => device.getExtensionCapabilities(browser.appId),
            ),
          );
          websiteFilteringAvailable = capabilities.any(
            (report) => report.nightCover,
          );
        } else {
          websiteFilteringAvailable = connected.isNotEmpty;
        }
      } on Exception {
        // Do not report the extension as disconnected if its state is unknown.
      }
      if (!mounted) return false;
      final plan = status?.hasSchedule() ?? false
          ? status!.schedule
          : bundle.nightPlans.where((p) => !p.hasDeviceSetup()).firstOrNull;
      final now = DateTime.now().millisecondsSinceEpoch;
      final planId = plan?.id ?? '';
      String? rearmLabel;
      if (bundle.hasCommitment()) {
        for (final item in bundle.commitment.scheduledRearms) {
          if (item.entity == 'night' &&
              (planId.isEmpty || item.entityId == planId) &&
              item.rearmAtUnixMs.toInt() > now) {
            final mins = ((item.rearmAtUnixMs.toInt() - now) / 60000).ceil();
            rearmLabel = mins <= 1
                ? 'Rearms <1m'
                : mins < 60
                ? 'Rearms in ${mins}m'
                : 'Rearms in ${mins ~/ 60}h';
          }
        }
      }
      final faces = await loadAppFaces(ref);
      if (!mounted) return false;
      setState(() {
        _base = plan;
        _status = status;
        _websiteFilteringAvailable = websiteFilteringAvailable;
        _rearmLabel = rearmLabel;
        _draft = plan == null
            ? const NightDraft()
            : nightDraftFrom(
                plan.deepCopy()
                  ..enabled = plan.scheduleOnly
                      ? plan.sharedEnabled
                      : plan.enabled,
                bundle,
                icons: faces.icons,
              );
        _loadVersion += 1;
      });
      if (status != null) {
        final deviceId = status.devicePlan.deviceSetup.deviceId;
        ref
            .read(buddyLedgerProvider)
            .applySaved(
              enabledNightPlan(bundle, deviceId: deviceId) ??
                  NightPlan(id: status.devicePlan.id),
            );
      }
      return true;
    } catch (error) {
      if (!mounted) return false;
      setState(() {
        _error = 'Night was not loaded. $error';
        _notice = null;
      });
      return false;
    }
  }

  Future<void> _saveAll(NightDraft draft) async {
    final local = nightRefusal(draft);
    if (local != null) {
      setState(() {
        _error = local;
        _notice = null;
      });
      return;
    }
    final deviceDraft = _readDeviceDraft?.call();
    if (deviceDraft?.error != null) {
      setState(() {
        _error = deviceDraft!.error;
        _notice = null;
      });
      return;
    }
    final saved = nightFromDraft(draft, base: _base)
      ..scheduleOnly = true
      ..sharedEnabled = draft.enabled
      ..enabled = false;
    if (_base case final base?) {
      saved.allowed
        ..clear()
        ..addAll(base.allowed);
      saved.ramp
        ..clear()
        ..addAll(base.ramp);
      if (base.hasRelease()) saved.release = base.release.deepCopy();
    }
    final sharedSaved = await _write(saved);
    if (!sharedSaved || !mounted) return;
    final devPlan = deviceDraft?.plan;
    if ((_status?.hasDevicePlan() ?? false) &&
        devPlan != null &&
        devPlan.id.isNotEmpty) {
      final devSaved = await _write(devPlan);
      if (!devSaved || !mounted) return;
    }
    final loaded = await _load();
    if (!mounted || !loaded) return;
    setState(() {
      _error = null;
      _notice = 'Night Contract saved.';
    });
  }

  Future<bool?> _toggleMaster(bool nextEnabled) async {
    final base = _base;
    if (base == null || base.id.isEmpty) return true;
    var rearmMinutes = 0;
    if (!nextEnabled) {
      final chosen = await showRearmTimerSheet(
        context,
        title: 'Pause Night Contract?',
        subtitle:
            'Choose when Night Contract should turn back on automatically.',
      );
      if (!mounted || chosen == null) return false;
      rearmMinutes = chosen;
    }
    final saved = base.deepCopy()
      ..scheduleOnly = true
      ..sharedEnabled = nextEnabled
      ..enabled = false;
    final repo = ref.read(policyRepoProvider);
    final written = await _write(saved);
    if (!mounted || !written) return false;
    if (nextEnabled) {
      await repo.cancelRearm('night:${base.id}');
    } else if (rearmMinutes > 0) {
      await repo.scheduleRearm(
        entity: 'night',
        entityId: base.id,
        rearmAtUnixMs:
            DateTime.now().millisecondsSinceEpoch + rearmMinutes * 60000,
        label: 'Night Contract',
      );
    }
    await _load();
    return true;
  }

  Future<bool?> _toggleDevice(bool nextEnabled) async {
    final dev = _status?.devicePlan;
    if (dev == null || dev.id.isEmpty) return true;
    var rearmMinutes = 0;
    if (!nextEnabled) {
      final chosen = await showRearmTimerSheet(
        context,
        title: 'Turn off Night on this device?',
        subtitle: 'Choose when Night should turn back on automatically.',
      );
      if (!mounted || chosen == null) return false;
      rearmMinutes = chosen;
    }
    final repo = ref.read(policyRepoProvider);
    final draft = _readDeviceDraft?.call().plan ?? dev.deepCopy();
    draft.deviceSetup = draft.deviceSetup.deepCopy()..enabled = nextEnabled;
    final written = await _write(draft);
    if (!mounted || !written) return false;
    if (nextEnabled) {
      await repo.cancelRearm('night:${dev.id}:device_enabled');
    } else if (rearmMinutes > 0) {
      await repo.scheduleRearm(
        entity: 'night',
        entityId: dev.id,
        field: 'device_enabled',
        rearmAtUnixMs:
            DateTime.now().millisecondsSinceEpoch + rearmMinutes * 60000,
        label: 'Night on this device',
      );
    }
    await _load();
    return true;
  }

  Future<bool> _write(NightPlan saved) async {
    final result = await ref
        .read(policyRepoProvider)
        .applyNight(saved.writeToBuffer());
    if (!mounted) return false;
    final kind = result.kind;
    if (kind != null) {
      setState(() => _notice = null);
      openGrant(context, kind);
      return false;
    }
    if (result.challengeId != null) {
      final done = await openHeldEdit(context, result);
      if (!mounted) return false;
      if (!done) setState(() => _notice = null);
      return done;
    }
    final line = refusalLine(result, 'Night');
    if (line != null) {
      setState(() {
        _error = line;
        _notice = null;
      });
      return false;
    }
    setState(() => _error = null);
    return true;
  }

  @override
  Widget build(BuildContext context) {
    final draft = _draft;
    if (draft == null) {
      final error = _error;
      if (error == null) return const SizedBox.shrink();
      return LockinScaffold(
        title: 'Night',
        onBack: _goBack,
        body: NoticeBanner(message: error, tone: NoticeTone.warning),
      );
    }
    return NightEditorScreen(
      key: ValueKey(_loadVersion),
      draft: draft,
      rearmLabel: _rearmLabel,
      error: _error,
      notice: _notice,
      onDismissNotice: () => setState(() => _notice = null),
      onBack: _goBack,
      onSaveAll: _saveAll,
      onToggleEnabled: _toggleMaster,
      statusBanner: const NightRecovery(activeOnly: true),
      thisDevice: NightDeviceControls(
        status: _status,
        websiteFilteringAvailable: _websiteFilteringAvailable,
        onBindRead: (reader) => _readDeviceDraft = reader,
        onToggleDeviceEnabled: _toggleDevice,
        onSave: (plan) async {
          final saved = await _write(plan);
          if (saved && mounted) {
            final loaded = await _load();
            if (loaded && mounted) {
              setState(() {
                _error = null;
                _notice = 'Night Contract saved.';
              });
            }
          }
          return saved;
        },
      ),
    );
  }

  void _goBack() {
    if (context.canPop()) {
      context.pop();
    } else {
      context.go('/');
    }
  }
}

class AllowedNightPage extends StatelessWidget {
  const AllowedNightPage({super.key, this.initial = const []});

  final List<AllowedApp> initial;

  @override
  Widget build(BuildContext context) {
    return _AllowedBody(initial: initial);
  }
}

class _AllowedBody extends StatefulWidget {
  const _AllowedBody({required this.initial});

  final List<AllowedApp> initial;

  @override
  State<_AllowedBody> createState() => _AllowedBodyState();
}

class _AllowedBodyState extends State<_AllowedBody> {
  late List<AllowedApp> _apps;

  @override
  void initState() {
    super.initState();
    _apps = [...widget.initial];
  }

  Future<void> _add() async {
    final picked = await context.push<List<RuleTarget>>('/targets');
    if (!mounted || picked == null) return;
    setState(() {
      for (final target in picked) {
        if (target.kind == 'surface') continue;
        final id = target.id;
        if (_apps.any((app) => app.package == id || app.name == target.name)) {
          continue;
        }
        _apps.add(
          AllowedApp(
            name: target.name,
            package: id,
            reason: id,
            icon: target.icon,
            image: target.image,
          ),
        );
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    return AllowedAtNightScreen(
      always: _apps,
      intro: 'These stay open during night. Everything else stays blocked until wake.',
      onBack: () => context.pop(_apps),
      onRemove: (app) => setState(() => _apps.remove(app)),
      onAdd: () => unawaited(_add()),
    );
  }
}
