import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../device/app_lock.dart';
import '../device/facts.dart';
import '../device/protection_facts.dart';
import '../enforcer_provider.dart';
import '../settings/clock.dart';
import '../settings/edit_challenge_page.dart';

/// Night status and End tonight. The lock screen can show this without the
/// rest of the app. Ending tonight still has to pass Device Protection.
class NightRecovery extends ConsumerStatefulWidget {
  const NightRecovery({
    super.key,
    this.activeOnly = false,
    this.lockScreen = false,
    this.unlocking = false,
    this.onUnlock,
    this.openProtectedEnd,
  });

  final bool activeOnly;
  final bool lockScreen;
  final bool unlocking;
  final VoidCallback? onUnlock;

  /// Opens the protection challenge while the app stays locked underneath.
  final Future<void> Function()? openProtectedEnd;

  @override
  ConsumerState<NightRecovery> createState() => _NightRecoveryState();
}

class _NightRecoveryState extends ConsumerState<NightRecovery> {
  NightStatus? _status;
  Timer? _timer;
  bool _confirm = false;
  bool _busy = false;
  String? _error;
  int _revision = 0;

  @override
  void initState() {
    super.initState();
    unawaited(_refresh());
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  Future<void> _refresh() async {
    final revision = _revision;
    try {
      final next = await ref.read(enforcerProvider).nightStatus();
      if (mounted && !_busy && revision == _revision) {
        setState(() {
          _status = next;
          if (next.phase != NightPhase.NIGHT_PHASE_LIGHTS_OUT &&
              next.phase != NightPhase.NIGHT_PHASE_PASS) {
            _confirm = false;
          }
        });
      }
    } on Exception {
      // The service can be briefly unavailable during startup.
    } finally {
      if (mounted) {
        _timer?.cancel();
        _timer = Timer(const Duration(seconds: 5), () => unawaited(_refresh()));
      }
    }
  }

  Future<bool> _protectionOn() async {
    try {
      final commitment = decodeCommitment(
        await ref.read(commitmentRepoProvider).read(),
      );
      return protectionOn(commitment);
    } on Exception {
      // A missed read must not end Night for free.
      return true;
    }
  }

  AlarmUnlockProof _proof() => AlarmUnlockProof(
    passphrase: '',
    sentence: '',
    grant: Uint8List(0),
    buddyLinked: false,
    nowUnixMs: ref.read(settingsClockProvider)(),
    trustedSecret: '',
    utcOffsetMinutes: ref.read(settingsOffsetProvider)(),
    routeId: '',
    typed: '',
  );

  Future<void> _end() async {
    if (_busy) return;
    if (!_confirm) {
      final protected = await _protectionOn();
      if (!mounted) return;
      if (protected) {
        final open = widget.openProtectedEnd;
        if (open != null) {
          await open();
        } else {
          await context.push<bool>('/rules/night/end');
        }
        if (mounted) unawaited(_refresh());
        return;
      }
      setState(() => _confirm = true);
      return;
    }
    setState(() {
      _busy = true;
      _error = null;
      _revision++;
    });
    try {
      final wait = await ref.read(enforcerProvider).disarmNight(_proof());
      if (!mounted) return;
      if (wait > 0) {
        setState(() => _error = 'Device Protection still has to pass.');
        return;
      }
      final next = await ref.read(enforcerProvider).nightStatus();
      if (mounted) setState(() => _status = next);
    } on Exception {
      if (mounted) {
        setState(() => _error = 'Night could not be ended. Try again.');
      }
    } finally {
      if (mounted) {
        setState(() {
          _busy = false;
          _confirm = false;
          _revision++;
        });
      }
    }
  }

  String _clock(int minute) => minuteLabel(minute);

  @override
  Widget build(BuildContext context) {
    final status = _status;
    final phase = status?.phase;
    final active =
        phase == NightPhase.NIGHT_PHASE_LIGHTS_OUT ||
        phase == NightPhase.NIGHT_PHASE_PASS;
    final disarmed = phase == NightPhase.NIGHT_PHASE_DISARMED;
    final occurrence = status != null && status.hasOccurrence()
        ? status.occurrence
        : null;
    final plan = status?.devicePlan.deviceSetup.overrideSchedule ?? false
        ? status!.devicePlan
        : status?.schedule;
    final until = occurrence != null && plan != null
        ? _clock(plan.wakeMinute)
        : null;
    final ended = until == null
        ? 'Ended tonight on this device'
        : 'Ended until $until';
    final onUntil = until == null
        ? 'Night Contract is on'
        : widget.lockScreen
        ? 'On until $until'
        : 'Night Contract is on until $until';
    final text = status == null
        ? 'Night Contract status is unavailable'
        : disarmed
        ? ended
        : occurrence == null || plan == null
        ? 'Night Contract is off on this device'
        : active
        ? onUntil
        : 'Next bedtime: ${_clock(plan.lightsOutMinute)}';
    final end = active ? () => unawaited(_end()) : null;
    if (widget.lockScreen) {
      return AppLockScreen(
        ask: deviceLockAsk(
          phone: 'Use your fingerprint, face, or screen lock to open Lock-In.',
        ),
        nightLine: status == null || (!active && !disarmed) ? null : text,
        canEnd: active,
        confirming: _confirm && active,
        busy: _busy,
        unlocking: widget.unlocking,
        error: _error,
        onEnd: end,
        onCancel: () => setState(() => _confirm = false),
        onUnlock: widget.unlocking ? null : widget.onUnlock,
      );
    }
    if (widget.activeOnly && !active && !disarmed) {
      return const SizedBox.shrink();
    }
    return NightStatusCard(
      status: text,
      confirming: _confirm && active,
      busy: _busy,
      error: _error,
      onEnd: end,
      onCancel: () => setState(() => _confirm = false),
    );
  }
}

/// The protection check for End tonight. The app lock stays as it was.
class NightEndPage extends ConsumerWidget {
  const NightEndPage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    return EditChallengePage(
      editId: '',
      kind: 'NIGHT',
      sentence: 'Night ends on this device until wake. Device Protection has to pass. Other rules stay on.',
      onUnlock: (proof) => ref.read(enforcerProvider).disarmNight(proof),
    );
  }
}
