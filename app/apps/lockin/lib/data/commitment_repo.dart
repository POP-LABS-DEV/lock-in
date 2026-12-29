import 'dart:convert';
import 'dart:typed_data';

import 'package:lockin_proto/lockin_proto.dart';

import 'edit_result.dart';

export 'enforcer_commitment_repo.dart';

abstract class CommitmentRepo {
  Future<Uint8List> read();

  Future<EditResult> raise(String toLevelId, int nowUnixMs);

  Future<EditResult> requestLower(String toLevelId, int nowUnixMs);

  Future<EditResult> completeLower(int nowUnixMs);

  /// Raises to the device lock. An empty [passphrase] adds no passphrase path.
  /// An empty [sentence] adds no phrase path. An empty [trustedSecret] adds no
  /// trusted-person path. [typedLength] 0 adds no random line.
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
  });

  /// One route whose last step is a wait. [alone] stores only that wait.
  /// The level delay stays 0.
  Future<EditResult> turnOnRoute({
    required String passphrase,
    required bool buddy,
    required int waitMinutes,
    required int nowUnixMs,
    required bool alone,
    String sentence = '',
    String trustedSecret = '',
    int typedLength = 0,
  });

  /// Several routes from a ProtectionUnlockPlan. Any one route unlocks.
  /// The level delay is the wait after the route that passed.
  Future<EditResult> turnOnWays(Uint8List plan, int nowUnixMs);

  /// Stores a turn-on for [activateAtUnixMs] and leaves protection off.
  Future<EditResult> scheduleProtection(
    Uint8List plan,
    int activateAtUnixMs,
    int nowUnixMs,
  );

  /// Moves a waiting turn-on. The stored unlock stays.
  Future<EditResult> rescheduleProtection(int activateAtUnixMs, int nowUnixMs);

  /// Clears a waiting turn-on.
  Future<EditResult> cancelScheduledProtection(int nowUnixMs);

  Future<bool> checkPassphrase(
    String passphrase,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
    String routeId = '',
  });

  Future<bool> checkSentence(
    String sentence,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
    String routeId = '',
  });

  Future<bool> checkTrustedSecret(
    String secret,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
    String routeId = '',
  });

  /// The random line for the active path. Empty when that path is off.
  Future<String> typedChallenge();

  /// True when [typed] is the stored line. A miss leaves the line in place.
  Future<bool> checkTyped(String typed, int nowUnixMs);

  /// True when [proof] verifies as a buddy approval for turning protection off.
  /// A grant that exists only on the phone ledger is false.
  Future<bool> checkBuddy(
    Uint8List proof,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
  });

  /// A matching [trustedSecret] is enough. An empty one checks [grant], then
  /// [passphrase], then [sentence], then [typed]. [grant] is a signed buddy
  /// proof. A grant encoded by the phone ledger does not pass.
  /// [buddyLinked] false skips a required buddy path. A wrong [typed] does not
  /// start the wait. An empty [routeId] uses the level delay. A route id stamps
  /// that route's wait after its earlier steps pass. An empty [targetLevelId]
  /// lowers toward the lowest rank.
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
  });

  /// Version 0x01 and 32 random bytes. Not stored.
  Future<Uint8List> freshNfcPayload();

  /// Stores only the SHA-256 on path id nfc and turns protection on.
  Future<EditResult> commitNfc(Uint8List payload, int nowUnixMs);

  /// Turns protection off when [payload] matches. A miss leaves it on.
  /// An empty [targetLevelId] lowers toward the lowest rank.
  Future<EditResult> presentNfc(
    Uint8List payload,
    int nowUnixMs, {
    String targetLevelId = '',
  });

  /// `lockin:qr:v1:` plus base64url of 32 random bytes. Not stored.
  Future<String> mintQrText();

  /// Stores SHA-256 of the key on path id qr and turns protection on.
  Future<EditResult> commitQr(String payload, int nowUnixMs);

  /// Turns protection off when [payload] matches. A miss leaves it on.
  /// An empty [targetLevelId] lowers toward the lowest rank.
  Future<EditResult> presentQr(
    String payload,
    int nowUnixMs, {
    String targetLevelId = '',
  });

  /// Inserts a custom level. The active level stays.
  Future<EditResult> insertLevel(String id, String title, String summary);

  /// Renames a level. Off is refused.
  Future<EditResult> renameLevel(String id, String title, String summary);

  /// Writes dense ranks. The first id is off.
  Future<EditResult> reorderLevels(List<String> order);

  /// Deletes a custom level that is not the one that is on.
  Future<EditResult> deleteLevel(String id);

  /// A down note stores [nowUnixMs] only the first time. An up note clears it.
  Future<void> noteRelay(bool reachable, int nowUnixMs);
}

const offLevelId = 'off';
const deviceLockLevelId = 'device-lock';
const passphrasePathId = 'passphrase';
const phrasePathId = 'phrase';
const trustedPersonPathId = 'trusted-person';
const buddyPathId = 'buddy';
const typedTextPathId = 'typed-text';
const nfcPathId = 'nfc';
const waitRouteId = 'wait';
const waitPathId = 'wait';
const qrPathId = 'qr';
const qrPrefix = 'lockin:qr:v1:';

/// The 32-byte key inside a QR payload. Null when the text is not one.
Uint8List? qrKeyOf(String payload) {
  if (!payload.startsWith(qrPrefix)) return null;
  final encoded = payload.substring(qrPrefix.length);
  if (encoded.isEmpty || encoded.contains('=')) return null;
  try {
    final pad = (4 - encoded.length % 4) % 4;
    final key = base64Url.decode('$encoded${'=' * pad}');
    if (key.length != 32) return null;
    return Uint8List.fromList(key);
  } catch (_) {
    return null;
  }
}

/// The commitment a fresh phone starts with: off, with the device lock defined.
Commitment deviceCommitment() {
  return Commitment(
    activeLevelId: offLevelId,
    levels: [
      CommitmentLevel(id: offLevelId, title: 'Off'),
      CommitmentLevel(
        id: deviceLockLevelId,
        title: 'Device lock',
        rank: 1,
        protections: Protections(
          android: AndroidProtections(
            guardSettings: true,
            // Off by default. Blocking → Hold new installs turns it on.
            freezeInstalls: false,
            blockUserControl: true,
            blockWorkProfile: true,
            blockCloneProfile: true,
            blockPrivateSpace: true,
            blockAddUser: true,
            lockDateTime: true,
          ),
          network: NetworkProtections(requireVpn: true),
        ),
      ),
    ],
  );
}
