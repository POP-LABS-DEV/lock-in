import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../buddy/buddy_provider.dart';
import '../buddy/session.dart';
import '../data/edit_result.dart';
import '../data/providers.dart';
import '../device/app_lock.dart';
import '../device/facts.dart';
import '../device/protection_facts.dart';
import '../rules/edit_outcome.dart';
import 'clock.dart';

part 'edit_challenge_view.dart';

/// One queued change. Passing it writes that change and leaves the lock on.
class EditChallengePage extends ConsumerStatefulWidget {
  const EditChallengePage({
    super.key,
    required this.editId,
    required this.kind,
    required this.sentence,
    this.entity = '',
    this.onUnlock,
    this.overrideStack,
    this.customHeadline,
    this.loadTypedChallenge,
    this.popOnUnlock = true,
  });

  final String editId;
  final String kind;
  final String sentence;
  final String entity;
  final Future<int> Function(AlarmUnlockProof proof)? onUnlock;
  final BarrierStack? overrideStack;
  final String? customHeadline;
  final Future<String> Function()? loadTypedChallenge;
  final bool popOnUnlock;

  @override
  ConsumerState<EditChallengePage> createState() => _EditChallengePageState();
}

class _EditChallengePageState extends ConsumerState<EditChallengePage> {
  final _passphrase = TextEditingController();
  final _sentence = TextEditingController();
  final _trusted = TextEditingController();
  final _typed = TextEditingController();
  Commitment? _commitment;
  String? _routeId;
  String? _fault;
  String _shown = '';
  var _biometricOk = false;
  var _busy = false;
  var _loaded = false;
  var _waitUntil = 0;
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  @override
  void dispose() {
    _timer?.cancel();
    _passphrase.dispose();
    _sentence.dispose();
    _trusted.dispose();
    _typed.dispose();
    super.dispose();
  }

  int _now() => ref.read(settingsClockProvider)();
  int _offset() => ref.read(settingsOffsetProvider)();
  bool get _unclassified => widget.kind == 'UNCLASSIFIED';
  String get _headline =>
      widget.customHeadline ??
      (_unclassified
          ? 'This change is not simply more or less strict'
          : 'This removes a restriction');

  Future<void> _load() async {
    final commitment = decodeCommitment(
      await ref.read(commitmentRepoProvider).read(),
    );
    final effective = _effectiveLevel(activeLevel(commitment));
    var line = '';
    if (widget.loadTypedChallenge != null || needsTyped(effective)) {
      try {
        final loadTyped =
            widget.loadTypedChallenge ??
            () => ref.read(commitmentRepoProvider).typedChallenge();
        line = await loadTyped();
      } catch (_) {
        line = '';
      }
    }
    var waitUntil = 0;
    if (widget.onUnlock == null && widget.editId.isNotEmpty) {
      try {
        final bytes = await ref.read(policyRepoProvider).readPendingEdits();
        if (bytes.isNotEmpty) {
          final queue = PendingEdits.fromBuffer(bytes);
          for (final edit in queue.edits) {
            if (edit.id == widget.editId && edit.eligibleAtUnixMs.toInt() > 0) {
              waitUntil = edit.eligibleAtUnixMs.toInt();
              break;
            }
          }
        }
      } catch (_) {}
    }
    if (!mounted) return;
    setState(() {
      _commitment = commitment;
      _shown = line;
      _waitUntil = waitUntil;
      _loaded = true;
    });
    if (waitUntil > _now()) {
      _startCountdown();
    }
  }

  CommitmentLevel? _effectiveLevel(CommitmentLevel? active) {
    final custom = widget.overrideStack;
    if (custom == null) return active;
    return CommitmentLevel(
      id: active?.id ?? 'custom',
      rank: active?.rank ?? 1,
      unlock: custom,
    );
  }

  String _route(CommitmentLevel? level) {
    if (level == null || !level.hasUnlock()) return '';
    final routes = level.unlock.routes;
    return routes.length == 1 ? routes.first.id : (_routeId ?? '');
  }

  List<UnlockPath> _exceptWait(List<UnlockPath> steps) =>
      steps.where((step) => !step.hasWait()).toList(growable: false);

  List<UnlockPath> _scopePaths(CommitmentLevel? level) {
    if (level == null || !level.hasUnlock()) return const [];
    final routes = level.unlock.routes;
    if (routes.length > 1) {
      for (final r in routes) {
        if (r.id == _routeId) return _exceptWait(r.steps);
      }
      return const [];
    }
    return routes.length == 1
        ? _exceptWait(routes.first.steps)
        : level.unlock.paths;
  }

  int _delayMinutes(CommitmentLevel? level) {
    if (level == null) return 0;
    final routes = level.hasUnlock()
        ? level.unlock.routes
        : const <UnlockRoute>[];
    UnlockRoute? chosen;
    if (routes.length == 1) chosen = routes.first;
    if (routes.length > 1) {
      for (final r in routes) {
        if (r.id == _routeId) chosen = r;
      }
    }
    final routeMinutes = chosen == null ? 0 : routeWaitMinutes(chosen);
    if (routeMinutes > 0) return routeMinutes;
    return level.lowerDelayMinutes > 0 ? level.lowerDelayMinutes : 0;
  }

