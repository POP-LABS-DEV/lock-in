import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../buddy/ledger.dart';
import '../data/commitment_repo.dart';
import '../platform/capabilities.dart';
import 'facts.dart';

/// Tag on the flows that guard Lock-In itself. They are not listed as rules.
const guardTag = 'lockin.guard';

/// The level-edit kind a buddy approves before protection can turn off.
const protectionGrantKind = 'device protection';

const ownerMark = 'Needs device owner';

const waitChoices = [
  SegmentOption(id: '0', label: 'None'),
  SegmentOption(id: '5', label: '5', caption: 'min'),
  SegmentOption(id: '15', label: '15', caption: 'min'),
  SegmentOption(id: '30', label: '30', caption: 'min'),
  SegmentOption(id: '60', label: '1', caption: 'hour'),
  SegmentOption(id: '120', label: '2', caption: 'hours'),
  SegmentOption(id: '240', label: '4', caption: 'hours'),
  SegmentOption(id: '720', label: '12', caption: 'hours'),
  SegmentOption(id: '1440', label: '1', caption: 'day'),
];

const decommissionWaitChoices = [
  SegmentOption(id: '0', label: 'None'),
  SegmentOption(id: '15', label: '15', caption: 'min'),
  SegmentOption(id: '60', label: '1', caption: 'hour'),
  SegmentOption(id: '240', label: '4', caption: 'hours'),
  SegmentOption(id: '1440', label: '1', caption: 'day'),
  SegmentOption(id: '4320', label: '3', caption: 'days'),
  SegmentOption(id: '10080', label: '7', caption: 'days'),
];

bool protectionOn(Commitment commitment) =>
    (activeLevel(commitment)?.rank ?? 0) > 0;

/// A waiting turn-on. A cancel tombstone and an on level are not waiting.
bool activationWaiting(Commitment commitment) {
  if (protectionOn(commitment) || !commitment.hasPendingActivation()) {
    return false;
  }
  return commitment.pendingActivation.activateAtUnixMs > 0;
}

/// 9:00 PM today, or tomorrow when that hour has passed.
DateTime defaultActivation(int nowMs) {
  final now = DateTime.fromMillisecondsSinceEpoch(nowMs);
  var at = DateTime(now.year, now.month, now.day, 21);
  if (!at.isAfter(now)) at = at.add(const Duration(days: 1));
  return at;
}

/// Null when [at] is still ahead of [nowMs].
String? activationTimeFault(DateTime at, int nowMs) {
  if (!at.isAfter(DateTime.fromMillisecondsSinceEpoch(nowMs))) {
    return 'Pick a time that has not passed.';
  }
  return null;
}

String activationDateLabel(DateTime moment) {
  const months = [
    'Jan',
    'Feb',
    'Mar',
    'Apr',
    'May',
    'Jun',
    'Jul',
    'Aug',
    'Sep',
    'Oct',
    'Nov',
    'Dec',
  ];
  return '${months[moment.month - 1]} ${moment.day}, ${moment.year}';
}

String activationTimeLabel(DateTime moment) {
  final hour24 = moment.hour;
  final hour = hour24 % 12 == 0 ? 12 : hour24 % 12;
  final minute = moment.minute.toString().padLeft(2, '0');
  final suffix = hour24 >= 12 ? 'PM' : 'AM';
  return '$hour:$minute $suffix';
}

String activationWhen(DateTime moment) {
  const weekdays = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
  final day = weekdays[moment.weekday - 1];
  return '$day, ${activationDateLabel(moment).split(',').first} at ${activationTimeLabel(moment)}';
}

CommitmentLevel deviceLockLevel(Commitment commitment) {
  for (final level in commitment.levels) {
    if (level.id == deviceLockLevelId) return level;
  }
  return deviceCommitment().levels.firstWhere(
    (level) => level.id == deviceLockLevelId,
  );
}

bool _hasPath(CommitmentLevel? level, bool Function(UnlockPath) test) {
  return _checkedSteps(level).any(test);
}

