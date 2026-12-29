import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../buddy/buddy_provider.dart';
import '../data/edit_result.dart';
import '../data/providers.dart';
import 'decode.dart';
import 'edit_outcome.dart';
import 'pack_options.dart';
import 'present.dart';
import 'save_flow.dart';

class BlockingPage extends ConsumerStatefulWidget {
  const BlockingPage({super.key});

  @override
  ConsumerState<BlockingPage> createState() => _BlockingPageState();
}

class _BlockingPageState extends ConsumerState<BlockingPage> {
  BlockingView? _view;
  LockinSettings _settings = LockinSettings();
  Flow? _defaults;
  bool _allowHide = false;
  String? _notice;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final bundle = decodeBundle(
        await ref.read(policyRepoProvider).readBundle(),
      );
      if (!mounted) return;
      setState(() {
        _view = blockingView(bundle);
        _settings = bundle.hasSettings()
            ? bundle.settings.deepCopy()
            : LockinSettings();
        final match = bundle.flows.where(
          (flow) => flow.id == blockingDefaultsFlowId,
        );
        _defaults = match.isEmpty ? null : match.first;
        _allowHide = hideSurfaceKinds(bundle).isNotEmpty;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() => _notice = 'Blocking defaults were not loaded. $error');
    }
  }

  Future<String?> _changed({
    required bool pause,
    required bool buddy,
    required bool holdInstalls,
    required bool stopMedia,
    required String action,
    required int pauseSeconds,
  }) async {
    final view = _view;
    final storedAction = action == 'hide' && !_allowHide ? 'launch' : action;
    final templateChanged =
        view == null ||
        pause != view.pause ||
        buddy != view.buddy ||
        stopMedia != view.stopMedia ||
        storedAction != view.actionId ||
        pauseSeconds != view.pauseSeconds;
    if (templateChanged) {
      final repo = ref.read(policyRepoProvider);
      final flowResult = await repo.applyFlow(
        defaultsFlow(
          pause: pause,
          buddy: buddy,
          stopMedia: stopMedia,
          seconds: pauseSeconds,
          action: storedAction,
          base: _defaults,
        ).writeToBuffer(),
      );
      final flowLine = await _stored(flowResult, 'The default rule');
      if (flowLine != null) return flowLine;
    }
    final holdChanged = view == null || holdInstalls != view.holdInstalls;
    if (!holdChanged) return null;
    var rearmMinutes = 0;
    if (!holdInstalls && mounted) {
      final chosen = await showRearmTimerSheet(
        context,
        title: 'Turn off Hold new installs?',
        subtitle:
            'Choose when new installs should be held automatically again.',
      );
      if (!mounted) return null;
      if (chosen == null) {
        await _load();
        return null;
      }
      rearmMinutes = chosen;
    }
    final repo = ref.read(policyRepoProvider);
    final holdResult = await repo.applyHoldInstalls(
      holdInstalls,
      grant: _liveHoldGrant(),
    );
    if (holdResult.challengeId != null) {
      if (mounted) {
        final passed = await openHeldEdit(context, holdResult);
        if (passed && holdInstalls) {
          await repo.cancelRearm('protection:active:freeze_installs');
        } else if (passed && !holdInstalls && rearmMinutes > 0) {
          await repo.scheduleRearm(
            entity: 'protection',
            entityId: 'active',
            field: 'freeze_installs',
            rearmAtUnixMs:
                DateTime.now().millisecondsSinceEpoch + rearmMinutes * 60000,
            label: 'Hold New Installs',
          );
        }
        if (mounted) await _load();
      }
      return null;
    }
    final kind = holdResult.kind;
    if (kind != null) {
      if (mounted) openGrant(context, kind);
      if (kind == 'FREEZE_INSTALLS') {
        return 'Protection is holding installs until that grant exists.';
      }
      return 'Holding new installs needs a grant.';
    }
    if (holdResult.ok) {
      if (holdInstalls) {
        await repo.cancelRearm('protection:active:freeze_installs');
      } else if (rearmMinutes > 0) {
        await repo.scheduleRearm(
          entity: 'protection',
          entityId: 'active',
          field: 'freeze_installs',
          rearmAtUnixMs:
              DateTime.now().millisecondsSinceEpoch + rearmMinutes * 60000,
          label: 'Hold New Installs',
        );
      }
    }
    return _stored(holdResult, 'Holding new installs');
  }

  Future<String?> _strikePolicyChanged(PackageStrikePolicy policy) async {
    final now = DateTime.now().millisecondsSinceEpoch;
    final result = await ref
        .read(policyRepoProvider)
        .saveStrikePolicy(policy.writeToBuffer(), now);
    if (!mounted) return null;
    if (result.challengeId != null) {
      await leaveForEdit(context, result);
      if (mounted) await _load();
      return null;
    }
    final kind = result.kind;
    if (kind != null) {
      openGrant(context, kind);
      return 'Changing strike suspension needs a grant.';
    }
    return _stored(result, 'Strike suspension');
  }

  Uint8List? _liveHoldGrant() {
    final now = DateTime.now().millisecondsSinceEpoch;
    for (final grant in ref.read(buddyLedgerProvider).grants) {
      if (!grant.hasScope() ||
          grant.scope.whichKind() != GrantScope_Kind.levelEdit) {
        continue;
      }
      if (grant.reason.isNotEmpty &&
          !grant.reason.contains('FREEZE_INSTALLS')) {
        continue;
      }
      final start = grant.startsAtUnixMs.toInt();
      final end = grant.endsAtUnixMs.toInt();
      if (now < start || now >= end) continue;
      return grant.writeToBuffer();
    }
    return null;
  }

  Future<String?> _stored(EditResult result, String what) async {
    if (!mounted) return null;
    if (result.challengeId != null) {
      await openHeldEdit(context, result);
      if (mounted) await _load();
      return null;
    }
    final kind = result.kind;
    if (kind != null) {
      openGrant(context, kind);
      return null;
    }
    final line = refusalLine(result, what);
    if (line != null) return line;
    await _load();
    return null;
  }

  Future<void> _reset() async {
    final picked = await pickClock(context, _settings.dayStartsMinute);
    if (picked == null || !mounted) return;
    final next = _settings.deepCopy()..dayStartsMinute = picked;
    final result = await ref
        .read(policyRepoProvider)
        .applySettings(next.writeToBuffer());
    if (!mounted) return;
    final line = await _stored(result, 'The usage reset');
    if (line != null && mounted) setState(() => _notice = line);
  }

  Future<void> _warn() async {
    final current = [..._settings.notifications.quotaWarningMinutes];
    final next = switch (current) {
      [] => [5],
      [5] => [10],
      _ => <int>[],
    };
    final settings = _settings.deepCopy();
    settings.notifications.quotaWarningMinutes
      ..clear()
      ..addAll(next);
    final result = await ref
        .read(policyRepoProvider)
        .applySettings(settings.writeToBuffer());
    if (!mounted) return;
    final line = await _stored(result, 'The limit warning');
    if (line != null && mounted) setState(() => _notice = line);
  }

  @override
  Widget build(BuildContext context) {
    final view = _view;
    if (view == null) {
      return LockinScaffold(
        title: 'Blocking',
        onBack: () => context.pop(),
        body: _notice == null
            ? const LockinBusy(label: 'Loading blocking defaults.')
            : NoticeBanner(message: _notice!, tone: NoticeTone.warning),
      );
    }
    return BlockingDefaultsScreen(
      view: view,
      error: _notice,
      onBack: () => context.pop(),
      onChanged: _changed,
      onStrikePolicyChanged: _strikePolicyChanged,
      onReset: () => unawaited(_reset()),
      onWarn: () => unawaited(_warn()),
    );
  }
}
