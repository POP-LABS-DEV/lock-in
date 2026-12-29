import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../buddy/buddy_provider.dart';
import '../buddy/ledger.dart';
import '../data/edit_result.dart';
import '../data/providers.dart';
import '../device/app_lock.dart';
import '../device/facts.dart';
import '../device/linux_device_api.dart';
import '../device/protection_facts.dart';
import '../rules/edit_outcome.dart';
import 'clock.dart';
import 'settings_page.dart';

String _phraseText(List<UnlockPath> paths) {
  for (final path in paths) {
    if (path.hasPhrase() && path.phrase.phrase.trim().isNotEmpty) {
      return path.phrase.phrase.trim();
    }
    if (path.hasWindow() &&
        path.window.hasPhrase() &&
        path.window.phrase.phrase.trim().isNotEmpty) {
      return path.window.phrase.phrase.trim();
    }
  }
  return '';
}

class TurnOffPage extends ConsumerStatefulWidget {
  const TurnOffPage({super.key, this.targetLevelId = ''});

  /// Empty lowers to Off. A named id lowers toward that level.
  final String targetLevelId;

  @override
  ConsumerState<TurnOffPage> createState() => _TurnOffPageState();
}

class _TurnOffPageState extends ConsumerState<TurnOffPage> {
  final _passphrase = TextEditingController();
  final _sentence = TextEditingController();
  final _trusted = TextEditingController();
  final _typed = TextEditingController();
  Commitment? _commitment;
  String? _fault;
  String? _passphraseFault;
  String? _sentenceFault;
  String? _trustedFault;
  String? _typedFault;
  String? _biometricFault;
  String _shown = '';
  var _passphraseOk = false;
  var _sentenceOk = false;
  var _trustedOk = false;
  var _typedOk = false;
  var _biometricOk = false;
  var _buddyOk = false;
  var _buddyCheck = 0;
  var _ready = false;
  var _busy = false;
  String? _routeId;
  Timer? _timer;
  var _rearmMinutes = 0;

  void _onFieldChanged() {
    if (mounted) setState(() {});
  }

  @override
  void initState() {
    super.initState();
    _passphrase.addListener(_onFieldChanged);
    _sentence.addListener(_onFieldChanged);
    _trusted.addListener(_onFieldChanged);
    _typed.addListener(_onFieldChanged);
    unawaited(_load());
  }

  @override
  void dispose() {
    _timer?.cancel();
    _passphrase.removeListener(_onFieldChanged);
    _sentence.removeListener(_onFieldChanged);
    _trusted.removeListener(_onFieldChanged);
    _typed.removeListener(_onFieldChanged);
    _passphrase.dispose();
    _sentence.dispose();
    _trusted.dispose();
    _typed.dispose();
    super.dispose();
  }

  int _now() => ref.read(settingsClockProvider)();

  int _offset() => ref.read(settingsOffsetProvider)();

  String _offRoute(CommitmentLevel? level) {
    if (level == null || !level.hasUnlock()) return '';
    final routes = level.unlock.routes;
    if (routes.length == 1) return routes.first.id;
    if (routes.length > 1) return _routeId ?? '';
    return '';
  }

  List<UnlockPath> _scope(CommitmentLevel? level) {
    if (level == null || !level.hasUnlock()) return const [];
    final routes = level.unlock.routes;
    if (routes.length > 1) {
      final id = _routeId;
      if (id == null) return const [];
      for (final route in routes) {
        if (route.id == id) return _exceptWait(route.steps);
      }
      return const [];
    }
    if (routes.length == 1) return _exceptWait(routes.first.steps);
    return level.unlock.paths;
  }

  List<UnlockPath> _exceptWait(List<UnlockPath> steps) =>
      steps.where((step) => !step.hasWait()).toList(growable: false);

  void _choose(String? id) {
    setState(() {
      _routeId = id == null || id.isEmpty ? null : id;
      _passphraseOk = false;
      _sentenceOk = false;
      _trustedOk = false;
      _typedOk = false;
      _biometricOk = false;
      _buddyOk = false;
      _passphraseFault = null;
      _sentenceFault = null;
      _trustedFault = null;
      _typedFault = null;
      _biometricFault = null;
      _fault = null;
    });
  }

  Future<void> _loadTyped(Commitment commitment) async {
    if (!needsTyped(activeLevel(commitment))) {
      if (!mounted) return;
      setState(() => _shown = '');
      return;
    }
    try {
      final line = await ref.read(commitmentRepoProvider).typedChallenge();
      if (!mounted) return;
      setState(() => _shown = line);
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not read the string on this phone.');
    }
  }