/// Steps turn-off checks. A route that contains a wait uses the steps before
/// that wait. With no such route, the level paths stay an ordered and.
List<UnlockPath> _checkedSteps(CommitmentLevel? level) {
  final routes = level?.unlock.routes ?? const <UnlockRoute>[];
  final waiting = waitRoute(level);
  if (waiting != null && routes.length <= 1) {
    final index = waiting.steps.indexWhere((step) => step.hasWait());
    if (index < 0) return waiting.steps;
    return waiting.steps.sublist(0, index);
  }
  if (routes.isNotEmpty) {
    return [for (final route in routes) ...route.steps];
  }
  if (level == null || !level.hasUnlock()) return const [];
  return level.unlock.paths;
}

/// The route whose steps include a wait, when the level has one.
UnlockRoute? waitRoute(CommitmentLevel? level) {
  if (level == null || !level.hasUnlock()) return null;
  for (final route in level.unlock.routes) {
    if (route.steps.any((step) => step.hasWait())) return route;
  }
  return null;
}

int routeWaitMinutes(UnlockRoute route) {
  for (final step in route.steps) {
    if (!step.hasWait()) continue;
    final minutes = step.wait.minutes;
    return minutes < 0 ? 0 : minutes;
  }
  return 0;
}

bool _password(UnlockPath path) =>
    path.hasPassword() || (path.hasWindow() && path.window.hasPassword());

bool _phrase(UnlockPath path) =>
    path.hasPhrase() || (path.hasWindow() && path.window.hasPhrase());

bool _buddy(UnlockPath path) =>
    path.hasBuddy() || (path.hasWindow() && path.window.hasBuddy());

bool _trusted(UnlockPath path) =>
    path.hasTrustedPerson() ||
    (path.hasWindow() && path.window.hasTrustedPerson());

bool needsPassphrase(CommitmentLevel? level) => _hasPath(level, _password);

bool needsPhrase(CommitmentLevel? level) => _hasPath(level, _phrase);

String expectedPhrase(List<UnlockPath> paths) {
  for (final path in paths) {
    if (path.hasPhrase()) {
      final text = path.phrase.phrase.trim();
      if (text.isNotEmpty) return text;
    }
    if (path.hasWindow() && path.window.hasPhrase()) {
      final text = path.window.phrase.phrase.trim();
      if (text.isNotEmpty) return text;
    }
  }
  return '';
}

