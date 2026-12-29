import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/commitment_repo.dart';
import '../data/providers.dart';
import '../device/facts.dart';
import '../device/protection_facts.dart';
import '../enforcer_provider.dart';
import 'clock.dart';
import 'edit_challenge_page.dart';
import 'settings_page.dart';

class DecommissionPage extends ConsumerStatefulWidget {
  const DecommissionPage({super.key});

  @override
  ConsumerState<DecommissionPage> createState() => _DecommissionPageState();
}

class _DecommissionPageState extends ConsumerState<DecommissionPage> {
  DeviceState? _device;
  Commitment? _commitment;
  String? _fault;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final deviceBytes = await ref.read(deviceRepoProvider).state();
      final commitmentBytes = await ref.read(commitmentRepoProvider).read();
      if (!mounted) return;
      setState(() {
        _device = decodeDevice(deviceBytes);
        _commitment = decodeCommitment(commitmentBytes);
        _fault = null;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not read device owner on this phone.');
    }
  }

  static bool _hasExtraStack(CommitmentLevel? level) =>
      level != null &&
      level.hasDecommissionUnlock() &&
      (level.decommissionUnlock.routes.isNotEmpty ||
          level.decommissionUnlock.paths.isNotEmpty);

  Future<void> _confirm() async {
    final device = _device;
    final commitment = _commitment;
    if (device == null ||
        !device.provisioning.deviceOwner ||
        commitment == null) {
      return;
    }
    final level = activeLevel(commitment);
    final primaryActive =
        level != null && level.rank > 0 && level.id != offLevelId;
    final hasExtra = _hasExtraStack(level);
    if (!primaryActive && !hasExtra) {
      try {
        await ref
            .read(enforcerProvider)
            .requestDecommissionLayered(
              AlarmUnlockProof(
                nowUnixMs: ref.read(settingsClockProvider)(),
                utcOffsetMinutes: ref.read(settingsOffsetProvider)(),
              ),
            );
      } catch (error) {
        if (!mounted) return;
        setState(() => _fault = shownError(error));
        return;
      }
      if (!mounted) return;
      await _load();
      return;
    }
    await context.push<void>('/settings/decommission/unlock');
    if (!mounted) return;
    await _load();
  }

  Future<void> _cancel() async {
    try {
      await ref.read(enforcerProvider).cancelDecommission();
      await _load();
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not cancel the wait.');
    }
  }

  @override
  Widget build(BuildContext context) {
    final device = _device;
    final commitment = _commitment;
    if (device == null || commitment == null) {
      return LockinScaffold(
        title: 'Remove device owner',
        onBack: () => settingsBack(context),
        body: Center(child: Text(_fault ?? 'Reading this phone.')),
      );
    }
    final owner = device.provisioning.deviceOwner;
    final pending = commitment.hasPendingDecommission();
    final kind = !owner
        ? DecommissionKind.unavailable
        : pending
        ? DecommissionKind.waiting
        : DecommissionKind.confirm;
    final left = pending
        ? commitment.pendingDecommission.eligibleAtUnixMs.toInt() -
              ref.read(settingsClockProvider)()
        : 0;
    final level = _resolvedLevel(commitment);
    final primaryOn = level != null && level.rank > 0 && level.id != offLevelId;
    final generalMinutes = primaryOn
        ? level.lowerDelayMinutes.clamp(0, 10080)
        : 0;
    final extraMinutes = (level?.decommissionDelayMinutes ?? 0).clamp(0, 10080);
    final totalMinutes = generalMinutes + extraMinutes;

    return DecommissionScreen(
      kind: kind,
      waitLabel: waitLabel(totalMinutes),
      waitBreakdown: _breakdown(generalMinutes, extraMinutes),
      protectionSummary: decommissionProtectionSummary(level),
      remaining: timeLeft(left),
      onBack: () => settingsBack(context),
      onConfirm: kind == DecommissionKind.confirm
          ? () => unawaited(_confirm())
          : null,
      onCancel: kind == DecommissionKind.waiting
          ? () => unawaited(_cancel())
          : null,
      fault: _fault,
    );
  }

  CommitmentLevel? _resolvedLevel(Commitment commitment) {
    final active = activeLevel(commitment);
    if (active != null) return active;
    return commitment.levels.isNotEmpty ? commitment.levels.first : null;
  }

