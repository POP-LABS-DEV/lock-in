import 'dart:typed_data';

import 'package:lockin/data/commitment_repo.dart';
import 'package:lockin/data/edit_result.dart';

/// Thin test fixture. Holds bytes and optional scripted answers.
/// Does not reimplement raise/lower/NFC/QR — those live in Rust/FFI.
class FakeCommitmentRepo implements CommitmentRepo {
  Uint8List current = Uint8List(0);
  int nfcCommits = 0;
  int nfcPresents = 0;
  int qrCommits = 0;
  int qrPresents = 0;
  bool acceptBuddyProof = false;
  String typedLine = '';

  Future<EditResult> Function(String toLevelId, int nowUnixMs)? onRaise;
  Future<EditResult> Function(String toLevelId, int nowUnixMs)? onRequestLower;
  Future<EditResult> Function(int nowUnixMs)? onCompleteLower;
  Future<EditResult> Function({
    required String passphrase,
    required bool buddy,
    required int delayMinutes,
    required int nowUnixMs,
    String sentence,
    String trustedSecret,
    int typedLength,
    int passphraseWindowStart,
    int passphraseWindowEnd,
    int passphraseWindowDays,
    int buddyWindowStart,
    int buddyWindowEnd,
    int buddyWindowDays,
  })?
  onTurnOn;
  Future<EditResult> Function({
    required String passphrase,
    required bool buddy,
    required int waitMinutes,
    required int nowUnixMs,
    required bool alone,
    String sentence,
    String trustedSecret,
    int typedLength,
  })?
  onTurnOnRoute;
  Future<EditResult> Function(Uint8List plan, int nowUnixMs)? onTurnOnWays;
  Future<EditResult> Function(
    Uint8List plan,
    int activateAtUnixMs,
    int nowUnixMs,
  )?
  onScheduleProtection;
  Future<EditResult> Function(int activateAtUnixMs, int nowUnixMs)?
  onRescheduleProtection;
  Future<EditResult> Function(int nowUnixMs)? onCancelScheduledProtection;
  Future<bool> Function(
    String passphrase,
    int nowUnixMs, {
    int utcOffsetMinutes,
    String routeId,
  })?
  onCheckPassphrase;
  Future<bool> Function(
    String sentence,
    int nowUnixMs, {
    int utcOffsetMinutes,
    String routeId,
  })?
  onCheckSentence;
  Future<bool> Function(
    String secret,
    int nowUnixMs, {
    int utcOffsetMinutes,
    String routeId,
  })?
  onCheckTrustedSecret;
  Future<bool> Function(String typed, int nowUnixMs)? onCheckTyped;
  Future<bool> Function(Uint8List proof, int nowUnixMs, {int utcOffsetMinutes})?
  onCheckBuddy;
  Future<EditResult> Function(
    String passphrase,
    Uint8List grant,
    bool buddyLinked,
    int nowUnixMs, {
    String sentence,
    String trustedSecret,
    String typed,
    int utcOffsetMinutes,
    String routeId,
    String targetLevelId,
  })?
  onRequestOff;
  Future<Uint8List> Function()? onFreshNfcPayload;
  Future<EditResult> Function(Uint8List payload, int nowUnixMs)? onCommitNfc;
  Future<EditResult> Function(
    Uint8List payload,
    int nowUnixMs, {
    String targetLevelId,
  })?
  onPresentNfc;
  Future<String> Function()? onMintQrText;
  Future<EditResult> Function(String payload, int nowUnixMs)? onCommitQr;
  Future<EditResult> Function(
    String payload,
    int nowUnixMs, {
    String targetLevelId,
  })?
  onPresentQr;
  Future<EditResult> Function(String id, String title, String summary)?
  onInsertLevel;
  Future<EditResult> Function(String id, String title, String summary)?
  onRenameLevel;
  Future<EditResult> Function(List<String> order)? onReorderLevels;
  Future<EditResult> Function(String id)? onDeleteLevel;

  static const _unscripted = EditResult.refused('unscripted');

  @override
  Future<Uint8List> read() async => current;

  @override
  Future<EditResult> raise(String toLevelId, int nowUnixMs) =>
      onRaise?.call(toLevelId, nowUnixMs) ?? Future.value(_unscripted);

  @override
  Future<EditResult> requestLower(String toLevelId, int nowUnixMs) =>
      onRequestLower?.call(toLevelId, nowUnixMs) ?? Future.value(_unscripted);

  @override
  Future<EditResult> completeLower(int nowUnixMs) =>
      onCompleteLower?.call(nowUnixMs) ?? Future.value(_unscripted);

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
    final hook = onTurnOn;
    if (hook == null) return Future.value(_unscripted);
    return hook(
      passphrase: passphrase,
      buddy: buddy,
      delayMinutes: delayMinutes,
      nowUnixMs: nowUnixMs,
      sentence: sentence,
      trustedSecret: trustedSecret,
      typedLength: typedLength,
      passphraseWindowStart: passphraseWindowStart,
      passphraseWindowEnd: passphraseWindowEnd,
      passphraseWindowDays: passphraseWindowDays,
      buddyWindowStart: buddyWindowStart,
      buddyWindowEnd: buddyWindowEnd,
      buddyWindowDays: buddyWindowDays,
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
    final hook = onTurnOnRoute;
    if (hook == null) return Future.value(_unscripted);
    return hook(
      passphrase: passphrase,
      buddy: buddy,
      waitMinutes: waitMinutes,
      nowUnixMs: nowUnixMs,
      alone: alone,
      sentence: sentence,
      trustedSecret: trustedSecret,
      typedLength: typedLength,
    );
  }

