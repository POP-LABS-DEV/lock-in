import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';

/// One unlock way being edited. An empty way is not saved.
class WayForm {
  WayForm(this.id);

  final String id;
  var passphrase = false;
  var sentence = false;
  var random = false;
  var buddy = false;
  var biometric = false;
  var passphraseWindow = false;
  var buddyWindow = false;
  var passStart = 9 * 60;
  var passEnd = 17 * 60;
  final passDays = <int>{0, 1, 2, 3, 4};
  var buddyStart = 18 * 60;
  var buddyEnd = 22 * 60;
  final buddyDays = <int>{0, 1, 2, 3, 4};
  final pass = TextEditingController();
  final passAgain = TextEditingController();
  final sentenceText = TextEditingController();
  final length = TextEditingController(text: '64');

  bool nonempty(bool linked) =>
      passphrase || sentence || random || (buddy && linked) || biometric;

  String? passError() {
    if (!passphrase) return null;
    final text = pass.text.trim();
    if (text.isEmpty) return null;
    if (text.length < 8) return 'Use at least 8 characters.';
    if (passAgain.text.isNotEmpty && passAgain.text.trim() != text) {
      return 'The two do not match.';
    }
    return null;
  }

  String? sentenceError() {
    if (!sentence) return null;
    final text = sentenceText.text.trim();
    if (text.isEmpty) return null;
    if (text.length < 12) return 'Use at least 12 characters.';
    if (text.length > 3000) return 'Use at most 3000 characters.';
    return null;
  }

  String? lengthError() {
    if (!random) return null;
    final text = length.text.trim();
    if (text.isEmpty) return null;
    final value = int.tryParse(text);
    if (value == null || value < 64 || value > 3072) {
      return 'Use 64 to 3072.';
    }
    return null;
  }

  bool ready(bool linked) {
    if (!nonempty(linked)) return true;
    if (passphrase) {
      final text = pass.text.trim();
      if (text.length < 8 || passAgain.text.trim() != text) return false;
      if (passphraseWindow && !_windowReady(passDays, passStart, passEnd)) {
        return false;
      }
    }
    if (sentence) {
      final text = sentenceText.text.trim();
      if (text.length < 12 || text.length > 3000) {
        return false;
      }
    }
    if (random) {
      final value = int.tryParse(length.text.trim());
      if (value == null || value < 64 || value > 3072) return false;
    }
    if (buddy && linked && buddyWindow) {
      if (!_windowReady(buddyDays, buddyStart, buddyEnd)) return false;
    }
    return true;
  }

  String _lastPass = '';
  String _lastPassAgain = '';
  String _lastSentence = '';
  String _lastLength = '64';

  void listen(VoidCallback onChanged) {
    pass.addListener(() {
      final t = pass.text;
      if (t != _lastPass) {
        _lastPass = t;
        onChanged();
      }
    });
    passAgain.addListener(() {
      final t = passAgain.text;
      if (t != _lastPassAgain) {
        _lastPassAgain = t;
        onChanged();
      }
    });
    sentenceText.addListener(() {
      final t = sentenceText.text;
      if (t != _lastSentence) {
        _lastSentence = t;
        onChanged();
      }
    });
    length.addListener(() {
      final t = length.text;
      if (t != _lastLength) {
        _lastLength = t;
        onChanged();
      }
    });
  }

  void dispose() {
    pass.dispose();
    passAgain.dispose();
    sentenceText.dispose();
    length.dispose();
  }
}

bool _windowReady(Set<int> days, int start, int end) =>
    days.isNotEmpty && start != end;

/// Encoded [ProtectionUnlockPlan] for two or more nonempty ways.
Uint8List protectionWaysPlan({
  required List<WayForm> ways,
  required int delayMinutes,
  required bool linked,
}) {
  final secrets = <SecretPlain>[];
  final routes = <UnlockRoute>[];
  for (final way in ways) {
    if (!way.nonempty(linked)) continue;
    final steps = <UnlockPath>[];
    if (way.passphrase) {
      final pathId = '${way.id}.passphrase';
      secrets.add(SecretPlain(pathId: pathId, text: way.pass.text.trim()));
      steps.add(_password(way, pathId));
    }
    if (way.sentence) {
      steps.add(
        UnlockPath(
          id: '${way.id}.phrase',
          phrase: PhrasePath(phrase: way.sentenceText.text.trim()),
        ),
      );
    }
    if (way.random) {
      steps.add(
        UnlockPath(
          id: '${way.id}.typed',
          typedText: TypedTextPath(
            random: true,
            length: int.parse(way.length.text.trim()),
          ),
        ),
      );
    }
    if (way.biometric) {
      steps.add(
        UnlockPath(id: '${way.id}.biometric', biometric: BiometricPath()),
      );
    }
    if (way.buddy && linked) steps.add(_buddy(way));
    routes.add(UnlockRoute(id: way.id, steps: steps));
  }
  return ProtectionUnlockPlan(
    lowerDelayMinutes: delayMinutes,
    stack: BarrierStack(routes: routes),
    secrets: secrets,
  ).writeToBuffer();
}

UnlockPath _password(WayForm way, String pathId) {
  if (!way.passphraseWindow) {
    return UnlockPath(id: pathId, password: PasswordPath());
  }
  return UnlockPath(
    id: pathId,
    window: WindowPath(
      windows: [_window(way.passDays, way.passStart, way.passEnd)],
      password: PasswordPath(),
    ),
  );
}

UnlockPath _buddy(WayForm way) {
  final buddy = BuddyPath(minApprovals: 1);
  if (!way.buddyWindow) return UnlockPath(id: 'buddy', buddy: buddy);
  return UnlockPath(
    id: 'buddy',
    window: WindowPath(
      windows: [_window(way.buddyDays, way.buddyStart, way.buddyEnd)],
      buddy: buddy,
    ),
  );
}

WeeklyWindow _window(Set<int> days, int start, int end) {
  return WeeklyWindow(
    days: [
      for (var bit = 0; bit < 7; bit++)
        if (days.contains(bit)) DayOfWeek.valueOf(bit + 1)!,
    ],
    startMinute: start,
    endMinute: end,
  );
}
