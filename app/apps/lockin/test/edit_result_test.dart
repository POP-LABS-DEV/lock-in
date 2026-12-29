import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/edit_result.dart';

void main() {
  test('MISSING_GRANT with a prefix is a missing grant', () {
    final result = EditResult.from(
      PlatformException(
        code: 'refused',
        message: 'FREEZE_INSTALLS:MISSING_GRANT',
      ),
    );
    expect(result.ok, isFalse);
    expect(result.kind, 'FREEZE_INSTALLS');
  });

  test('lowercase missing_grant stays a notice', () {
    final result = EditResult.from(
      PlatformException(code: 'refused', message: 'missing_grant'),
    );
    expect(result.ok, isFalse);
    expect(result.kind, isNull);
    expect(result.reason, 'missing_grant');
  });

  test('a transition token is refused', () {
    final result = EditResult.from(
      PlatformException(code: 'refused', message: 'not_eligible'),
    );
    expect(result.ok, isFalse);
    expect(result.reason, 'not_eligible');
  });

  test('a download sentence is not prefixed with the error code', () {
    final result = EditResult.from(
      PlatformException(
        code: 'downloading',
        message: 'The model is downloading. Progress is in the notification.',
      ),
    );
    expect(result.ok, isFalse);
    expect(
      result.reason,
      'The model is downloading. Progress is in the notification.',
    );
  });

  test('a versioned edit outcome keeps the sentence lines', () {
    final result = parseEditOutcome(
      'v1\nedit-1\nLOOSEN\n5\nprofile\nTurn this profile off.\nIt stays on until then.',
    );
    expect(result.ok, isFalse);
    expect(result.challengeId, 'edit-1');
    expect(result.challengeKind, 'LOOSEN');
    expect(result.waitMinutes, 5);
    expect(result.entity, 'profile');
    expect(result.sentence, 'Turn this profile off.\nIt stays on until then.');
  });

  test('a malformed edit outcome is refused', () {
    expect(parseEditOutcome('').ok, isTrue);
    expect(
      parseEditOutcome('v2\nedit-1\nLOOSEN\n0\nflow\nWait.').reason,
      isNotNull,
    );
    expect(
      parseEditOutcome('edit-1\nLOOSEN\nsoon\nflow\nWait.').reason,
      isNotNull,
    );
    expect(parseEditOutcome('edit-1\nLOOSEN\n0').reason, isNotNull);
    expect(parseEditOutcome('v1\n\nLOOSEN\n0\nflow\nWait.').reason, isNotNull);
  });

  test('an unversioned five-line edit outcome still parses', () {
    final result = parseEditOutcome(
      'edit-9\nUNCLASSIFIED\n0\nweb\nAllow browsers.',
    );
    expect(result.challengeId, 'edit-9');
    expect(result.challengeKind, 'UNCLASSIFIED');
    expect(result.waitMinutes, 0);
    expect(result.entity, 'web');
    expect(result.sentence, 'Allow browsers.');
  });
}