  @override
  Future<EditResult> turnOnWays(Uint8List plan, int nowUnixMs) =>
      onTurnOnWays?.call(plan, nowUnixMs) ?? Future.value(_unscripted);

  @override
  Future<EditResult> scheduleProtection(
    Uint8List plan,
    int activateAtUnixMs,
    int nowUnixMs,
  ) =>
      onScheduleProtection?.call(plan, activateAtUnixMs, nowUnixMs) ??
      Future.value(_unscripted);

  @override
  Future<EditResult> rescheduleProtection(
    int activateAtUnixMs,
    int nowUnixMs,
  ) =>
      onRescheduleProtection?.call(activateAtUnixMs, nowUnixMs) ??
      Future.value(_unscripted);

  @override
  Future<EditResult> cancelScheduledProtection(int nowUnixMs) =>
      onCancelScheduledProtection?.call(nowUnixMs) ?? Future.value(_unscripted);

  @override
  Future<bool> checkPassphrase(
    String passphrase,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
    String routeId = '',
  }) =>
      onCheckPassphrase?.call(
        passphrase,
        nowUnixMs,
        utcOffsetMinutes: utcOffsetMinutes,
        routeId: routeId,
      ) ??
      Future.value(false);

  @override
  Future<bool> checkSentence(
    String sentence,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
    String routeId = '',
  }) =>
      onCheckSentence?.call(
        sentence,
        nowUnixMs,
        utcOffsetMinutes: utcOffsetMinutes,
        routeId: routeId,
      ) ??
      Future.value(false);

  @override
  Future<bool> checkTrustedSecret(
    String secret,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
    String routeId = '',
  }) =>
      onCheckTrustedSecret?.call(
        secret,
        nowUnixMs,
        utcOffsetMinutes: utcOffsetMinutes,
        routeId: routeId,
      ) ??
      Future.value(false);

  @override
  Future<String> typedChallenge() async => typedLine;

  @override
  Future<bool> checkTyped(String typed, int nowUnixMs) =>
      onCheckTyped?.call(typed, nowUnixMs) ??
      Future.value(typedLine.isNotEmpty && typed == typedLine);

  @override
  Future<bool> checkBuddy(
    Uint8List proof,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
  }) =>
      onCheckBuddy?.call(
        proof,
        nowUnixMs,
        utcOffsetMinutes: utcOffsetMinutes,
      ) ??
      Future.value(acceptBuddyProof);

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
    final hook = onRequestOff;
    if (hook == null) return Future.value(_unscripted);
    return hook(
      passphrase,
      grant,
      buddyLinked,
      nowUnixMs,
      sentence: sentence,
      trustedSecret: trustedSecret,
      typed: typed,
      utcOffsetMinutes: utcOffsetMinutes,
      routeId: routeId,
      targetLevelId: targetLevelId,
    );
  }

  @override
  Future<Uint8List> freshNfcPayload() =>
      onFreshNfcPayload?.call() ?? Future.value(Uint8List(0));

  @override
  Future<EditResult> commitNfc(Uint8List payload, int nowUnixMs) async {
    nfcCommits += 1;
    return onCommitNfc?.call(payload, nowUnixMs) ?? _unscripted;
  }

  @override
  Future<EditResult> presentNfc(
    Uint8List payload,
    int nowUnixMs, {
    String targetLevelId = '',
  }) async {
    nfcPresents += 1;
    return onPresentNfc?.call(
          payload,
          nowUnixMs,
          targetLevelId: targetLevelId,
        ) ??
        _unscripted;
  }

  @override
  Future<String> mintQrText() => onMintQrText?.call() ?? Future.value('');

  @override
  Future<EditResult> commitQr(String payload, int nowUnixMs) async {
    qrCommits += 1;
    return onCommitQr?.call(payload, nowUnixMs) ?? _unscripted;
  }

  @override
  Future<EditResult> presentQr(
    String payload,
    int nowUnixMs, {
    String targetLevelId = '',
  }) async {
    qrPresents += 1;
    return onPresentQr?.call(
          payload,
          nowUnixMs,
          targetLevelId: targetLevelId,
        ) ??
        _unscripted;
  }

  @override
  Future<EditResult> insertLevel(String id, String title, String summary) =>
      onInsertLevel?.call(id, title, summary) ?? Future.value(_unscripted);

  @override
  Future<EditResult> renameLevel(String id, String title, String summary) =>
      onRenameLevel?.call(id, title, summary) ?? Future.value(_unscripted);

  @override
  Future<EditResult> reorderLevels(List<String> order) =>
      onReorderLevels?.call(order) ?? Future.value(_unscripted);

  @override
  Future<EditResult> deleteLevel(String id) =>
      onDeleteLevel?.call(id) ?? Future.value(_unscripted);

  @override
  Future<void> noteRelay(bool reachable, int nowUnixMs) async {}
}