  Future<void> _promptBiometric() async {
    if (_busy) return;
    setState(() => _busy = true);
    final ok = await authenticateDeviceLock();
    if (!mounted) return;
    setState(() {
      _busy = false;
      _biometricOk = ok;
      _fault = ok ? null : 'Device lock was not confirmed.';
    });
    if (!ok) return;
    final active = _commitment == null ? null : activeLevel(_commitment!);
    final level = _effectiveLevel(active);
    final f = _challengeFlags(_scopePaths(level));
    final ready =
        (!f.pass || _passphrase.text.trim().isNotEmpty) &&
        (!f.phrase || _sentence.text.trim().isNotEmpty) &&
        (!(f.rand && _shown.isNotEmpty) || _typed.text.isNotEmpty) &&
        (!f.trusted || _trusted.text.trim().isNotEmpty);
    if (ready) await _continue();
  }

  Future<void> _continue() async {
    if (_busy) return;
    setState(() => _busy = true);
    final active = _commitment == null ? null : activeLevel(_commitment!);
    final level = _effectiveLevel(active);
    if (level != null &&
        _challengeFlags(_scopePaths(level)).bio &&
        !_biometricOk) {
      final bioOk = await authenticateDeviceLock();
      if (!mounted) return;
      if (!bioOk) {
        setState(() {
          _busy = false;
          _fault = 'Confirm your device lock first.';
        });
        return;
      }
      _biometricOk = true;
    }
    final unlock = widget.onUnlock;
    if (unlock != null) {
      await _runUnlock(unlock, level);
      return;
    }
    final ledger = ref.read(buddyLedgerProvider);
    final result = await ref
        .read(policyRepoProvider)
        .completeEdit(
          editId: widget.editId,
          passphrase: _passphrase.text.trim(),
          sentence: _sentence.text.trim(),
          grant: protectionBuddyProof(ledger),
          buddyLinked: buddyLinked(ledger),
          nowUnixMs: _now(),
          trustedSecret: _trusted.text.trim(),
          typed: _typed.text,
          utcOffsetMinutes: _offset(),
          routeId: _route(level),
        );
    if (!mounted) return;
    setState(() => _busy = false);
    if (result.challengeId != null && result.waitMinutes > 0) {
      _startWait(result.waitMinutes);
      return;
    }
    if (result.challengeId != null) {
      await _unlinkIfBuddy();
      if (mounted) _replace(result);
      return;
    }
    if (!result.ok) {
      final reason = result.reason?.trim();
      setState(() {
        _fault = (reason == null || reason.isEmpty)
            ? 'That did not pass.'
            : shownError(reason);
      });
      return;
    }
    await _unlinkIfBuddy();
    if (mounted) context.pop(true);
  }

