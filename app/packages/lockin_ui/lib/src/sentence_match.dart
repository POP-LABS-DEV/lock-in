/// How typed unlock text lines up with the target line.
///
/// One or more extra characters typed in a row are red by themselves.
/// Characters after that run stay green when they still match the target.
/// A wrong character in place, with nothing shifted after it, stays on its
/// own index.
class SentenceMatch {
  const SentenceMatch({
    required this.consumed,
    required this.extraStart,
    required this.extraLength,
    required this.mistakes,
  });

  /// Target characters already paired with what was typed.
  final int consumed;

  /// First typed index of an extra run, or -1 when coloring follows indexes.
  final int extraStart;

  final int extraLength;
  final int mistakes;

  bool isExtra(int index) =>
      extraStart >= 0 &&
      index >= extraStart &&
      index < extraStart + extraLength;

  bool matches(String typed, String target, int index) {
    if (isExtra(index)) return false;
    if (extraStart >= 0) return true;
    return index < target.length && typed[index] == target[index];
  }

  String tail(String target) {
    if (consumed >= target.length) return '';
    return target.substring(consumed);
  }

  /// Characters of [target] still to type, or a negative extra count.
  int remaining(String typed, String target) {
    if (extraStart >= 0 && consumed < target.length) {
      return target.length - consumed;
    }
    return target.length - typed.length;
  }
}

SentenceMatch matchSentence(String typed, String target) {
  final indexMistakes = _indexMistakes(typed, target);
  final indexConsumed = typed.length < target.length
      ? typed.length
      : target.length;
  if (indexMistakes <= 1) {
    return SentenceMatch(
      consumed: indexConsumed,
      extraStart: -1,
      extraLength: 0,
      mistakes: indexMistakes,
    );
  }
  final run = _extraRun(typed, target, indexMistakes);
  if (run == null) {
    return SentenceMatch(
      consumed: indexConsumed,
      extraStart: -1,
      extraLength: 0,
      mistakes: indexMistakes,
    );
  }
  final covered = typed.length - run.length;
  return SentenceMatch(
    consumed: covered < target.length ? covered : target.length,
    extraStart: run.start,
    extraLength: run.length,
    mistakes: run.length,
  );
}

int _indexMistakes(String typed, String target) {
  var mistakes = 0;
  for (var i = 0; i < typed.length; i++) {
    if (i >= target.length || typed[i] != target[i]) mistakes++;
  }
  return mistakes;
}

class _ExtraRun {
  const _ExtraRun(this.start, this.length);

  final int start;
  final int length;
}

/// The shortest run of extra characters at the first mismatch whose removal
/// leaves the rest of [typed] as a prefix of [target].
_ExtraRun? _extraRun(String typed, String target, int indexMistakes) {
  final n = typed.length < target.length ? typed.length : target.length;
  var start = 0;
  while (start < n && typed[start] == target[start]) {
    start++;
  }
  if (start >= typed.length) return null;
  final maxRun = typed.length - start - 1;
  final last = maxRun < indexMistakes - 1 ? maxRun : indexMistakes - 1;
  for (var length = 1; length <= last; length++) {
    if (_restMatches(typed, target, start, length)) {
      return _ExtraRun(start, length);
    }
  }
  return null;
}

bool _restMatches(String typed, String target, int start, int extra) {
  final from = start + extra;
  final rest = typed.length - from;
  if (rest <= 0 || start + rest > target.length) return false;
  for (var j = 0; j < rest; j++) {
    if (typed[from + j] != target[start + j]) return false;
  }
  return true;
}
