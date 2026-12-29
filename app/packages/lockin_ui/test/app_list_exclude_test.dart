import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('games keeps category auto-match; other curated lists stay named', () {
    final lists = defaultCuratedAppLists();
    final games = lists.firstWhere((list) => list.id == 'games');
    expect(games.autoMatchEnabled, isTrue);
    expect(games.autoCategoryIds, ['games']);
    expect(games.appIds, contains('com.roblox.client'));
    for (final list in lists) {
      if (list.id == 'games') continue;
      expect(list.autoMatchEnabled, isFalse, reason: list.id);
      expect(list.autoCategoryIds, isEmpty, reason: list.id);
    }
    expect(
      lists.firstWhere((list) => list.id == 'social').appIds,
      isNot(contains('com.google.android.contacts')),
    );
  });

  test('exclude takes a named app off and records it', () {
    final next = excludePackage(
      ['com.whatsapp', 'com.discord'],
      const [],
      'com.whatsapp',
    );
    expect(next.$1, ['com.discord']);
    expect(next.$2, ['com.whatsapp']);
  });

  test('exclude of an unlisted app still records the exclusion', () {
    final next = excludePackage(const [], const [], 'com.whatsapp');
    expect(next.$1, isEmpty);
    expect(next.$2, ['com.whatsapp']);
  });

  test('restore drops the exclusion and does not name the app', () {
    final next = excludePackage(
      const ['com.discord'],
      const [],
      'com.whatsapp',
    );
    final restored = (
      next.$1,
      [
        for (final id in next.$2)
          if (id != 'com.whatsapp') id,
      ],
    );
    expect(restored.$1, ['com.discord']);
    expect(restored.$2, isEmpty);
    expect(
      matchedCategory(
        AppListDefinition(
          id: 'messaging',
          autoMatchEnabled: true,
          autoCategoryIds: const ['communication'],
        ),
        'com.whatsapp',
        const ['communication'],
      ),
      'communication',
    );
  });

  test('social auto-match skips texts, contacts, and chat', () {
    final social = AppListDefinition(
      id: 'social',
      autoMatchEnabled: true,
      autoCategoryIds: const ['social'],
      appIds: const ['com.instagram.android'],
    );
    expect(
      matchedCategory(social, 'com.instagram.android', const ['social']),
      'social',
    );
    expect(matchedCategory(social, 'com.discord', const ['social']), isNull);
    expect(
      matchedCategory(social, 'com.google.android.contacts', const ['social']),
      isNull,
    );
    expect(
      matchedCategory(social, 'com.google.android.dialer', const ['social']),
      isNull,
    );
    final widened = social.deepCopy()..autoCategoryIds.add('communication');
    expect(
      matchedCategory(widened, 'com.discord', const ['communication']),
      isNull,
    );
    expect(
      matchedCategory(social, 'com.google.android.apps.messaging', const [
        'social',
      ]),
      isNull,
    );
    final excluded = social.deepCopy()
      ..excludedAppIds.add('com.instagram.android');
    expect(
      matchedCategory(excluded, 'com.instagram.android', const ['social']),
      isNull,
    );
    expect(skipsSocialAuto('com.whatsapp'), isTrue);
    expect(skipsSocialAuto('com.google.android.contacts'), isTrue);
    expect(skipsSocialAuto('com.instagram.android'), isFalse);
  });

  test('include puts an excluded app back on the list', () {
    final next = includePackage(
      const ['com.discord'],
      const ['com.whatsapp'],
      'com.whatsapp',
    );
    expect(next.$1, ['com.discord', 'com.whatsapp']);
    expect(next.$2, isEmpty);
  });
}
