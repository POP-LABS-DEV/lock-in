import 'dart:async';
import 'dart:typed_data';

import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../relay/bundle_merge.dart';
import '../relay/devices.dart';
import 'commitment_repo.dart';
import 'edit_result.dart';

class EnforcerCommitmentRepo implements CommitmentRepo {
  EnforcerCommitmentRepo(this._enforcer, {this.deviceLink, this.onChanged});

  final Enforcer _enforcer;
  DeviceLink? deviceLink;
  final Future<void> Function()? onChanged;

  @override
  Future<Uint8List> read() async {
    final commitment = await _enforcer.commitment();
    return commitment.writeToBuffer();
  }

  @override
  Future<EditResult> raise(String toLevelId, int nowUnixMs) {
    return _edit(() => _enforcer.raiseCommitment(toLevelId, nowUnixMs));
  }

  @override
  Future<EditResult> requestLower(String toLevelId, int nowUnixMs) {
    return _edit(() => _enforcer.requestLower(toLevelId, nowUnixMs));
  }

  @override
  Future<EditResult> completeLower(int nowUnixMs) {
    return _edit(() => _enforcer.completeLower(nowUnixMs));
  }

  @override
  Future<EditResult> turnOn({
    required String passphrase,
    required bool buddy,
    required int delayMinutes,
    required int nowUnixMs,
    String sentence = '',
    String trustedSecret = '',
    int typedLength = 0,
    int passphraseWindowStart = -1,
    int passphraseWindowEnd = 0,
    int passphraseWindowDays = 0,
    int buddyWindowStart = -1,
    int buddyWindowEnd = 0,
    int buddyWindowDays = 0,
  }) {
    return _edit(
      () => _enforcer.turnOnProtection(
        passphrase: passphrase,
        sentence: sentence,
        buddy: buddy,
        delayMinutes: delayMinutes,
        nowUnixMs: nowUnixMs,
        trustedSecret: trustedSecret,
        typedLength: typedLength,
        passphraseWindowStart: passphraseWindowStart,
        passphraseWindowEnd: passphraseWindowEnd,
        passphraseWindowDays: passphraseWindowDays,
        buddyWindowStart: buddyWindowStart,
        buddyWindowEnd: buddyWindowEnd,
        buddyWindowDays: buddyWindowDays,
      ),
    );
  }

  @override
  Future<EditResult> turnOnRoute({
    required String passphrase,
    required bool buddy,
    required int waitMinutes,
    required int nowUnixMs,
    required bool alone,
    String sentence = '',
    String trustedSecret = '',
    int typedLength = 0,
  }) {
    return _edit(
      () => _enforcer.turnOnProtectionRoute(
        passphrase: passphrase,
        sentence: sentence,
        buddy: buddy,
        waitMinutes: waitMinutes,
        nowUnixMs: nowUnixMs,
        trustedSecret: trustedSecret,
        alone: alone,
        typedLength: typedLength,
      ),
    );
  }

  @override
  Future<EditResult> turnOnWays(Uint8List plan, int nowUnixMs) {
    return _edit(() => _enforcer.turnOnProtectionWays(plan, nowUnixMs));
  }

  @override
  Future<EditResult> scheduleProtection(
    Uint8List plan,
    int activateAtUnixMs,
    int nowUnixMs,
  ) {
    return _edit(
      () => _enforcer.scheduleProtection(
        plan: plan,
        activateAtUnixMs: activateAtUnixMs,
        nowUnixMs: nowUnixMs,
      ),
    );
  }

  @override
  Future<EditResult> rescheduleProtection(int activateAtUnixMs, int nowUnixMs) {
    return _edit(
      () => _enforcer.rescheduleProtection(
        activateAtUnixMs: activateAtUnixMs,
        nowUnixMs: nowUnixMs,
      ),
    );
  }

  @override
  Future<EditResult> cancelScheduledProtection(int nowUnixMs) {
    return _edit(() => _enforcer.cancelScheduledProtection(nowUnixMs));
  }

