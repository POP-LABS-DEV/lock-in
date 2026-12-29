import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

const _soft = '6f1e0c4a9b2d4e8fa1c3b5d7e9f0a2b4';
const _bell = '1a2b3c4d5e6f708192a3b4c5d6e7f809';
const _harp = '0f1e2d3c4b5a69788796a5b4c3d2e1f0';

void main() {
  /// Opens the sheet and returns a getter for what it last returned.
  Future<String? Function()> pumpSheet(
    WidgetTester tester, {
    String selected = _soft,
    Future<AlarmSoundChoice?> Function()? onAdd,
    Future<bool> Function(String uuid)? onRemove,
  }) async {
    String? chosen;
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) => Scaffold(
            body: Center(
              child: ElevatedButton(
                onPressed: () async {
                  chosen = await showAlarmSoundSheet(
                    context,
                    sounds: const [
                      AlarmSoundChoice(uuid: _soft, name: 'Soft chime'),
                      AlarmSoundChoice(uuid: _bell, name: 'Morning bell'),
                    ],
                    selected: selected,
                    onAdd: onAdd,
                    onRemove: onRemove,
                  );
                },
                child: const Text('open'),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.text('open'));
    await tester.pumpAndSettle();
    return () => chosen;
  }

  testWidgets('the chosen sound is returned', (tester) async {
    final chosen = await pumpSheet(tester);
    await tester.tap(find.text('Use Soft chime'));
    await tester.pumpAndSettle();
    expect(chosen(), _soft);

    final second = await pumpSheet(tester, selected: _bell);
    await tester.tap(find.text('Morning bell'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Use Morning bell'));
    await tester.pumpAndSettle();
    expect(second(), _bell);
  });

  testWidgets('the default tone is offered and can be picked back', (
    tester,
  ) async {
    final first = await pumpSheet(tester, selected: '');
    expect(find.text('Default tone'), findsOne);
    await tester.tap(find.text('Use Default tone'));
    await tester.pumpAndSettle();
    expect(first(), '');

    final second = await pumpSheet(tester);
    await tester.tap(find.text('Default tone'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Use Default tone'));
    await tester.pumpAndSettle();
    expect(second(), '');
  });

  testWidgets('deleting the sound in use falls back to the default tone', (
    tester,
  ) async {
    final chosen = await pumpSheet(
      tester,
      onRemove: (uuid) async => uuid == _soft,
    );
    expect(find.text('Soft chime'), findsOne);

    await tester.tap(find.widgetWithText(LockinButton, 'Delete').first);
    await tester.pumpAndSettle();
    // The copy is gone from the list and the pick moved to the default tone, so
    // the alarm still rings.
    expect(find.text('Soft chime'), findsNothing);
    await tester.tap(find.text('Use Default tone'));
    await tester.pumpAndSettle();
    expect(chosen(), '');
  });

  testWidgets('an added sound is listed and picked', (tester) async {
    final chosen = await pumpSheet(
      tester,
      selected: '',
      onAdd: () async => const AlarmSoundChoice(uuid: _harp, name: 'Harp'),
    );
    await tester.tap(find.widgetWithText(LockinButton, 'Add a sound...'));
    await tester.pumpAndSettle();
    expect(find.text('Harp'), findsOne);
    await tester.tap(find.text('Harp'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Use Harp'));
    await tester.pumpAndSettle();
    expect(chosen(), _harp);
  });

  testWidgets('a refused add shows why and keeps the sheet open', (
    tester,
  ) async {
    await pumpSheet(
      tester,
      onAdd: () async => throw Exception('That file did not play.'),
    );
    await tester.tap(find.widgetWithText(LockinButton, 'Add a sound...'));
    await tester.pumpAndSettle();
    expect(find.textContaining('That file did not play.'), findsOne);
    expect(find.widgetWithText(LockinButton, 'Use Soft chime'), findsOne);
  });
}