  Future<void> _runUnlock(
    Future<int> Function(AlarmUnlockProof proof) unlock,
    CommitmentLevel? level,
  ) async {
    final ledger = ref.read(buddyLedgerProvider);
    try {
      final wait = await unlock(
        AlarmUnlockProof(
          passphrase: _passphrase.text.trim(),
          sentence: _sentence.text.trim(),
          grant: protectionBuddyProof(ledger),
          buddyLinked: buddyLinked(ledger),
          nowUnixMs: _now(),
          trustedSecret: _trusted.text.trim(),
          typed: _typed.text,
          utcOffsetMinutes: _offset(),
          routeId: _route(level),
        ),
      );
      if (!mounted) return;
      if (wait > 0) {
        _startWait(wait);
        return;
      }
      setState(() => _busy = false);
      if (widget.popOnUnlock) context.pop(true);
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _fault = shownError(error);
      });
    }
  }

  void _startWait(int minutes) {
    setState(() {
      _fault = null;
      _waitUntil = _now() + minutes * 60000;
    });
    _startCountdown();
  }

  void _startCountdown() {
    _timer?.cancel();
    _timer = Timer.periodic(const Duration(seconds: 1), (_) {
      if (!mounted) return;
      if (_now() >= _waitUntil) {
        _timer?.cancel();
        _timer = null;
        unawaited(_continue());
        return;
      }
      setState(() {});
    });
  }

  Future<void> _unlinkIfBuddy() async {
    if (widget.entity != 'buddy') return;
    final session = ref.read(buddySessionProvider);
    if (session is BuddySession) await session.unlink();
  }

  void _replace(EditResult r) => context.pushReplacement(
    Uri(
      path: '/settings/edit-challenge',
      queryParameters: {
        'id': r.challengeId ?? '',
        'kind': r.challengeKind ?? '',
        'sentence': r.sentence ?? '',
        'entity': r.entity,
      },
    ).toString(),
  );

  void _afterHeld(EditResult r) {
    if (widget.entity == 'buddy' && (r.ok || r.challengeId != null)) {
      unawaited(_unlinkIfBuddy());
    }
    if (r.challengeId != null) {
      _replace(r);
      return;
    }
    context.pop(true);
  }

  Future<void> _leave() async {
    if (_waitUntil > 0) {
      if (mounted) context.pop(false);
      return;
    }
    await _cancel();
  }

  Future<void> _cancel() async {
    if (widget.onUnlock == null) {
      await ref.read(policyRepoProvider).cancelEdit(widget.editId);
    }
    if (mounted) context.pop(false);
  }

  @override
  Widget build(BuildContext context) {
    Widget wrap(Widget child) => PopScope(
      canPop: false,
      onPopInvokedWithResult: (didPop, _) async {
        if (!didPop) await _leave();
      },
      child: child,
    );

    if (!_loaded && widget.overrideStack == null) {
      return wrap(
        LockinScaffold(
          title: 'This Change',
          onBack: () => unawaited(_leave()),
          body: const LockinBusy(label: 'Checking protection.'),
        ),
      );
    }

    final active = _commitment == null ? null : activeLevel(_commitment!);
    final level = _effectiveLevel(active);
    final sentence = widget.sentence.trim().isEmpty
        ? 'The lock stays on.'
        : '${widget.sentence.trim()} The lock stays on.';
    final routes = level != null && level.hasUnlock()
        ? level.unlock.routes
        : const <UnlockRoute>[];

    if (_waitUntil > 0) {
      final remaining = _waitUntil - _now();
      final over = remaining <= 0;
      final left = (remaining / 60000).ceil();
      return wrap(
        _EditChallengeFrame(
          unclassified: _unclassified,
          headline: over ? 'The wait is over' : _headline,
          sentence: sentence,
          fault: _fault,
          note: over
              ? null
              : 'The wait keeps running if you leave this screen.',
          waitLeft: over ? null : left,
          primary: over ? (_busy ? 'Finishing' : 'Finish This Change') : null,
          onPrimary: over && !_busy ? () => unawaited(_continue()) : null,
          cancelSecondary: !over,
          onBack: () => unawaited(_leave()),
          onCancel: () => unawaited(_cancel()),
        ),
      );
    }
    if (nfcOnly(level) || qrOnly(level)) {
      final nfc = nfcOnly(level);
      return wrap(
        _EditChallengeFrame(
          unclassified: _unclassified,
          headline: _headline,
          sentence: sentence,
          fault: _fault,
          primary: nfc ? 'Hold the tag' : 'Scan the code',
          onPrimary: () => unawaited(() async {
            final done = await context.push<EditResult>(
              '/settings/${nfc ? 'nfc' : 'qr'}?edit=${widget.editId}',
            );
            if (context.mounted && done != null) _afterHeld(done);
          }()),
          onBack: () => unawaited(_leave()),
          onCancel: () => unawaited(_cancel()),
        ),
      );
    }
    if (routes.length > 1 && _routeId == null) {
      return wrap(
        _EditChallengeFrame(
          unclassified: _unclassified,
          headline: _headline,
          sentence: sentence,
          fault: _fault,
          onBack: () => unawaited(_leave()),
          onCancel: () => unawaited(_cancel()),
          barriers: [
            const SectionLabel(text: 'Choose A Way'),
            for (final route in routes)
              BarrierCard(
                icon: Icons.alt_route_rounded,
                title: routeWayLabel(route),
                detail: 'Check only this way.',
                state: StageState.current,
                actionLabel: 'Use This Way',
                onAction: () => setState(() {
                  _routeId = route.id;
                  _biometricOk = false;
                }),
              ),
          ],
        ),
      );
    }
    final paths = _scopePaths(level);
    final flags = _challengeFlags(paths);
    final delay = _delayMinutes(level);
    final hasPreWait =
        flags.pass ||
        flags.phrase ||
        (flags.rand && _shown.isNotEmpty) ||
        flags.bio ||
        flags.trusted ||
        flags.buddy;
    final primaryLabel = _busy
        ? 'Checking'
        : (!hasPreWait && delay > 0 ? 'Start the wait' : 'Continue');
    return wrap(
      _EditChallengeFrame(
        unclassified: _unclassified,
        headline: _headline,
        sentence: sentence,
        fault: _fault,
        primary: primaryLabel,
        onPrimary: _busy ? null : () => unawaited(_continue()),
        onBack: () => unawaited(_leave()),
        onCancel: () => unawaited(_cancel()),
        barriers: _buildChallengeBarriers(
          context: context,
          flags: flags,
          delayMinutes: delay,
          targetPhrase: _phraseText(paths),
          shownRandom: _shown,
          hasMultipleRoutes: routes.length > 1,
          biometricOk: _biometricOk,
          busy: _busy,
          passphrase: _passphrase,
          sentence: _sentence,
          trusted: _trusted,
          typed: _typed,
          onSwitchRoute: () => setState(() {
            _routeId = null;
            _biometricOk = false;
          }),
          onSubmit: () => unawaited(_continue()),
          onBiometric: () => unawaited(_promptBiometric()),
        ),
      ),
    );
  }
}