  @override
  Future<bool> checkPassphrase(
    String passphrase,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
    String routeId = '',
  }) {
    return _enforcer.checkPassphrase(
      passphrase,
      nowUnixMs,
      utcOffsetMinutes: utcOffsetMinutes,
      routeId: routeId,
    );
  }

  @override
  Future<bool> checkSentence(
    String sentence,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
    String routeId = '',
  }) {
    return _enforcer.checkSentence(
      sentence,
      nowUnixMs,
      utcOffsetMinutes: utcOffsetMinutes,
      routeId: routeId,
    );
  }

  @override
  Future<bool> checkTrustedSecret(
    String secret,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
    String routeId = '',
  }) {
    return _enforcer.checkTrustedSecret(
      secret,
      nowUnixMs,
      utcOffsetMinutes: utcOffsetMinutes,
      routeId: routeId,
    );
  }

  @override
  Future<String> typedChallenge() => _enforcer.typedChallenge();

  @override
  Future<bool> checkTyped(String typed, int nowUnixMs) {
    return _enforcer.checkTyped(typed, nowUnixMs);
  }

  @override
  Future<bool> checkBuddy(
    Uint8List proof,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
  }) {
    return _enforcer.checkBuddy(
      proof,
      nowUnixMs,
      utcOffsetMinutes: utcOffsetMinutes,
    );
  }

  @override
  Future<EditResult> requestOff(
    String passphrase,
    Uint8List grant,
    bool buddyLinked,
    int nowUnixMs, {
    String sentence = '',
    String trustedSecret = '',
    String typed = '',
    int utcOffsetMinutes = 0,
    String routeId = '',
    String targetLevelId = '',
  }) {
    final target = targetLevelId.trim();
    if (target.isEmpty) {
      return _edit(
        () => _enforcer.requestProtectionOff(
          passphrase,
          sentence,
          grant,
          buddyLinked,
          nowUnixMs,
          trustedSecret: trustedSecret,
          typed: typed,
          utcOffsetMinutes: utcOffsetMinutes,
          routeId: routeId,
        ),
      );
    }
    return _edit(
      () => _enforcer.requestProtectionOffToward(
        passphrase,
        sentence,
        grant,
        buddyLinked,
        nowUnixMs,
        trustedSecret: trustedSecret,
        typed: typed,
        utcOffsetMinutes: utcOffsetMinutes,
        routeId: routeId,
        targetLevelId: target,
      ),
    );
  }

  @override
  Future<void> noteRelay(bool reachable, int nowUnixMs) {
    return _enforcer.noteRelay(reachable, nowUnixMs);
  }

  @override
  Future<Uint8List> freshNfcPayload() => _enforcer.freshNfcPayload();

  @override
  Future<EditResult> commitNfc(Uint8List payload, int nowUnixMs) {
    return _edit(() => _enforcer.commitNfcKey(payload, nowUnixMs));
  }

  @override
  Future<EditResult> presentNfc(
    Uint8List payload,
    int nowUnixMs, {
    String targetLevelId = '',
  }) {
    final target = targetLevelId.trim();
    if (target.isEmpty) {
      return _edit(() => _enforcer.presentNfcKey(payload, nowUnixMs));
    }
    return _edit(
      () => _enforcer.presentNfcKeyToward(payload, nowUnixMs, target),
    );
  }

  @override
  Future<String> mintQrText() => _enforcer.mintQrText();

  @override
  Future<EditResult> commitQr(String payload, int nowUnixMs) {
    return _edit(() => _enforcer.commitQrKey(payload, nowUnixMs));
  }

  @override
  Future<EditResult> presentQr(
    String payload,
    int nowUnixMs, {
    String targetLevelId = '',
  }) {
    final target = targetLevelId.trim();
    if (target.isEmpty) {
      return _edit(() => _enforcer.presentQrKey(payload, nowUnixMs));
    }
    return _edit(
      () => _enforcer.presentQrKeyToward(payload, nowUnixMs, target),
    );
  }

  @override
  Future<EditResult> insertLevel(String id, String title, String summary) {
    return _edit(() => _enforcer.insertLevel(id, title, summary));
  }

  @override
  Future<EditResult> renameLevel(String id, String title, String summary) {
    return _edit(() => _enforcer.renameLevel(id, title, summary));
  }

  @override
  Future<EditResult> reorderLevels(List<String> order) {
    return _edit(() => _enforcer.reorderLevels(order));
  }

  @override
  Future<EditResult> deleteLevel(String id) {
    return _edit(() => _enforcer.deleteLevel(id));
  }

  Future<EditResult> _edit(Future<Object?> Function() call) async {
    try {
      deviceLink?.noteLocalEdit();
      await call();
      unawaited(_syncCommitment());
      return const EditResult.ok();
    } catch (error) {
      return EditResult.from(error);
    }
  }

  Future<void> _syncCommitment() async {
    try {
      if (onChanged != null) {
        await onChanged!();
      }
      if (isDesktopHost) {
        await DesktopDaemonClient.instance.triggerSync();
        return;
      }
      final link = deviceLink;
      if (link != null) {
        final commitment = await _enforcer.commitment();
        final local = await _enforcer.readBundle();
        ItemClock? activeClock;
        for (final clock in local.clocks) {
          if (clock.kind == ItemKind.ITEM_KIND_COMMITMENT_LEVEL &&
              clock.itemId == activeLevelClockId) {
            activeClock = clock;
          }
        }
        await link.syncCommitment(commitment, activeClock: activeClock);
      }
    } catch (_) {
      // Non-blocking background sync failures do not fail the local edit.
    }
  }
}
