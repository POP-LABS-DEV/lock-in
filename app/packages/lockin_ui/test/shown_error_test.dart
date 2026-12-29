import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('a deadline gRPC error becomes a plain sentence', () {
    const raw =
        'gRPC Error (code: 4, codeName: DEADLINE_EXCEEDED, message: Deadline exceeded)';
    final shown = shownError(raw);
    expect(
      shown,
      'The account server did not answer in time. A hanging route, including IPv6, can cause that.',
    );
    expect(shown, isNot(contains('codeName')));
    expect(shown, isNot(contains('DEADLINE_EXCEEDED')));
    expect(shown, isNot(contains('gRPC')));
  });

  test('a platform deadline uses the code, not the exception text', () {
    final shown = shownError(
      PlatformException(
        code: 'DEADLINE_EXCEEDED',
        message: 'Deadline exceeded',
      ),
    );
    expect(
      shown,
      'The account server did not answer in time. A hanging route, including IPv6, can cause that.',
    );
    expect(shown, isNot(contains('PlatformException')));
  });

  test('unknown_edit names the missing change', () {
    expect(shownError('unknown_edit'), 'That pending change is already gone.');
  });

  test('a short sentence stays as written', () {
    expect(
      shownError('The calendar did not open.'),
      'The calendar did not open.',
    );
  });

  test('a stack trace is not shown', () {
    final shown = shownError(
      'Exception: failed\n#0 Foo.bar (package:lockin/foo.dart:10:3)\n#1 main',
    );
    expect(shown, 'Something went wrong. Exception: failed.');
    expect(shown, isNot(contains('#0')));
    expect(shown, isNot(contains('package:lockin')));
  });
}