  static String _breakdown(int generalMinutes, int extraMinutes) {
    if (generalMinutes > 0 && extraMinutes > 0) {
      return '${waitLabel(generalMinutes)} from general protection + '
          '${waitLabel(extraMinutes)} from Device Owner protection';
    }
    if (generalMinutes > 0) {
      return 'Mirrors your general protection (${waitLabel(generalMinutes)})';
    }
    if (extraMinutes > 0) {
      return 'From Device Owner protection';
    }
    return '';
  }
}

/// Unlock barrier before DO removal is recorded. Runs general protection (when on)
/// followed by the dedicated Device Owner barrier (when configured).
class DecommissionUnlockPage extends ConsumerStatefulWidget {
  const DecommissionUnlockPage({super.key});

  @override
  ConsumerState<DecommissionUnlockPage> createState() =>
      _DecommissionUnlockPageState();
}

class _DecommissionUnlockPageState
    extends ConsumerState<DecommissionUnlockPage> {
  Commitment? _commitment;
  AlarmUnlockProof? _primaryProof;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    final bytes = await ref.read(commitmentRepoProvider).read();
    if (!mounted) return;
    setState(() => _commitment = decodeCommitment(bytes));
  }

  @override
  Widget build(BuildContext context) {
    final commitment = _commitment;
    if (commitment == null) {
      return const LockinScaffold(
        title: 'Remove device owner',
        body: Center(child: Text('Checking unlock requirements.')),
      );
    }
    final level = activeLevel(commitment);
    final primaryActive =
        level != null &&
        level.rank > 0 &&
        level.id != offLevelId &&
        level.hasUnlock() &&
        (level.unlock.routes.isNotEmpty || level.unlock.paths.isNotEmpty);
    final extraStack =
        level != null &&
            level.hasDecommissionUnlock() &&
            (level.decommissionUnlock.routes.isNotEmpty ||
                level.decommissionUnlock.paths.isNotEmpty)
        ? level.decommissionUnlock
        : null;

    if (primaryActive && extraStack != null && _primaryProof == null) {
      return EditChallengePage(
        key: const ValueKey('do-stage-primary'),
        editId: '',
        kind: 'DECOMMISSION',
        sentence: 'Step 1 of 2: pass your general protection before Device Owner protection.',
        popOnUnlock: false,
        onUnlock: (proof) async {
          final wait = await ref
              .read(enforcerProvider)
              .verifyStoredBarrier(proof);
          if (wait > 0) return wait;
          if (mounted) setState(() => _primaryProof = proof);
          return 0;
        },
      );
    }

    if (extraStack != null) {
      final primary =
          _primaryProof ??
          AlarmUnlockProof(
            nowUnixMs: ref.read(settingsClockProvider)(),
            utcOffsetMinutes: ref.read(settingsOffsetProvider)(),
          );
      return EditChallengePage(
        key: const ValueKey('do-stage-extra'),
        editId: '',
        kind: 'DECOMMISSION',
        overrideStack: extraStack,
        customHeadline: primaryActive
            ? 'Step 2 of 2: Device Owner protection'
            : 'Device Owner protection',
        sentence: "Removing device owner clears Lock-In's strongest hold on this phone.",
        loadTypedChallenge: () =>
            ref.read(enforcerProvider).decommissionTypedChallenge(),
        onUnlock: (extraProof) => ref
            .read(enforcerProvider)
            .requestDecommissionLayered(primary, extraProof: extraProof),
      );
    }

    return EditChallengePage(
      key: const ValueKey('do-stage-only-primary'),
      editId: '',
      kind: 'DECOMMISSION',
      sentence: "Removing device owner clears Lock-In's strongest hold on this phone.",
      onUnlock: (proof) =>
          ref.read(enforcerProvider).requestDecommissionLayered(proof),
    );
  }
}

String waitLabel(int minutes) {
  if (minutes <= 0) return 'No wait';
  if (minutes == 1) return '1 minute';
  if (minutes == 60) return '1 hour';
  if (minutes % 1440 == 0) {
    final days = minutes ~/ 1440;
    return days == 1 ? '1 day' : '$days days';
  }
  if (minutes % 60 == 0) {
    final hours = minutes ~/ 60;
    return hours == 1 ? '1 hour' : '$hours hours';
  }
  return '$minutes minutes';
}