/// A random typed line. A night custom sentence stays out of this check.
bool needsTyped(CommitmentLevel? level) => _hasPath(level, (path) {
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

bool needsTrustedPerson(CommitmentLevel? level) => _hasPath(level, _trusted);

bool needsBuddy(CommitmentLevel? level) => _hasPath(level, _buddy);

/// Passphrase, if one was stored, then a wait. A typed line is the night path.
bool protectionOffline(BarrierStack stack) {
  if (!stack.hasOffline() || stack.offlineAfterMinutes <= 0) return false;
  var wait = false;
  for (final path in stack.offline.paths) {
    if (path.hasPassword()) continue;
    if (path.hasWait() && path.wait.minutes > 0) {
      wait = true;
      continue;
    }
    return false;
  }
  return wait;
}

/// Linked buddy, relay down for [BarrierStack.offlineAfterMinutes], armed offline stack.
bool offlineStackOpen(
  CommitmentLevel? level, {
  required bool linked,
  required bool reachable,
  required int lostAt,
  required int nowMs,
}) {
  if (!linked || reachable || lostAt <= 0 || !needsBuddy(level)) return false;
  if (level == null || !level.hasUnlock()) return false;
  final stack = level.unlock;
  if (!protectionOffline(stack)) return false;
  return nowMs - lostAt >= stack.offlineAfterMinutes * 60000;
}

bool offlineHasPassphrase(CommitmentLevel? level) {
  if (level == null || !level.hasUnlock() || !level.unlock.hasOffline()) {
    return false;
  }
  return level.unlock.offline.paths.any((path) => path.hasPassword());
}

bool needsNfc(CommitmentLevel? level) =>
    _hasPath(level, (path) => path.hasNfcKey());

bool needsBiometric(CommitmentLevel? level) =>
    _hasPath(level, (path) => path.hasBiometric());

/// The stack is only an NFC key. An empty passphrase must not turn it off.
bool nfcOnly(CommitmentLevel? level) {
  if (level == null || !level.hasUnlock()) return false;
  if (level.unlock.routes.isNotEmpty) return false;
  final paths = level.unlock.paths;
  if (paths.isEmpty) return false;
  return paths.every((path) => path.hasNfcKey());
}

bool _qrStep(UnlockPath path) =>
    path.hasQrKey() || (path.hasWindow() && path.window.hasQrKey());

bool routeMixesQr(UnlockRoute route) {
  final qr = route.steps.any(_qrStep);
  final other = route.steps.any((step) => !_qrStep(step));
  return qr && other;
}

bool routeIsOnlyQr(UnlockRoute route) =>
    route.steps.isNotEmpty && route.steps.every(_qrStep);

/// The only live unlock is a QR key, including a QR-only route beside none.
bool qrOnly(CommitmentLevel? level) {
  if (level == null || !level.hasUnlock()) return false;
  final stack = level.unlock;
  if (stack.routes.isNotEmpty) {
    var saw = false;
    for (final route in stack.routes) {
      if (routeMixesQr(route)) continue;
      if (!routeIsOnlyQr(route)) return false;
      saw = true;
    }
    return saw;
  }
  return stack.paths.isNotEmpty && stack.paths.every(_qrStep);
}

/// A route that is only the QR key, which may sit beside other routes.
bool hasQrRoute(CommitmentLevel? level) {
  if (level == null || !level.hasUnlock()) return false;
  return level.unlock.routes.any(routeIsOnlyQr);
}

bool qrRoutesAllMixed(CommitmentLevel? level) {
  if (level == null || !level.hasUnlock()) return false;
  final routes = level.unlock.routes;
  return routes.isNotEmpty && routes.every(routeMixesQr);
}

/// A passphrase, a wait, a route, or any path that is not the NFC key.
bool levelHasOtherUnlock(CommitmentLevel? level) {
  if (level == null || !level.hasUnlock()) return false;
  if (level.unlock.routes.isNotEmpty) return true;
  return level.unlock.paths.any((path) => !path.hasNfcKey());
}

bool _windowed(CommitmentLevel? level, bool Function(WindowPath) method) =>
    _hasPath(level, (path) => path.hasWindow() && method(path.window));

String _during(String label, bool windowed) =>
    windowed ? '$label during its window' : label;

String unlockSummary(CommitmentLevel? level) {
  final routes = level != null && level.hasUnlock()
      ? level.unlock.routes
      : const <UnlockRoute>[];
  if (routes.length > 1 && !qrOnly(level) && !nfcOnly(level)) {
    return waysOffSummary(level?.lowerDelayMinutes ?? 0);
  }
  final route = waitRoute(level);
  final delay = route == null
      ? (level?.lowerDelayMinutes ?? 0)
      : routeWaitMinutes(route);
  if (nfcOnly(level)) {
    if (delay > 0) {
      return 'Turning it off takes the NFC tag, then a ${_waitPhrase(delay)} wait.';
    }
    return 'Turning it off takes the NFC tag.';
  }
  if (qrOnly(level)) return 'Turning it off takes the QR code.';
  final passphraseWindow = _windowed(level, (window) => window.hasPassword());
  final buddyWindow = _windowed(level, (window) => window.hasBuddy());
  final or = _orSummary(
    lead: 'Turning it off takes',
    passphrase: needsPassphrase(level),
    sentence: needsPhrase(level),
    random: needsTyped(level),
    buddy: needsBuddy(level),
    trusted: needsTrustedPerson(level),
    delayMinutes: delay,
    passphraseWindow: passphraseWindow,
    buddyWindow: buddyWindow,
  );
  if (or != null) return or;
  final parts = <String>[
    if (needsPassphrase(level)) _during('your passphrase', passphraseWindow),
    if (needsPhrase(level)) 'your custom text',
    if (needsTyped(level)) 'a random string',
    if (needsBiometric(level)) 'device lock',
    if (needsBuddy(level)) _during('buddy approval', buddyWindow),
  ];
  if (delay > 0) parts.add('a ${_waitPhrase(delay)} wait');
  if (parts.isEmpty) return 'Turning it off is instant.';
  return 'Turning it off takes ${parts.join(', then ')}.';
}

/// Several routes: one way, then the level wait. Setup uses the same sentence.
String waysSummary(int delayMinutes) =>
    waysOffSummary(delayMinutes, lead: 'Off will take');

String waysOffSummary(
  int delayMinutes, {
  String lead = 'Turning it off takes',
}) {
  if (delayMinutes > 0) {
    return '$lead one of these ways, then a ${_waitPhrase(delayMinutes)} wait.';
  }
  return '$lead one of these ways.';
}

/// Short name for a route on the turn-off choice.
String routeWayLabel(UnlockRoute route) {
  final parts = <String>[];
  void add(String label) {
    if (!parts.contains(label)) parts.add(label);
  }

  for (final step in route.steps) {
    if (step.hasPassword() || (step.hasWindow() && step.window.hasPassword())) {
      add('Passphrase');
    }
    if (step.hasPhrase() || (step.hasWindow() && step.window.hasPhrase())) {
      add('Custom text');
    }
    if (step.hasTypedText() ||
        (step.hasWindow() && step.window.hasTypedText())) {
      add('Random string');
    }
    if (step.hasBiometric() ||
        (step.hasWindow() && step.window.hasBiometric())) {
      add('Device lock');
    }
    if (step.hasBuddy() || (step.hasWindow() && step.window.hasBuddy())) {
      add('Buddy');
    }
    if (step.hasTrustedPerson() ||
        (step.hasWindow() && step.window.hasTrustedPerson())) {
      add('Trusted secret');
    }
    if (step.hasQrKey()) add('QR code');
    if (step.hasNfcKey()) add('NFC tag');
    if (step.hasWait()) add('Wait');
  }
  if (parts.isEmpty) return 'Way';
  return parts.join(' and ');
}

String setupSummary({
  required bool passphrase,
  required bool buddy,
  required int delayMinutes,
  bool sentence = false,
  bool random = false,
  bool biometric = false,
  bool passphraseWindow = false,
  bool buddyWindow = false,
  String placement = 'level',
  bool qr = false,
}) {
  if (qr) return 'Off will take the QR code. There is no wait.';
  if (placement == 'alone' && delayMinutes > 0) {
    final other =
        passphrase ||
        sentence ||
        random ||
        biometric ||
        buddy ||
        passphraseWindow ||
        buddyWindow;
    if (other) return 'A wait on its own leaves the other steps off.';
    return 'Off will take a ${_waitPhrase(delayMinutes)} wait.';
  }
  if (placement == 'after' &&
      delayMinutes > 0 &&
      (passphraseWindow || buddyWindow)) {
    return 'A window stays with the level wait.';
  }
  if (placement == 'after' &&
      delayMinutes > 0 &&
      !passphrase &&
      !sentence &&
      !random &&
      !biometric &&
      !buddy) {
    return 'Put a step before the wait, or put the wait on the level.';
  }
  final parts = <String>[
    if (passphrase) _during('your passphrase', passphraseWindow),
    if (sentence) 'your custom text',
    if (random) 'a random string',
    if (biometric) 'device lock',
    if (buddy) _during('buddy approval', buddyWindow),
    if (delayMinutes > 0) 'a ${_waitPhrase(delayMinutes)} wait',
  ];
  if (parts.isEmpty) return 'Pick at least one way to slow turning it off.';
  return 'Off will take ${parts.join(', then ')}.';
}

/// The trusted secret standing beside the passphrase and buddy, when both are on.
String? _orSummary({
  required String lead,
  required bool passphrase,
  required bool sentence,
  required bool random,
  required bool buddy,
  required bool trusted,
  required int delayMinutes,
  bool passphraseWindow = false,
  bool buddyWindow = false,
}) {
  if (!trusted) return null;
  final wait = delayMinutes > 0
      ? ', then a ${_waitPhrase(delayMinutes)} wait'
      : '';
  if (!passphrase && !sentence && !random && !buddy) {
    if (delayMinutes <= 0) return "$lead a trusted person's secret.";
    return "$lead a trusted person's secret, then a ${_waitPhrase(delayMinutes)} wait.";
  }
  final left = [
    if (passphrase) _during('your passphrase', passphraseWindow),
    if (sentence) 'your custom text',
    if (random) 'a random string',
    if (buddy) _during('buddy approval', buddyWindow),
  ].join(' and ');
  return "$lead $left, or a trusted person's secret$wait.";
}

String _waitPhrase(int minutes) {
  if (minutes >= 1440 && minutes % 1440 == 0) {
    final days = minutes ~/ 1440;
    return '$days day';
  }
  if (minutes % 60 == 0) {
    final hours = minutes ~/ 60;
    return '$hours hour';
  }
  return '$minutes minute';
}

bool hasDecommissionLayer(CommitmentLevel? level) {
  if (level == null) return false;
  if (level.decommissionDelayMinutes > 0) return true;
  if (!level.hasDecommissionUnlock()) return false;
  return level.decommissionUnlock.routes.isNotEmpty ||
      level.decommissionUnlock.paths.isNotEmpty;
}

String decommissionProtectionSummary(CommitmentLevel? level) {
  if (!hasDecommissionLayer(level)) {
    return 'Follows general protection';
  }
  final synthetic = CommitmentLevel(
    lowerDelayMinutes: level!.decommissionDelayMinutes,
    unlock: level.hasDecommissionUnlock() ? level.decommissionUnlock : null,
  );
  return unlockSummary(synthetic)
      .replaceFirst('Turning it off takes', 'Extra DO layer:');
}

/// What the device lock guards. Lines that need device owner (Android) or root
/// daemon (Linux) say so when missing.
List<EnforcedLine> shieldLines(
  Protections protections, {
  required bool owner,
  required bool accessibility,
  bool forLinux = false,
  bool forMacos = false,
  bool forIos = false,
}) {
  if (PlatformCapabilities.isIOS || forIos) {
    const screenMark = 'Needs Screen Time';
    return [
      for (final line in enforcedLines(protections, forIos: true))
        EnforcedLine(
          icon: line.icon,
          title: line.title,
          mark: accessibility ? null : screenMark,
          reason: accessibility ? null : line.reason,
        ),
    ];
  }
  if (PlatformCapabilities.isLinux || forLinux) {
    const rootMark = 'Needs root daemon';
    return [
      for (final line in enforcedLines(protections, forLinux: true))
        EnforcedLine(
          icon: line.icon,
          title: line.title,
          mark: owner ? null : rootMark,
          reason: owner ? null : line.reason,
        ),
    ];
  }
  if (PlatformCapabilities.isMacOS || forMacos) {
    const daemonMark = 'Needs Mac daemon';
    return [
      for (final line in enforcedLines(protections, forMacos: true))
        EnforcedLine(
          icon: line.icon,
          title: line.title,
          mark: owner ? null : daemonMark,
          reason: owner ? null : line.reason,
        ),
    ];
  }
  const accessMark = 'Needs accessibility';
  return [
    EnforcedLine(
      icon: Icons.app_settings_alt_outlined,
      title: "Lock-In's settings, tiles, and admin screen",
      mark: accessibility ? null : accessMark,
      reason: accessibility
          ? null
          : 'Accessibility is off, so Lock-In cannot cover its own settings.',
    ),
    for (final line in enforcedLines(protections))
      if (line.icon == Icons.install_mobile_outlined)
        EnforcedLine(
          icon: line.icon,
          title: line.title,
          mark: accessibility ? null : accessMark,
          reason: accessibility ? null : line.reason,
        )
      else
        EnforcedLine(
          icon: line.icon,
          title: line.title,
          mark: owner ? null : ownerMark,
          reason: owner ? null : line.reason,
        ),
  ];
}

/// The shields that only device owner can enforce. The helper lists these.
List<EnforcedLine> ownerGuards(List<EnforcedLine> shields) {
  return [
    for (final line in shields)
      if (line.mark == ownerMark) line,
  ];
}

/// Opens the device owner helper. One helper, three entry points: onboarding,
/// setup, and device protection.
Future<void> openDeviceOwnerHelp(
  BuildContext context,
  List<EnforcedLine> shields, {
  bool isOwner = false,
  String? ownerProtectionSummary,
  VoidCallback? onConfigureOwnerProtection,
  VoidCallback? onRemoveOwner,
}) {
  return showDeviceOwnerHelp(
    context,
    guards: ownerGuards(shields),
    command: deviceOwnerCommand,
    grantCommand: writeSecureSettingsCommand,
    isOwner: isOwner,
    ownerProtectionSummary: ownerProtectionSummary,
    onConfigureOwnerProtection: onConfigureOwnerProtection,
    onRemoveOwner: onRemoveOwner,
  );
}

/// True while the ledger holds a protection grant. That grant is not a proof.
bool protectionGrantHeld(BuddyLedger ledger, int nowMs) {
  return _protectionGrant(ledger, nowMs) != null;
}

/// The grant stored on the ledger. Rust does not accept these bytes.
Uint8List protectionGrantBytes(BuddyLedger ledger, int nowMs) {
  return _protectionGrant(ledger, nowMs)?.writeToBuffer() ?? Uint8List(0);
}

/// Signed buddy proof for the protection level-edit. Empty without a signed approval.
Uint8List protectionBuddyProof(BuddyLedger ledger) {
  GrantRequest? request;
  for (final item in ledger.requests) {
    if (!ledger.isLevelEdit(item)) continue;
    if (item.reason != levelEditSentence(protectionGrantKind)) continue;
    request = item;
  }
  if (request == null) return Uint8List(0);
  return buddyProofFor(ledger, request);
}

Grant? _protectionGrant(BuddyLedger ledger, int nowMs) {
  final sentence = levelEditSentence(protectionGrantKind);
  for (final grant in ledger.grants) {
    if (!grant.hasScope()) continue;
    if (grant.scope.whichKind() != GrantScope_Kind.levelEdit) continue;
    if (grant.reason != sentence) continue;
    if (grant.endsAtUnixMs.toInt() <= nowMs) continue;
    return grant;
  }
  return null;
}

bool buddyLinked(BuddyLedger ledger) =>
    ledger.partnership.status == PartnershipStatus.PARTNERSHIP_STATUS_ACTIVE;

String protectionRefusal(String? reason) {
  final text = reason ?? '';
  if (text.contains('short_passphrase')) {
    return 'The passphrase needs at least 8 characters.';
  }
  if (text.contains('short_trusted_secret')) {
    return "The trusted person's secret needs at least 8 characters.";
  }
  if (text.contains('empty_sentence')) {
    return 'Type the custom text, or turn that switch off.';
  }
  if (text.contains('short_sentence')) {
    return 'The custom text needs at least 12 characters.';
  }
  if (text.contains('long_sentence')) {
    return 'The custom text can be at most 3000 characters.';
  }
  if (text.contains('typed_length')) {
    return 'The random string length has to be from 64 to 3072.';
  }
  if (text.contains('window_days')) {
    return 'Pick at least one day for the window.';
  }
  if (text.contains('window_times')) {
    return 'The window needs a start and an end that differ.';
  }
  if (text.contains('outside_window')) {
    return 'That way is closed until its window opens.';
  }
  if (text.contains('no_barrier')) {
    return 'Pick a passphrase, custom text, a random string, a buddy, or a wait.';
  }
  if (text.contains('not_future')) {
    return 'Pick a time that has not passed.';
  }
  if (text.contains('nothing_pending')) {
    return 'Nothing is scheduled.';
  }
  if (text.contains('not_eligible')) return 'The wait is not over.';
  if (text.contains('stacked_delay')) {
    return 'A route wait is not added on top of the level wait.';
  }
  if (text.contains('wait_alone')) {
    return 'A wait on its own leaves the other steps off.';
  }
  if (text.contains('no_wait')) {
    return 'Pick a wait longer than none.';
  }
  if (text.contains('choose_route')) {
    return 'Pick which way to turn this off.';
  }
  if (text.contains('unresolved_step')) {
    return 'That way is missing a step.';
  }
  if (text.contains('empty_route')) {
    return 'An empty way does not turn this off.';
  }
  if (text.contains('unknown_route')) {
    return 'That unlock route is not on this phone.';
  }
  if (text.contains('already_on')) return 'Protection is already on.';
  if (text.contains('already_off')) return 'Protection is already off.';
  if (text.contains('wrong_trusted_secret')) {
    return "That trusted person's secret is wrong.";
  }
  if (text.contains('wrong_sentence')) return 'That custom text is wrong.';
  if (text.contains('wrong_typed')) return 'That string is wrong.';
  if (text.contains('wrong_passphrase')) return 'That passphrase is wrong.';
  if (text.contains('locked_out')) {
    return 'Too many tries. Wait 15 minutes and try again.';
  }
  if (text.contains('buddy_required')) {
    return 'Your buddy has to approve this first.';
  }
  if (text.contains('offline_wait')) {
    return 'The 1 hour offline wait is still running.';
  }
  if (text.contains('nfc_required')) {
    return 'Hold the Lock-In tag to this phone. An empty passphrase does not turn this off.';
  }
  if (text.contains('qr_required')) {
    return 'Scan the Lock-In code. An empty passphrase does not turn this off.';
  }
  if (text.contains('mixed_qr')) {
    return 'A QR code cannot share a way with another step.';
  }
  if (text.contains('passphrase_required') ||
      text.contains('trusted_secret_required')) {
    return 'Turn protection off from Device protection.';
  }
  return refusalText(reason);
}

/// Bit 0 is Monday, matching [WeekdayStrip] and the core day mask.
int dayMask(Set<int> days) {
  var mask = 0;
  for (final day in days) {
    if (day >= 0 && day < 7) mask |= 1 << day;
  }
  return mask;
}

/// Local weekly window. Same rule as `gate::in_window`: all-day windows follow
/// [dayStartsMinute]; otherwise the end minute is outside, and an overnight
/// window belongs to the day it starts.
bool inWeeklyWindow(
  WeeklyWindow window,
  int nowUnixMs,
  int utcOffsetMinutes, {
  int dayStartsMinute = 0,
}) {
  if (window.allDay || (window.startMinute == 0 && window.endMinute >= 1439)) {
    final localMinutes =
        _divEuclid(nowUnixMs, 60000) + utcOffsetMinutes - dayStartsMinute;
    final day = _divEuclid(localMinutes, 24 * 60);
    final weekday = _remEuclid(day + 3, 7) + 1;
    return _hasDay(window, weekday);
  }
  final local = _localClock(nowUnixMs, utcOffsetMinutes);
  final today = local.$1;
  final minute = local.$2;
  final yesterday = today == 1 ? 7 : today - 1;
  if (window.endMinute > window.startMinute) {
    return _hasDay(window, today) &&
        minute >= window.startMinute &&
        minute < window.endMinute;
  }
  return (_hasDay(window, today) && minute >= window.startMinute) ||
      (_hasDay(window, yesterday) && minute < window.endMinute);
}

/// Closed when the list is empty, the method is missing, or now is outside.
bool unlockPathClosed(UnlockPath path, int nowUnixMs, int utcOffsetMinutes) {
  if (!path.hasWindow()) return false;
  final window = path.window;
  if (window.whichMethod() == WindowPath_Method.notSet) return true;
  if (window.windows.isEmpty) return true;
  return !window.windows.any(
    (item) => inWeeklyWindow(item, nowUnixMs, utcOffsetMinutes),
  );
}

bool stackClosed(CommitmentLevel? level, int nowUnixMs, int utcOffsetMinutes) {
  if (level == null || !level.hasUnlock()) return false;
  return level.unlock.paths.any(
    (path) => unlockPathClosed(path, nowUnixMs, utcOffsetMinutes),
  );
}

(int, int) _localClock(int nowUnixMs, int utcOffsetMinutes) {
  final localMinutes = _divEuclid(nowUnixMs, 60000) + utcOffsetMinutes;
  final day = _divEuclid(localMinutes, 24 * 60);
  final minute = _remEuclid(localMinutes, 24 * 60);
  final weekday = _remEuclid(day + 3, 7) + 1;
  return (weekday, minute);
}

int _divEuclid(int value, int unit) {
  var quotient = value ~/ unit;
  if (value % unit < 0) quotient -= 1;
  return quotient;
}

int _remEuclid(int value, int unit) => value - _divEuclid(value, unit) * unit;

bool _hasDay(WeeklyWindow window, int day) {
  if (window.days.isEmpty) return true;
  final named = DayOfWeek.valueOf(day);
  return named != null && window.days.contains(named);
}

/// "Guarding Settings, VPN tile, and 2 more.", from the guard flow titles.
String guardLine(List<String> titles) {
  if (titles.isEmpty) return 'Lock-In guards itself.';
  const shown = 2;
  if (titles.length <= shown) return 'Guarding ${titles.join(' and ')}.';
  final rest = titles.length - shown;
  return 'Guarding ${titles.take(shown).join(', ')}, and $rest more.';
}