  Future<void> _load() async {
    try {
      final bytes = await ref.read(commitmentRepoProvider).read();
      if (!mounted) return;
      final commitment = decodeCommitment(bytes);
      setState(() {
        _commitment = commitment;
        _ready = true;
        _fault = null;
      });
      _syncTimer(commitment);
      await _loadTyped(commitment);
      await _checkBuddy();
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _ready = true;
        _fault = 'Could not read the commitment on this phone.';
      });
    }
  }

  void _syncTimer(Commitment commitment) {
    final pending = waitPending(commitment);
    final waiting =
        pending && commitment.pending.eligibleAtUnixMs.toInt() > _now();
    if (!waiting) {
      _timer?.cancel();
      _timer = null;
      return;
    }
    _timer ??= Timer.periodic(const Duration(seconds: 1), (_) {
      if (!mounted) return;
      final current = _commitment;
      setState(() {});
      if (current != null) _syncTimer(current);
    });
  }

  int _currentDelay() {
    final current = _commitment;
    final active = current == null ? null : activeLevel(current);
    final routes = active != null && active.hasUnlock()
        ? active.unlock.routes
        : const <UnlockRoute>[];
    UnlockRoute? chosen;
    if (routes.length == 1) chosen = routes.first;
    if (routes.length > 1) {
      for (final route in routes) {
        if (route.id == _routeId) chosen = route;
      }
    }
    final routeMinutes = chosen == null ? 0 : routeWaitMinutes(chosen);
    return routeMinutes > 0 ? routeMinutes : (active?.lowerDelayMinutes ?? 0);
  }

  bool _allStepsDone() {
    final current = _commitment;
    if (current == null) return false;
    final active = activeLevel(current);
    if (!protectionOn(current) || lowerTarget(current) == null) return false;
    final routes = active != null && active.hasUnlock()
        ? active.unlock.routes
        : const <UnlockRoute>[];
    if (routes.length > 1 && _routeId == null) return false;
    final now = _now();
    final offset = _offset();
    final scope = _scope(active);
    if (scope.any((path) => unlockPathClosed(path, now, offset))) return false;
    final passphraseClosed = scope.any(
      (path) =>
          path.hasWindow() &&
          path.window.hasPassword() &&
          unlockPathClosed(path, now, offset),
    );
    final buddyClosed = scope.any(
      (path) =>
          path.hasWindow() &&
          path.window.hasBuddy() &&
          unlockPathClosed(path, now, offset),
    );
    bool step(bool Function(UnlockPath path) test) => scope.any(test);
    final passphrase = step(
      (path) =>
          path.hasPassword() || (path.hasWindow() && path.window.hasPassword()),
    );
    final phrase = step(
      (path) =>
          path.hasPhrase() || (path.hasWindow() && path.window.hasPhrase()),
    );
    final random = step((path) {
      final text = path.hasTypedText()
          ? path.typedText
          : (path.hasWindow() && path.window.hasTypedText()
                ? path.window.typedText
                : null);
      if (text == null) return false;
      return text.random &&
          text.custom.isEmpty &&
          text.length >= 64 &&
          text.length <= 3072;
    });
    final biometric = step(
      (path) =>
          path.hasBiometric() ||
          (path.hasWindow() && path.window.hasBiometric()),
    );
    final trusted = step(
      (path) =>
          path.hasTrustedPerson() ||
          (path.hasWindow() && path.window.hasTrustedPerson()),
    );
    final buddy = step(
      (path) => path.hasBuddy() || (path.hasWindow() && path.window.hasBuddy()),
    );
    final ledger = ref.read(buddyLedgerProvider);
    final linked = buddyLinked(ledger);
    final offline =
        routes.isEmpty &&
        offlineStackOpen(
          active,
          linked: linked,
          reachable: ledger.relayReachable,
          lostAt: ledger.relayLostAtUnixMs,
          nowMs: now,
        );
    final showPassphrase = offline ? offlineHasPassphrase(active) : passphrase;
    final passphraseHeld = offline ? false : passphraseClosed;
    final passphraseDone =
        !showPassphrase || (_passphraseOk && !passphraseHeld);
    final sentenceDone = offline || !phrase || _sentenceOk;
    final typedDone = offline || !random || _typedOk;
    final biometricDone = offline || !biometric || _biometricOk;
    final buddyDone =
        offline || !buddy || (!buddyClosed && (_buddyOk || !linked));
    final andRequired = offline
        ? showPassphrase
        : passphrase || phrase || random || biometric || buddy;
    final andCleared = offline
        ? passphraseDone
        : andRequired &&
              passphraseDone &&
              sentenceDone &&
              typedDone &&
              biometricDone &&
              buddyDone;
    final trustedCleared = trusted && _trustedOk;
    return routes.isNotEmpty
        ? passphraseDone &&
              sentenceDone &&
              typedDone &&
              biometricDone &&
              buddyDone &&
              (!trusted || trustedCleared)
        : andCleared;
  }

  Future<void> _check() async {
    final text = _passphrase.text.trim();
    if (text.isEmpty) return;
    setState(() => _busy = true);
    final ok = await ref
        .read(commitmentRepoProvider)
        .checkPassphrase(
          text,
          _now(),
          utcOffsetMinutes: _offset(),
          routeId: _offRoute(
            _commitment == null ? null : activeLevel(_commitment!),
          ),
        )
        .catchError((Object _) => false);
    if (!mounted) return;
    setState(() {
      _busy = false;
      _passphraseOk = ok;
      _passphraseFault = ok ? null : 'That passphrase is wrong.';
    });
    if (ok && _allStepsDone()) {
      await _start(_currentDelay());
    }
  }

  Future<void> _checkSentence() async {
    final text = _sentence.text.trim();
    if (text.isEmpty) return;
    setState(() => _busy = true);
    final ok = await ref
        .read(commitmentRepoProvider)
        .checkSentence(
          text,
          _now(),
          utcOffsetMinutes: _offset(),
          routeId: _offRoute(
            _commitment == null ? null : activeLevel(_commitment!),
          ),
        )
        .catchError((Object _) => false);
    if (!mounted) return;
    setState(() {
      _busy = false;
      _sentenceOk = ok;
      _sentenceFault = ok ? null : 'That custom text is wrong.';
    });
    if (ok && _allStepsDone()) {
      await _start(_currentDelay());
    }
  }

  Future<void> _checkTrusted() async {
    final text = _trusted.text.trim();
    if (text.isEmpty) return;
    setState(() => _busy = true);
    final ok = await ref
        .read(commitmentRepoProvider)
        .checkTrustedSecret(
          text,
          _now(),
          utcOffsetMinutes: _offset(),
          routeId: _offRoute(
            _commitment == null ? null : activeLevel(_commitment!),
          ),
        )
        .catchError((Object _) => false);
    if (!mounted) return;
    setState(() {
      _busy = false;
      _trustedOk = ok;
      _trustedFault = ok ? null : "That trusted person's secret is wrong.";
    });
    if (ok && _allStepsDone()) {
      await _start(_currentDelay());
    }
  }

  Future<void> _checkTyped() async {
    final text = _typed.text;
    if (text.isEmpty || _shown.isEmpty) return;
    setState(() => _busy = true);
    final ok = await ref
        .read(commitmentRepoProvider)
        .checkTyped(text, _now())
        .catchError((Object _) => false);
    if (!mounted) return;
    setState(() {
      _busy = false;
      _typedOk = ok;
      _typedFault = ok ? null : 'That string is wrong.';
    });
    if (ok && _allStepsDone()) {
      await _start(_currentDelay());
    }
  }

  Future<void> _checkBiometric() async {
    if (_busy) return;
    setState(() => _busy = true);
    final ok = await authenticateDeviceLock();
    if (!mounted) return;
    setState(() {
      _busy = false;
      _biometricOk = ok;
      _biometricFault = ok ? null : 'Device lock was not confirmed.';
    });
    if (ok && _allStepsDone()) {
      await _start(_currentDelay());
    }
  }

  Future<void> _start(int delayMinutes) async {
    final current = _commitment;
    final level = current == null ? null : activeLevel(current);
    if (nfcOnly(level)) {
      setState(() => _fault = protectionRefusal('nfc_required'));
      return;
    }
    if (qrOnly(level)) {
      setState(() => _fault = protectionRefusal('qr_required'));
      return;
    }
    if (qrRoutesAllMixed(level)) {
      setState(() => _fault = protectionRefusal('mixed_qr'));
      return;
    }
    setState(() => _busy = true);
    final repo = ref.read(commitmentRepoProvider);
    final ledger = ref.read(buddyLedgerProvider);
    final now = _now();
    final activeNow = current == null ? null : activeLevel(current);
    final routes = activeNow != null && activeNow.hasUnlock()
        ? activeNow.unlock.routes
        : const <UnlockRoute>[];
    final offline =
        routes.isEmpty &&
        offlineStackOpen(
          activeNow,
          linked: buddyLinked(ledger),
          reachable: ledger.relayReachable,
          lostAt: ledger.relayLostAtUnixMs,
          nowMs: now,
        );
    final scope = _scope(activeNow);
    final requiresBiometric =
        !offline &&
        scope.any(
          (path) =>
              path.hasBiometric() ||
              (path.hasWindow() && path.window.hasBiometric()),
        );
    if (requiresBiometric && !_biometricOk) {
      final ok = await authenticateDeviceLock();
      if (!mounted) return;
      if (!ok) {
        setState(() {
          _busy = false;
          _biometricFault = 'Device lock was not confirmed.';
          _fault = 'Confirm your device lock first.';
        });
        return;
      }
      _biometricOk = true;
    }
    if (waitRoute(activeNow) == null &&
        offlineStackOpen(
          activeNow,
          linked: buddyLinked(ledger),
          reachable: ledger.relayReachable,
          lostAt: ledger.relayLostAtUnixMs,
          nowMs: now,
        )) {
      await repo.noteRelay(false, ledger.relayLostAtUnixMs);
    }
    var result = await repo.requestOff(
      _passphrase.text.trim(),
      protectionBuddyProof(ledger),
      buddyLinked(ledger),
      now,
      sentence: _sentence.text.trim(),
      trustedSecret: _trusted.text.trim(),
      typed: _typed.text,
      utcOffsetMinutes: _offset(),
      routeId: _offRoute(activeNow),
      targetLevelId: widget.targetLevelId,
    );
    if (result.ok && delayMinutes <= 0) {
      final after = decodeCommitment(await repo.read());
      final pending = waitPending(after);
      if (pending && after.pending.eligibleAtUnixMs.toInt() <= _now()) {
        result = await repo.completeLower(_now());
      }
    }
    if (!mounted) return;
    setState(() => _busy = false);
    await _finish(result);
  }

  Future<void> _complete() async {
    if (_busy) return;
    setState(() => _busy = true);
    final result = await ref.read(commitmentRepoProvider).completeLower(_now());
    if (!mounted) return;
    setState(() => _busy = false);
    await _finish(result);
  }

  Future<void> _finish(EditResult result) async {
    if (!result.ok) {
      final reason = result.reason ?? '';
      if (reason.contains('nothing_pending')) {
        await _load();
        if (!mounted) return;
        final current = _commitment;
        if (current != null && !waitPending(current)) return;
        setState(() => _fault = 'Protection did not turn off.');
        return;
      }
      setState(() => _fault = protectionRefusal(reason));
      return;
    }
    _passphrase.clear();
    _passphraseOk = false;
    _sentence.clear();
    _sentenceOk = false;
    _trusted.clear();
    _trustedOk = false;
    _typed.clear();
    _typedOk = false;
    _biometricOk = false;
    _biometricFault = null;
    _buddyOk = false;
    _shown = '';
    final wantedRearmMinutes = _rearmMinutes;
    _rearmMinutes = 0;
    await _load();
    if (wantedRearmMinutes > 0 && widget.targetLevelId.isEmpty) {
      final after = _commitment;
      if (after != null && !protectionOn(after)) {
        try {
          await ref
              .read(policyRepoProvider)
              .scheduleRearm(
                entity: 'general_protection',
                entityId: 'device',
                rearmAtUnixMs: _now() + wantedRearmMinutes * 60000,
                label: 'General Protection',
              );
        } catch (_) {}
      }
    }
    // Push bundle to update NetworkControls (requireVpn, guardUpstreams)
    // after protection level changes.
    try {
      final bundle = await ref.read(policyRepoProvider).readBundle();
      if (bundle.isNotEmpty) {
        await defaultDeviceApi().pushBundle(bundle);
      }
    } catch (_) {}
  }

  Future<void> _checkBuddy() async {
    final generation = ++_buddyCheck;
    final ledger = ref.read(buddyLedgerProvider);
    final proof = protectionBuddyProof(ledger);
    if (!buddyLinked(ledger) || proof.isEmpty) {
      if (!mounted || generation != _buddyCheck) return;
      setState(() => _buddyOk = false);
      return;
    }
    final ok = await ref
        .read(commitmentRepoProvider)
        .checkBuddy(proof, _now(), utcOffsetMinutes: _offset())
        .catchError((Object _) => false);
    if (!mounted || generation != _buddyCheck) return;
    setState(() => _buddyOk = ok);
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(buddyLedgerProvider, (_, _) {
      unawaited(_checkBuddy());
    });
    final commitment = _commitment;
    if (!_ready || commitment == null) {
      return LockinScaffold(
        title: 'Turn off protection',
        onBack: () => settingsBack(context),
        body: Center(child: Text(_fault ?? 'Reading this phone.')),
      );
    }
    final ledger = ref.watch(buddyLedgerProvider);
    final view = _view(commitment, ledger);
    return TurnOffWaitScreen(
      onBack: () => settingsBack(context),
      headline: view.headline,
      body: view.body,
      countdown: view.countdown,
      losses: view.losses,
      steps: view.steps,
      barriers: view.barriers,
      rearmControl: view.rearmControl,
      primaryLabel: view.primary,
      backLabel: view.backLabel,
      note: _fault ?? view.note,
      onPrimary: _busy ? null : view.onPrimary,
    );
  }

  _TurnOffView _view(Commitment commitment, BuddyLedger ledger) {
    final losses = [
      for (final line in enforcedLines(activeProtections(commitment)))
        TurnOffLoss(
          icon: line.icon,
          title: line.title,
          subtitle: 'Stops when protection turns off',
        ),
    ];
    if (waitPending(commitment)) return _waiting(commitment, losses);
    final active = activeLevel(commitment);
    if (!protectionOn(commitment) || lowerTarget(commitment) == null) {
      return _TurnOffView(
        headline: 'Protection is off',
        body: 'There is nothing to turn off. Rules still run.',
        losses: const [],
        steps: const [],
        note: null,
        onPrimary: null,
      );
    }
    if (nfcOnly(active)) {
      return _TurnOffView(
        headline: 'Hold the Lock-In tag',
        body: 'Turning it off takes the NFC tag.',
        losses: losses,
        steps: const [],
        primary: 'Hold the tag',
        note: 'An empty passphrase does not turn this off.',
        onPrimary: () => unawaited(context.push('/settings/nfc')),
      );
    }
    if (qrOnly(active)) {
      return _TurnOffView(
        headline: 'Scan the Lock-In code',
        body: 'Turning it off takes the QR code.',
        losses: losses,
        steps: const [],
        primary: 'Scan the code',
        note: 'An empty passphrase does not turn this off.',
        onPrimary: () => unawaited(context.push('/settings/qr')),
      );
    }
    if (qrRoutesAllMixed(active)) {
      return _TurnOffView(
        headline: 'That way cannot be used',
        body: 'A QR code cannot share a way with another step.',
        losses: losses,
        steps: const [],
        note: protectionRefusal('mixed_qr'),
        onPrimary: null,
      );
    }
    final routes = active != null && active.hasUnlock()
        ? active.unlock.routes
        : const <UnlockRoute>[];
    if (routes.length > 1 && _routeId == null) {
      return _TurnOffView(
        headline: 'Which way',
        body: 'Any one way turns it off. Every step in that way has to pass.',
        losses: losses,
        steps: const [],
        barriers: [
          for (final route in routes)
            BarrierCard(
              icon: Icons.alt_route_rounded,
              title: routeWayLabel(route),
              detail: 'Check only this way.',
              state: StageState.current,
              actionLabel: 'Use this way',
              onAction: () => _choose(route.id),
            ),
        ],
        note: 'Choosing a way does not start the wait.',
        onPrimary: null,
      );
    }
    final now = _now();
    final offset = _offset();
    final scope = _scope(active);
    final closed = scope.any((path) => unlockPathClosed(path, now, offset));
    final passphraseClosed = scope.any(
      (path) =>
          path.hasWindow() &&
          path.window.hasPassword() &&
          unlockPathClosed(path, now, offset),
    );
    final buddyClosed = scope.any(
      (path) =>
          path.hasWindow() &&
          path.window.hasBuddy() &&
          unlockPathClosed(path, now, offset),
    );
    bool step(bool Function(UnlockPath path) test) => scope.any(test);
    final passphrase = step(
      (path) =>
          path.hasPassword() || (path.hasWindow() && path.window.hasPassword()),
    );
    final phrase = step(
      (path) =>
          path.hasPhrase() || (path.hasWindow() && path.window.hasPhrase()),
    );
    final random = step((path) {
      final text = path.hasTypedText()
          ? path.typedText
          : (path.hasWindow() && path.window.hasTypedText()
                ? path.window.typedText
                : null);
      if (text == null) return false;
      return text.random &&
          text.custom.isEmpty &&
          text.length >= 64 &&
          text.length <= 3072;
    });
    final trusted = step(
      (path) =>
          path.hasTrustedPerson() ||
          (path.hasWindow() && path.window.hasTrustedPerson()),
    );
    final biometric = step(
      (path) =>
          path.hasBiometric() ||
          (path.hasWindow() && path.window.hasBiometric()),
    );
    final buddy = step(
      (path) => path.hasBuddy() || (path.hasWindow() && path.window.hasBuddy()),
    );
    final qrHere = step(
      (path) => path.hasQrKey() || (path.hasWindow() && path.window.hasQrKey()),
    );
    final targetPhrase = _phraseText(scope);
    UnlockRoute? chosen;
    if (routes.length == 1) chosen = routes.first;
    if (routes.length > 1) {
      for (final route in routes) {
        if (route.id == _routeId) chosen = route;
      }
    }
    final routeMinutes = chosen == null ? 0 : routeWaitMinutes(chosen);
    final delay = routeMinutes > 0
        ? routeMinutes
        : (active?.lowerDelayMinutes ?? 0);
    final linked = buddyLinked(ledger);
    final offline =
        routes.isEmpty &&
        offlineStackOpen(
          active,
          linked: linked,
          reachable: ledger.relayReachable,
          lostAt: ledger.relayLostAtUnixMs,
          nowMs: now,
        );
    final showPassphrase = offline ? offlineHasPassphrase(active) : passphrase;
    final passphraseHeld = offline ? false : passphraseClosed;
    final passphraseDone =
        !showPassphrase || (_passphraseOk && !passphraseHeld);
    final sentenceDone = offline || !phrase || _sentenceOk;
    final typedDone = offline || !random || _typedOk;
    final biometricDone = offline || !biometric || _biometricOk;
    final buddyDone =
        offline || !buddy || (!buddyClosed && (_buddyOk || !linked));
    final beforeTyped = passphraseDone && sentenceDone;
    final beforeBuddy = beforeTyped && typedDone && biometricDone;
    final andRequired = offline
        ? showPassphrase
        : passphrase || phrase || random || biometric || buddy;
    final andCleared = offline
        ? passphraseDone
        : andRequired &&
              passphraseDone &&
              sentenceDone &&
              typedDone &&
              biometricDone &&
              buddyDone;
    final trustedCleared = trusted && _trustedOk;
    final cleared =
        !closed &&
        (routes.isNotEmpty
            ? passphraseDone &&
                  sentenceDone &&
                  typedDone &&
                  biometricDone &&
                  buddyDone &&
                  (!trusted || trustedCleared)
            : (trustedCleared || andCleared || (!trusted && !andRequired)));
    final passphraseReady =
        !showPassphrase ||
        passphraseDone ||
        (_passphrase.text.trim().isNotEmpty && !passphraseHeld);
    final sentenceReady =
        offline || !phrase || _sentenceOk || _sentence.text.trim().isNotEmpty;
    final typedReady = offline || !random || _typedOk || _typed.text.isNotEmpty;
    final trustedReady =
        !trusted || _trustedOk || _trusted.text.trim().isNotEmpty;
    final andReady = offline
        ? passphraseReady
        : andRequired &&
              passphraseReady &&
              sentenceReady &&
              typedReady &&
              buddyDone;
    final canSubmit =
        cleared ||
        (!closed &&
            (routes.isNotEmpty
                ? passphraseReady &&
                      sentenceReady &&
                      typedReady &&
                      buddyDone &&
                      trustedReady
                : ((trusted &&
                          (_trustedOk || _trusted.text.trim().isNotEmpty)) ||
                      andReady ||
                      (!trusted && !andRequired))));
    final name = ledger.partnership.partnerDisplayName;
    final barriers = <Widget>[
      if (routes.length > 1)
        BarrierCard(
          icon: Icons.alt_route_rounded,
          title: 'Other way',
          detail: 'Check a different way. This does not start the wait.',
          state: StageState.current,
          actionLabel: 'Choose again',
          onAction: () => _choose(null),
        ),
      if (showPassphrase)
        BarrierCard(
          icon: Icons.key_rounded,
          title: 'Passphrase',
          detail: passphraseHeld
              ? 'Closed until the window opens.'
              : _passphraseOk
              ? 'Checked on this phone.'
              : 'The one you set when protection turned on.',
          state: passphraseHeld
              ? StageState.waiting
              : _passphraseOk
              ? StageState.done
              : StageState.current,
          actionLabel: passphraseHeld || _passphraseOk ? null : 'Check',
          onAction: _busy || passphraseHeld ? null : () => unawaited(_check()),
          child: passphraseHeld || _passphraseOk
              ? null
              : LockinSecretField(
                  hint: 'Passphrase',
                  controller: _passphrase,
                  error: _passphraseFault,
                  onSubmitted: (_) => unawaited(_check()),
                ),
        ),
      if (phrase && !offline)
        BarrierCard(
          icon: Icons.notes_rounded,
          title: 'Custom text',
          detail: _sentenceOk
              ? 'Checked on this phone.'
              : (targetPhrase.isNotEmpty
                    ? 'Type the custom text below.'
                    : 'Type the custom text you set when protection turned on.'),
          state: _sentenceOk
              ? StageState.done
              : (passphraseDone ? StageState.current : StageState.waiting),
          actionLabel: _sentenceOk || !passphraseDone ? null : 'Check',
          onAction: _busy || !passphraseDone
              ? null
              : () => unawaited(_checkSentence()),
          child: _sentenceOk || !passphraseDone
              ? null
              : targetPhrase.isNotEmpty
              ? LockinSentenceField(
                  key: const Key('sentence-challenge'),
                  target: targetPhrase,
                  controller: _sentence,
                  error: _sentenceFault,
                  onSubmitted: (_) => unawaited(_checkSentence()),
                )
              : LockinTextField(
                  hint: 'Custom text',
                  controller: _sentence,
                  minLines: 1,
                  error: _sentenceFault,
                  onSubmitted: (_) => unawaited(_checkSentence()),
                ),
        ),
      if (random && !offline)
        BarrierCard(
          icon: Icons.shuffle_rounded,
          title: 'Random string',
          detail: _typedOk
              ? 'Checked on this phone.'
              : (_shown.isEmpty
                    ? 'Reading the string on this phone.'
                    : 'Type the string below. Paste is off.'),
          state: _typedOk
              ? StageState.done
              : (beforeTyped ? StageState.current : StageState.waiting),
          actionLabel: _typedOk || !beforeTyped || _shown.isEmpty
              ? null
              : 'Check',
          onAction: _busy || !beforeTyped || _shown.isEmpty
              ? null
              : () => unawaited(_checkTyped()),
          child: _typedOk || !beforeTyped
              ? null
              : LockinTypeLine(
                  shown: _shown,
                  hint: 'Type that string',
                  controller: _typed,
                  error: _typedFault,
                  onSubmitted: (_) => unawaited(_checkTyped()),
                ),
        ),
      if (biometric && !offline)
        BarrierCard(
          icon: Icons.fingerprint,
          title: 'Device lock',
          detail: _biometricOk
              ? 'Checked on this phone.'
              : (_biometricFault ??
                    deviceLockAsk(
                      phone: 'Use your fingerprint, face, or screen lock.',
                    )),
          state: _biometricOk ? StageState.done : StageState.current,
          actionLabel: _biometricOk ? null : 'Unlock',
          onAction: _busy ? null : () => unawaited(_checkBiometric()),
        ),
      if (offline)
        BarrierCard(
          icon: Icons.cloud_off_outlined,
          title: 'Relay is down',
          detail: showPassphrase
              ? 'Your passphrase, then a 1 hour wait. A buddy approval does not skip this.'
              : 'A 1 hour wait. A buddy approval does not skip this.',
          state: passphraseDone ? StageState.current : StageState.waiting,
        ),
      if (buddy && !offline)
        BarrierCard(
          icon: Icons.handshake_outlined,
          title: 'Buddy approval',
          detail: buddyClosed
              ? 'Closed until the window opens.'
              : !linked
              ? _unlinkedBuddy(passphrase, delay)
              : buddyDone
              ? '${name.isEmpty ? 'Your buddy' : name} approved.'
              : '${name.isEmpty ? 'Your buddy' : name} has to approve.',
          state: buddyDone
              ? StageState.done
              : (beforeBuddy ? StageState.current : StageState.waiting),
          actionLabel: buddyClosed || buddyDone || !beforeBuddy
              ? null
              : (linked ? 'Ask' : 'Pair'),
          onAction: buddyClosed
              ? null
              : () => linked
                    ? openGrant(context, protectionGrantKind)
                    : unawaited(context.push('/buddy/pair')),
        ),
      if (trusted)
        BarrierCard(
          icon: Icons.person_outline_rounded,
          title: "Trusted person's secret",
          detail: _trustedOk
              ? 'Checked on this phone.'
              : (routes.isEmpty && andRequired
                    ? 'Or type the secret someone else holds.'
                    : 'The one set when protection turned on.'),
          state: _trustedOk ? StageState.done : StageState.current,
          actionLabel: _trustedOk ? null : 'Check',
          onAction: _busy ? null : () => unawaited(_checkTrusted()),
          child: _trustedOk
              ? null
              : LockinSecretField(
                  hint: "Trusted person's secret",
                  controller: _trusted,
                  error: _trustedFault,
                  onSubmitted: (_) => unawaited(_checkTrusted()),
                ),
        ),
      if (qrHere)
        BarrierCard(
          icon: Icons.qr_code_rounded,
          title: 'QR code',
          detail: 'Or scan the code. That way has no wait.',
          state: StageState.current,
          actionLabel: 'Scan',
          onAction: () => unawaited(context.push('/settings/qr')),
        ),
      BarrierCard(
        icon: Icons.hourglass_bottom_rounded,
        title: delay > 0 ? 'Wait ${delayLabel(delay)}' : 'No wait',
        detail: closed
            ? 'The wait does not start while a window is closed.'
            : delay > 0
            ? 'Protection stays on until the wait ends.'
            : 'Protection turns off as soon as the rest pass.',
        state: cleared ? StageState.current : StageState.waiting,
      ),
    ];
    return _TurnOffView(
      headline: 'Every Block On This Level Stops',
      body: offline
          ? _offlineBody(showPassphrase, delay)
          : routes.length > 1 && _routeId == null
          ? 'Complete any one way below (OR). All steps inside the chosen way must pass (AND).'
          : unlockSummary(active),
      losses: losses,
      steps: const [],
      barriers: barriers,
      rearmControl: widget.targetLevelId.isEmpty
          ? RearmTimerSlider(
              minutes: _rearmMinutes,
              title: 'Auto-rearm general protection',
              onChanged: (minutes) => setState(() => _rearmMinutes = minutes),
            )
          : null,
      primary: delay > 0 ? 'Start the wait' : 'Turn protection off',
      note: closed
          ? 'That way is closed until its window opens.'
          : cleared
          ? 'Nothing changes until you press the button.'
          : trusted && andRequired
          ? "Use the trusted person's secret, or pass each step above."
          : trusted
          ? "Check the trusted person's secret first."
          : 'Pass each step above first.',
      onPrimary: canSubmit ? () => unawaited(_start(delay)) : null,
    );
  }

  bool _zeroWait(Commitment commitment) =>
      waitPending(commitment) &&
      commitment.pending.requestedAtUnixMs ==
          commitment.pending.eligibleAtUnixMs;

  _TurnOffView _waiting(Commitment commitment, List<TurnOffLoss> losses) {
    if (_zeroWait(commitment)) {
      return _TurnOffView(
        headline: 'Turn protection off',
        body: 'The checks passed. The blocks below stop.',
        losses: losses,
        steps: const [
          TimelineStep(
            title: 'Checks passed',
            detail: 'There is no wait on this level.',
            state: StageState.done,
          ),
          TimelineStep(
            title: 'Protection turns off',
            detail: 'Rules keep running after that.',
            state: StageState.current,
          ),
        ],
        primary: 'Turn it off now',
        note: null,
        onPrimary: () => unawaited(_complete()),
      );
    }
    final remaining = commitment.pending.eligibleAtUnixMs.toInt() - _now();
    final over = remaining <= 0;
    return _TurnOffView(
      headline: over ? 'The wait is over' : 'Protection is turning off',
      body: over
          ? 'Turn it off now. The blocks below stop.'
          : 'Protection stays on until the wait ends.',
      countdown: timeLeft(remaining),
      losses: losses,
      steps: [
        const TimelineStep(
          title: 'Wait started',
          detail: 'Every step before the wait passed.',
          state: StageState.done,
        ),
        TimelineStep(
          title: over ? 'Wait finished' : timeLeft(remaining),
          detail: 'Protection stays on during the wait.',
          state: over ? StageState.done : StageState.current,
        ),
        TimelineStep(
          title: 'Protection turns off',
          detail: 'Rules keep running after that.',
          state: over ? StageState.current : StageState.waiting,
        ),
      ],
      primary: over ? 'Turn it off now' : null,
      backLabel: over ? 'Keep Protection On' : 'Back',
      note: over ? null : 'The wait keeps running if you leave this screen.',
      onPrimary: over ? () => unawaited(_complete()) : null,
    );
  }
}

