import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'protection_facts.dart';
import 'way_form.dart';

/// The last turn-on, ready to edit. Opening this does not raise protection.
class RememberedSetup {
  RememberedSetup({
    required this.ways,
    required this.delayId,
    required this.nextWayNumber,
  });

  final List<WayForm> ways;
  final String delayId;
  final int nextWayNumber;
}

const _typedLengths = [64, 128, 256, 512, 1024, 1536, 2048, 2560, 3072];

/// The newest saved unlock. A waiting schedule wins over the level it has not
/// replaced yet. A phone that has never turned protection on returns null, and
/// the screen keeps its 1 hour default.
RememberedSetup? rememberedSetup(Commitment commitment) {
  final pending = commitment.hasPendingActivation()
      ? commitment.pendingActivation
      : null;
  if (pending != null && pending.activateAtUnixMs > 0) {
    final scheduled = _fromStack(
      pending.hasUnlock() ? pending.unlock : BarrierStack(),
      pending.lowerDelayMinutes,
    );
    if (scheduled != null) return scheduled;
  }
  final level = deviceLockLevel(commitment);
  return _fromStack(
    level.hasUnlock() ? level.unlock : BarrierStack(),
    level.lowerDelayMinutes,
  );
}

/// Listed wait, or the next longer one when the saved minutes are not a chip.
String delayChoiceId(int minutes, {List<SegmentOption> choices = waitChoices}) {
  final values = [for (final choice in choices) int.parse(choice.id)];
  if (minutes < 0) minutes = 0;
  if (values.contains(minutes)) return '$minutes';
  for (final value in values) {
    if (value >= minutes) return '$value';
  }
  return '${values.last}';
}

/// Reconstructs editable [WayForm] cards and delay choice from any [BarrierStack].
RememberedSetup? waysFromStack(
  BarrierStack stack,
  int delayMinutes, {
  List<SegmentOption> choices = waitChoices,
}) => _fromStack(stack, delayMinutes, choices: choices);

RememberedSetup? _fromStack(
  BarrierStack stack,
  int delayMinutes, {
  List<SegmentOption> choices = waitChoices,
}) {
  var minutes = delayMinutes < 0 ? 0 : delayMinutes;
  final ways = <WayForm>[];
  final groups = stack.routes.isNotEmpty
      ? [
          for (final route in stack.routes)
            (id: route.id.trim(), steps: route.steps),
        ]
      : [(id: 'way-1', steps: stack.paths)];
  var number = 1;
  for (final group in groups) {
    if (group.steps.isEmpty) continue;
    if (group.steps.every(_qrStep)) continue;
    final id = group.id.isEmpty ? 'way-$number' : group.id;
    final read = _readSteps(group.steps, id);
    if (read.waitMinutes > 0 && minutes == 0) minutes = read.waitMinutes;
    final way = read.way;
    if (way == null) continue;
    ways.add(way);
    number += 1;
  }
  if (ways.isEmpty && minutes <= 0) return null;
  if (ways.isEmpty) ways.add(WayForm('way-1'));
  return RememberedSetup(
    ways: ways,
    delayId: delayChoiceId(minutes, choices: choices),
    nextWayNumber: _nextNumber(ways),
  );
}

int _nextNumber(List<WayForm> ways) {
  var next = ways.length + 1;
  for (final way in ways) {
    final match = RegExp(r'^way-(\d+)$').firstMatch(way.id);
    if (match == null) continue;
    final number = int.parse(match.group(1)!);
    if (number + 1 > next) next = number + 1;
  }
  return next;
}

bool _qrStep(UnlockPath step) {
  if (step.hasQrKey()) return true;
  return step.hasWindow() && step.window.hasQrKey();
}

class _Read {
  WayForm? way;
  var waitMinutes = 0;
}

_Read _readSteps(List<UnlockPath> steps, String id) {
  final way = WayForm(id);
  final read = _Read();
  for (final step in steps) {
    if (step.hasWait()) {
      final minutes = step.wait.minutes;
      if (minutes > 0) read.waitMinutes = minutes;
      continue;
    }
    if (step.hasWindow()) {
      _absorbWindow(way, step.window);
      continue;
    }
    _absorbKind(way, step);
  }
  if (way.nonempty(true)) {
    read.way = way;
  } else {
    way.dispose();
  }
  return read;
}

void _absorbWindow(WayForm way, WindowPath window) {
  if (window.hasPassword()) {
    way.passphrase = true;
    _copyWindow(way, window, passphrase: true);
  } else if (window.hasPhrase()) {
    way.sentence = true;
    _fillSentence(way, window.phrase.phrase);
  } else if (window.hasTypedText()) {
    _absorbTyped(way, window.typedText);
  } else if (window.hasBuddy()) {
    way.buddy = true;
    _copyWindow(way, window, passphrase: false);
  } else if (window.hasBiometric()) {
    way.biometric = true;
  }
}

void _absorbKind(WayForm way, UnlockPath step) {
  if (step.hasPassword()) {
    way.passphrase = true;
  } else if (step.hasPhrase()) {
    way.sentence = true;
    _fillSentence(way, step.phrase.phrase);
  } else if (step.hasTypedText()) {
    _absorbTyped(way, step.typedText);
  } else if (step.hasBuddy()) {
    way.buddy = true;
  } else if (step.hasBiometric()) {
    way.biometric = true;
  }
}

void _absorbTyped(WayForm way, TypedTextPath text) {
  if (!text.random || text.custom.isNotEmpty) return;
  if (text.length < 64 || text.length > 3072) return;
  way.random = true;
  way.length.text = '${_snapLength(text.length)}';
}

void _fillSentence(WayForm way, String phrase) {
  final text = phrase.trim();
  if (text.isEmpty || way.sentenceText.text.isNotEmpty) return;
  way.sentenceText.text = text;
}

void _copyWindow(WayForm way, WindowPath window, {required bool passphrase}) {
  if (window.windows.isEmpty) return;
  final span = window.windows.first;
  final days = <int>{
    for (final day in span.days)
      if (day.value >= 1 && day.value <= 7) day.value - 1,
  };
  if (days.isEmpty) days.addAll(const {0, 1, 2, 3, 4, 5, 6});
  if (passphrase) {
    way
      ..passphraseWindow = true
      ..passStart = span.startMinute
      ..passEnd = span.endMinute
      ..passDays.clear()
      ..passDays.addAll(days);
    return;
  }
  way
    ..buddyWindow = true
    ..buddyStart = span.startMinute
    ..buddyEnd = span.endMinute
    ..buddyDays.clear()
    ..buddyDays.addAll(days);
}

int _snapLength(int length) {
  if (_typedLengths.contains(length)) return length;
  var best = _typedLengths.first;
  var gap = (length - best).abs();
  for (final value in _typedLengths) {
    final next = (length - value).abs();
    if (next < gap || (next == gap && value > best)) {
      gap = next;
      best = value;
    }
  }
  return best;
}