String _offlineBody(bool passphrase, int delay) {
  final level = delay > 0 ? ', then a ${delayLabel(delay)} wait' : '';
  if (passphrase) {
    return 'The relay has been down for 15 minutes. Turning it off takes your passphrase, then a 1 hour wait$level.';
  }
  return 'The relay has been down for 15 minutes. Turning it off takes a 1 hour wait$level.';
}

String _unlinkedBuddy(bool passphrase, int delay) {
  if (passphrase && delay > 0) {
    return 'No buddy is linked, so this step is skipped. Your passphrase and the wait still apply.';
  }
  if (passphrase) {
    return 'No buddy is linked, so this step is skipped. Your passphrase still applies.';
  }
  if (delay > 0) {
    return 'No buddy is linked, so this step is skipped. The wait still applies.';
  }
  return 'No buddy is linked, so this step is skipped.';
}

class _TurnOffView {
  const _TurnOffView({
    required this.headline,
    required this.body,
    required this.losses,
    required this.steps,
    required this.note,
    required this.onPrimary,
    this.barriers = const [],
    this.rearmControl,
    this.countdown,
    this.primary,
    this.backLabel = 'Keep Protection On',
  });

  final String headline;
  final String body;
  final String? countdown;
  final List<TurnOffLoss> losses;
  final List<TimelineStep> steps;
  final List<Widget> barriers;
  final Widget? rearmControl;
  final String? primary;
  final String backLabel;
  final String? note;
  final VoidCallback? onPrimary;
}
